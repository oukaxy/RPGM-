use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use regex::Regex;
use serde_json::{json, Value};

use crate::extract::{
    expr_matches, extract_file, is_cmd, note_tag_regex, parse_quoted_lit, rb_lit_regex, read_multi,
    ExtractOptions, NOTE_TAGS,
};
use crate::plugins::{draw_lits, PluginAllow};

#[derive(Clone, Copy)]
enum PathSeg<'a> {
    Key(&'a str),
    Idx(usize),
}

fn segs_to_key(p: &[PathSeg<'_>]) -> String {
    let mut out = String::with_capacity(p.len() * 8 + 2);
    out.push('[');
    for (i, seg) in p.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        match seg {
            PathSeg::Idx(n) => {
                let _ = write!(out, "{n}");
            }
            PathSeg::Key(s) => {
                if let Ok(q) = serde_json::to_string(s) {
                    out.push_str(&q);
                }
            }
        }
    }
    out.push(']');
    out
}

fn norm_path_json(path_str: &str) -> String {
    let Ok(arr) = serde_json::from_str::<Vec<Value>>(path_str) else {
        return path_str.to_string();
    };
    let normed: Vec<Value> = arr
        .into_iter()
        .map(|k| match k {
            Value::String(ref s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
                if let Ok(n) = s.parse::<u64>() {
                    json!(n)
                } else {
                    k
                }
            }
            other => other,
        })
        .collect();
    serde_json::to_string(&normed).unwrap_or_else(|_| path_str.to_string())
}

fn get_at<'a>(root: &'a Value, path: &[Value]) -> Option<&'a Value> {
    let mut cur = root;
    for k in path {
        cur = match (cur, k) {
            (Value::Array(a), Value::Number(n)) => a.get(n.as_u64()? as usize)?,
            (Value::Object(m), Value::String(s)) => m.get(s)?,
            (Value::Object(m), Value::Number(n)) => m.get(&n.to_string())?,
            _ => return None,
        };
    }
    Some(cur)
}

fn same_deep(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => x == y,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(i, j)| same_deep(i, j))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|yv| same_deep(v, yv)))
        }
        _ => false,
    }
}

#[inline]
fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[inline]
fn body_of(c: &Value) -> Option<i64> {
    match c.get("code").and_then(Value::as_i64) {
        Some(101) => Some(401),
        Some(105) => Some(405),
        _ => None,
    }
}

struct SplitList<'a> {
    rest: Vec<&'a Value>,
    idx: Vec<usize>,
    runs: HashMap<usize, Vec<&'a Value>>,
}

fn split_list(list: &[Value]) -> SplitList<'_> {
    let mut rest = Vec::with_capacity(list.len());
    let mut idx = Vec::with_capacity(list.len());
    let mut runs = HashMap::new();
    let mut i = 0;
    while i < list.len() {
        let c = &list[i];
        let body = body_of(c);
        let r_idx = rest.len();
        rest.push(c);
        idx.push(i);
        i += 1;
        if let Some(bcode) = body {
            let mut run = Vec::new();
            while i < list.len() && list[i].get("code").and_then(Value::as_i64) == Some(bcode) {
                run.push(&list[i]);
                i += 1;
            }
            runs.insert(r_idx, run);
        }
    }
    SplitList { rest, idx, runs }
}

#[inline]
fn same_cmd_slice(a: &[&Value], b: &[&Value]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| same_deep(x, y))
}

#[inline]
fn shape_eq(x: &Value, y: &Value) -> bool {
    x.get("code") == y.get("code")
        && x.get("indent") == y.get("indent")
        && x.get("parameters").and_then(Value::as_array).map(Vec::len)
            == y.get("parameters").and_then(Value::as_array).map(Vec::len)
}

#[derive(Clone)]
struct MultiAllow {
    k: usize,
    n: usize,
    at: usize,
    end_re: Regex,
}

struct Guard<'a> {
    file: &'a str,
    probs: Vec<String>,
    dry: Option<usize>,
    allow_s: HashSet<String>,
    allow_b: HashSet<String>,
    allow_n: HashSet<String>,
    allow_l: HashSet<String>,
    allow_m: HashMap<String, MultiAllow>,
    allow_r: HashSet<String>,
    allow_j: HashSet<String>,
    allow_jl: HashSet<String>,
    allow_jd: HashSet<String>,
}

impl<'a> Guard<'a> {
    fn bad(&mut self, p: &[PathSeg<'_>], why: &str) {
        if let Some(d) = self.dry.as_mut() {
            *d += 1;
            return;
        }
        if self.probs.len() < 20 {
            self.probs.push(format!("{} {}: {why}", self.file, segs_to_key(p)));
        }
    }

    fn mask_lit(x: &str) -> String {
        rb_lit_regex()
            .replace_all(x, |caps: &regex::Captures| {
                if caps.get(1).is_some() {
                    "\"\""
                } else {
                    "''"
                }
            })
            .into_owned()
    }

    fn mask_note(x: &str) -> String {
        let mut acc = x.to_string();
        for tag in NOTE_TAGS {
            let re = note_tag_regex(tag);
            acc = re
                .replace_all(&acc, |caps: &regex::Captures| {
                    let all = &caps[0];
                    let raw = &caps[1];
                    format!("{}>", &all[..all.len() - raw.len() - 1])
                })
                .into_owned();
        }
        acc
    }

    fn cmp_json<'b>(&mut self, a: &str, b: &str, p: &mut Vec<PathSeg<'b>>) {
        let (Ok(va), Ok(vb)) = (serde_json::from_str::<Value>(a), serde_json::from_str::<Value>(b))
        else {
            self.bad(p, "JSON bersarang tidak valid setelah diubah");
            return;
        };
        let mut q: Vec<PathSeg<'_>> = p.iter().copied().collect();
        q.push(PathSeg::Key("@json"));
        self.walk_json(&va, &vb, &mut q);
    }

    fn walk_json<'b>(&mut self, x: &'b Value, y: &Value, q: &mut Vec<PathSeg<'b>>) {
        if self.dry.is_none() && self.probs.len() >= 20 {
            return;
        }
        if kind_of(x) != kind_of(y) {
            self.bad(q, "tipe berubah");
            return;
        }
        match (x, y) {
            (Value::String(sx), Value::String(sy)) => {
                if sx == sy {
                    return;
                }
                let key = segs_to_key(q);
                if self.allow_jd.contains(&key) {
                    let mk = |z: &str| {
                        let mut o = String::with_capacity(z.len());
                        let mut last = 0;
                        for l in draw_lits(z) {
                            o.push_str(&z[last..l.at]);
                            last = l.at + l.raw.len();
                        }
                        o.push_str(&z[last..]);
                        o
                    };
                    if mk(sx) != mk(sy) {
                        self.bad(q, "bagian skrip di luar teks berubah");
                    }
                    return;
                }
                if self.allow_jl.contains(&key) {
                    return;
                }
                if sx.trim_start().starts_with(['[', '{']) {
                    self.cmp_json(sx, sy, q);
                    return;
                }
                self.bad(q, "teks di luar whitelist berubah");
            }
            (Value::Array(ax), Value::Array(ay)) => {
                if ax.len() != ay.len() {
                    self.bad(q, "jumlah elemen berubah");
                    return;
                }
                for (i, (vx, vy)) in ax.iter().zip(ay.iter()).enumerate() {
                    q.push(PathSeg::Idx(i));
                    self.walk_json(vx, vy, q);
                    q.pop();
                }
            }
            (Value::Object(mx), Value::Object(my)) => {
                if mx.len() != my.len() || mx.keys().any(|k| !my.contains_key(k)) {
                    self.bad(q, "kunci berubah");
                    return;
                }
                for (k, vx) in mx {
                    q.push(PathSeg::Key(k.as_str()));
                    self.walk_json(vx, &my[k], q);
                    q.pop();
                }
            }
            _ => {
                if x != y {
                    self.bad(q, "nilai berubah");
                }
            }
        }
    }

    fn ok_at<'b>(
        &mut self,
        a: &SplitList<'b>,
        b: &SplitList<'_>,
        p: &mut Vec<PathSeg<'b>>,
        r: usize,
        j: usize,
        k: usize,
    ) -> bool {
        if !shape_eq(a.rest[r], b.rest[j]) {
            return false;
        }
        p.push(PathSeg::Idx(a.idx[r]));
        let saved_dry = self.dry.take();
        self.dry = Some(0);
        self.cmp(a.rest[r], b.rest[j], p, None);
        let same = self.dry.unwrap_or(1) == 0;
        self.dry = saved_dry;
        if !same {
            p.pop();
            return false;
        }
        let ra = a.runs.get(&r).map(Vec::as_slice).unwrap_or(&[]);
        let runs_match = if k == 0 {
            let rb = b.runs.get(&j).map(Vec::as_slice).unwrap_or(&[]);
            same_cmd_slice(ra, rb)
        } else {
            let mut rb = Vec::new();
            for t in 0..=k {
                if let Some(seg) = b.runs.get(&(j + t)) {
                    rb.extend_from_slice(seg);
                }
            }
            same_cmd_slice(ra, &rb)
        };
        let ok = runs_match || self.allow_b.contains(&segs_to_key(p));
        p.pop();
        ok
    }

    fn align_extra<'b>(
        &mut self,
        a: &SplitList<'b>,
        b: &SplitList<'_>,
        p: &mut Vec<PathSeg<'b>>,
        mut r: usize,
        mut j: usize,
        left: usize,
        ks: &mut [usize],
        dead: &mut HashSet<(usize, usize)>,
    ) -> bool {
        let n = a.rest.len();
        let dup = |jj: usize, t: usize| {
            b.rest.get(jj + t).is_some_and(|c| {
                c.get("code").and_then(Value::as_i64) == Some(101)
                    && b.runs.get(&(jj + t)).is_some_and(|run| !run.is_empty())
                    && same_deep(c, b.rest[jj])
            })
        };

        let mut pushed = Vec::new();
        loop {
            if r == n {
                return left == 0;
            }
            if left > 0
                && a.rest[r].get("code").and_then(Value::as_i64) == Some(101)
                && dup(j, 1)
            {
                p.push(PathSeg::Idx(a.idx[r]));
                let ok_hdr = self.allow_b.contains(&segs_to_key(p));
                p.pop();
                if ok_hdr {
                    break;
                }
            }
            if !self.ok_at(a, b, p, r, j, 0) {
                for idx in pushed {
                    ks[idx] = 0;
                }
                return false;
            }
            ks[r] = 0;
            pushed.push(r);
            r += 1;
            j += 1;
        }
        if dead.contains(&(r, left)) {
            return false;
        }
        let mut max_k = 0;
        while max_k < left && dup(j, max_k + 1) {
            max_k += 1;
        }
        for k in 0..=max_k {
            if !self.ok_at(a, b, p, r, j, k) {
                continue;
            }
            ks[r] = k;
            if self.align_extra(a, b, p, r + 1, j + k + 1, left - k, ks, dead) {
                return true;
            }
        }
        ks[r] = 0;
        dead.insert((r, left));
        false
    }

    fn cmp_list<'b>(&mut self, a_arr: &'b [Value], b_arr: &[Value], p: &mut Vec<PathSeg<'b>>) {
        let a = split_list(a_arr);
        let b = split_list(b_arr);
        let n = a.rest.len();
        if b.rest.len() < n {
            self.bad(p, "perintah lain bergeser atau berubah jumlahnya");
            return;
        }
        let extra = b.rest.len() - n;
        let mut ks = vec![0usize; n];
        if extra > 0 {
            let mut dead = HashSet::new();
            if !self.align_extra(&a, &b, p, 0, 0, extra, &mut ks, &mut dead) {
                self.bad(p, "perintah lain bergeser atau berubah jumlahnya");
                return;
            }
        }
        let mut j = 0;
        for (r, &c) in a.rest.iter().enumerate() {
            p.push(PathSeg::Idx(a.idx[r]));
            self.cmp(c, b.rest[j], p, None);
            let ra = a.runs.get(&r).map(Vec::as_slice).unwrap_or(&[]);
            if ks[r] == 0 {
                let rb = b.runs.get(&j).map(Vec::as_slice).unwrap_or(&[]);
                j += 1;
                if same_cmd_slice(ra, rb) {
                    p.pop();
                    continue;
                }
                let hkey = segs_to_key(p);
                if !self.allow_b.contains(&hkey) {
                    self.bad(p, "baris dialog berubah di luar whitelist");
                    p.pop();
                    continue;
                }
                if rb.is_empty() {
                    self.bad(p, "blok dialog menjadi kosong");
                    p.pop();
                    continue;
                }
                let want_body = body_of(c);
                for x in rb {
                    let obj = x.as_object();
                    let valid = obj.is_some_and(|o| {
                        o.len() == 3
                            && x.get("code").and_then(Value::as_i64) == want_body
                            && x.get("indent") == c.get("indent")
                            && x.get("parameters")
                                .and_then(Value::as_array)
                                .is_some_and(|pa| pa.len() == 1 && pa[0].is_string())
                    });
                    if !valid {
                        self.bad(p, "baris dialog baru tidak valid");
                    }
                }
            } else {
                let mut rb = Vec::new();
                for t in 0..=ks[r] {
                    if let Some(seg) = b.runs.get(&(j + t)) {
                        rb.extend_from_slice(seg);
                    }
                }
                j += ks[r] + 1;
                if same_cmd_slice(ra, &rb) {
                    p.pop();
                    continue;
                }
                let hkey = segs_to_key(p);
                if !self.allow_b.contains(&hkey) {
                    self.bad(p, "baris dialog berubah di luar whitelist");
                    p.pop();
                    continue;
                }
                if rb.is_empty() {
                    self.bad(p, "blok dialog menjadi kosong");
                    p.pop();
                    continue;
                }
                let want_body = body_of(c);
                for x in &rb {
                    let obj = x.as_object();
                    let valid = obj.is_some_and(|o| {
                        o.len() == 3
                            && x.get("code").and_then(Value::as_i64) == want_body
                            && x.get("indent") == c.get("indent")
                            && x.get("parameters")
                                .and_then(Value::as_array)
                                .is_some_and(|pa| pa.len() == 1 && pa[0].is_string())
                    });
                    if !valid {
                        self.bad(p, "baris dialog baru tidak valid");
                    }
                }
            }
            p.pop();
        }
    }

    fn cmp<'b>(&mut self, a: &'b Value, b: &Value, p: &mut Vec<PathSeg<'b>>, key: Option<&str>) {
        if self.dry.is_none() && self.probs.len() >= 20 {
            return;
        }
        if kind_of(a) != kind_of(b) {
            self.bad(p, "tipe berubah");
            return;
        }
        match (a, b) {
            (Value::String(sa), Value::String(sb)) => {
                if sa == sb {
                    return;
                }
                let pk = segs_to_key(p);
                if self.allow_s.contains(&pk) {
                    return;
                }
                if self.allow_j.contains(&pk) {
                    self.cmp_json(sa, sb, p);
                    return;
                }
                if self.allow_r.contains(&pk) {
                    let rm = |x: &str| -> Option<String> {
                        if let Some((lead, q, _, trail)) = parse_quoted_lit(x) {
                            let mut s = String::with_capacity(lead.len() + trail.len() + 2);
                            s.push_str(lead);
                            s.push(q);
                            s.push(q);
                            s.push_str(trail);
                            Some(s)
                        } else if expr_matches(x) {
                            Some(x.to_string())
                        } else {
                            None
                        }
                    };
                    match (rm(sa), rm(sb)) {
                        (Some(ma), Some(mb)) if ma == mb => {}
                        _ => self.bad(p, "bagian script di luar isi string berubah"),
                    }
                    return;
                }
                if let Some(am) = self.allow_m.get(&pk) {
                    let mask = |x: &str| -> Option<String> {
                        if am.k == 0 {
                            let head = x.get(..am.at + 1)?;
                            let tail = x.get(am.at + 1..)?;
                            if am.end_re.is_match(tail) {
                                None
                            } else {
                                Some(head.to_string())
                            }
                        } else if am.k == am.n - 1 {
                            am.end_re.find(x).map(|m| x[m.end()..].to_string())
                        } else if am.end_re.is_match(x) {
                            None
                        } else {
                            Some(String::new())
                        }
                    };
                    match (mask(sa), mask(sb)) {
                        (Some(ma), Some(mb)) if ma == mb => {}
                        _ => self.bad(p, "bagian script di luar isi string berubah"),
                    }
                    return;
                }
                if self.allow_l.contains(&pk) {
                    if Self::mask_lit(sa) != Self::mask_lit(sb) {
                        self.bad(p, "bagian script di luar isi string berubah");
                    }
                    return;
                }
                if self.allow_n.contains(&pk) {
                    if Self::mask_note(sa) != Self::mask_note(sb) {
                        self.bad(p, "bagian note di luar isi tag berubah");
                    }
                    return;
                }
                self.bad(p, "teks di luar whitelist berubah");
            }
            (Value::Array(aa), Value::Array(ab)) => {
                if (key == Some("list") || !aa.is_empty())
                    && aa.iter().all(is_cmd)
                    && ab.iter().all(is_cmd)
                {
                    self.cmp_list(aa, ab, p);
                    return;
                }
                if aa.len() != ab.len() {
                    self.bad(p, "panjang array berubah");
                    return;
                }
                for (i, (x, y)) in aa.iter().zip(ab.iter()).enumerate() {
                    p.push(PathSeg::Idx(i));
                    self.cmp(x, y, p, None);
                    p.pop();
                }
            }
            (Value::Object(ma), Value::Object(mb)) => {
                if ma.len() != mb.len() || ma.keys().any(|k| !mb.contains_key(k)) {
                    self.bad(p, "key berubah");
                    return;
                }
                if ma.get("code").and_then(Value::as_i64) == Some(402) {
                    let pa = ma.get("parameters").and_then(|x| x.get(1));
                    let pb = mb.get("parameters").and_then(|x| x.get(1));
                    if pa.is_some_and(Value::is_string) && pa != pb {
                        p.push(PathSeg::Key("parameters"));
                        p.push(PathSeg::Idx(1));
                        self.allow_s.insert(segs_to_key(p));
                        p.pop();
                        p.pop();
                    }
                }
                for (k, va) in ma.iter() {
                    let seg = if !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()) {
                        match k.parse::<usize>() {
                            Ok(n) => PathSeg::Idx(n),
                            Err(_) => PathSeg::Key(k.as_str()),
                        }
                    } else {
                        PathSeg::Key(k.as_str())
                    };
                    p.push(seg);
                    self.cmp(va, &mb[k], p, Some(k.as_str()));
                    p.pop();
                }
            }
            _ => {
                if a != b {
                    self.bad(p, "nilai berubah");
                }
            }
        }
    }
}

pub fn diff_guard(
    orig: &Value,
    next: &Value,
    file: &str,
    allow: Option<&PluginAllow>,
    src: &str,
) -> Vec<String> {
    let mut g = Guard {
        file,
        probs: Vec::new(),
        dry: None,
        allow_s: HashSet::new(),
        allow_b: HashSet::new(),
        allow_n: HashSet::new(),
        allow_l: HashSet::new(),
        allow_m: HashMap::new(),
        allow_r: HashSet::new(),
        allow_j: HashSet::new(),
        allow_jl: HashSet::new(),
        allow_jd: HashSet::new(),
    };

    let opts = ExtractOptions {
        src: src.to_string(),
        allow: allow.cloned(),
        strict: false,
        skip_keys: false,
    };

    for e in extract_file(file, orig, &opts) {
        if e.path.contains("\"@json\"") {
            if let Ok(pp) = serde_json::from_str::<Vec<Value>>(&e.path) {
                let di = pp.len() >= 2 && pp[pp.len() - 2] == json!("#d");
                let lp = if di { &pp[..pp.len() - 2] } else { &pp[..] };
                let lp_norm = norm_path_json(&serde_json::to_string(lp).unwrap());
                if di {
                    g.allow_jd.insert(lp_norm.clone());
                }
                g.allow_jl.insert(lp_norm);
                if let Some(j_idx) = pp.iter().position(|v| v == &json!("@json")) {
                    let head_norm = norm_path_json(&serde_json::to_string(&pp[..j_idx]).unwrap());
                    g.allow_j.insert(head_norm);
                }
            }
            continue;
        }
        if e.category == "script-multi" {
            if let Ok(pp) = serde_json::from_str::<Vec<Value>>(&e.path) {
                if pp.len() >= 3 {
                    let n = pp[pp.len() - 1].as_u64().unwrap_or(0) as usize;
                    let i = pp[pp.len() - 3].as_u64().unwrap_or(0) as usize;
                    let lp = &pp[..pp.len() - 3];
                    if pp[pp.len() - 2] == json!("#run") {
                        for k in 0..n {
                            let mut rp = lp.to_vec();
                            rp.push(json!(i + k));
                            rp.push(json!("parameters"));
                            rp.push(json!(4));
                            g.allow_r
                                .insert(norm_path_json(&serde_json::to_string(&rp).unwrap_or_default()));
                        }
                        continue;
                    }
                    if let Some(list) = get_at(orig, lp).and_then(Value::as_array) {
                        if let Some(ml) = read_multi(list, i) {
                            for k in 0..n {
                                let mut mp = lp.to_vec();
                                mp.push(json!(i + k));
                                mp.push(json!("parameters"));
                                mp.push(json!(0));
                                g.allow_m.insert(
                                    norm_path_json(&serde_json::to_string(&mp).unwrap_or_default()),
                                    MultiAllow {
                                        k,
                                        n,
                                        at: ml.at,
                                        end_re: ml.end_re.clone(),
                                    },
                                );
                            }
                        }
                    }
                }
            }
        } else if e.category == "script-teks" {
            if let Ok(pp) = serde_json::from_str::<Vec<Value>>(&e.path) {
                if pp.len() >= 2 {
                    g.allow_l.insert(norm_path_json(
                        &serde_json::to_string(&pp[..pp.len() - 2]).unwrap(),
                    ));
                }
            }
        } else if e.category == "note-tag" {
            if let Ok(pp) = serde_json::from_str::<Vec<Value>>(&e.path) {
                if pp.len() >= 2 {
                    g.allow_n.insert(norm_path_json(
                        &serde_json::to_string(&pp[..pp.len() - 2]).unwrap(),
                    ));
                }
            }
        } else if e.kind == "block" {
            g.allow_b.insert(norm_path_json(&e.path));
        } else {
            g.allow_s.insert(norm_path_json(&e.path));
        }
    }

    let mut pbuf = Vec::with_capacity(12);
    g.cmp(orig, next, &mut pbuf, None);
    g.probs
}
