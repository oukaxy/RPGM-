use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, Write};
use std::path::Path;
use std::sync::OnceLock;

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::diff_guard::diff_guard;
use crate::error::RpgtlError;
use crate::extract::{
    is_cmd, is_lang_path, note_tag_regex, rb_lit_regex, read_multi, read_run, RunPiece, VarRun,
};
use crate::marshal::{marshal_to_view, view_to_marshal};
use crate::plugins::{build_plugins_js, parse_plugins_js, set_deep_value, PluginAllow};
use crate::rgss3a::{rebuild_rgss3a_refs, RgssRebuildReport};
use crate::text::{measure_line_px, split_pages, vis_width, wrap_lines, TextMeasurer};
use crate::zip_io::write_zip_to_file_refs;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatchEntry {
    pub file: String,
    pub path: String,
    pub kind: String,
    pub category: String,
    pub original: String,
    pub translation: String,
    pub status: String,
    pub meta: Value,
}

#[derive(Debug, Clone)]
pub struct PatchFile {
    pub path: String,
    pub text: String,
}

#[derive(Clone)]
pub struct PatchWrapOpts<'a> {
    pub width: f64,
    pub face: f64,
    pub rows: usize,
    pub tag: bool,
    pub px: bool,
    pub font: String,
    pub font_size: f64,
    pub measurer: Option<&'a dyn TextMeasurer>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PatchStat {
    pub files: usize,
    pub applied: usize,
    pub pending: usize,
    pub error: usize,
    pub skipped: usize,
    pub wrapped: usize,
    pub paged: usize,
    pub tagged: usize,
    pub long: usize,
    pub mismatch: usize,
}

pub struct PatchBuildOptions<'a> {
    pub model: String,
    pub wrap: Option<PatchWrapOpts<'a>>,
    pub notes: Vec<String>,
    pub allow: Option<PluginAllow>,
    pub src: String,
    pub bom: HashMap<String, bool>,
}

pub struct PatchBuildResult {
    pub ok: bool,
    pub empty: bool,
    pub problems: Vec<String>,
    pub warnings: Vec<String>,
    pub files: Vec<(String, Vec<u8>)>,
    pub report: String,
    pub stat: PatchStat,
}

#[inline]
fn is_applicable(e: &PatchEntry) -> bool {
    (e.status == "done" || e.status == "edited") && !e.translation.trim().is_empty()
}

#[inline]
fn nz_eq(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

#[inline]
fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.len() > hb.len() {
        return false;
    }
    hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
}

#[inline]
fn is_plugins_path(path: &str) -> bool {
    path == "js/plugins.js" || path.ends_with("/js/plugins.js")
}

#[inline]
fn is_rvdata2_path(path: &str) -> bool {
    path.len() >= 8 && path[path.len() - 8..].eq_ignore_ascii_case(".rvdata2")
}

fn get_at_mut<'a>(root: &'a mut Value, path: &[Value]) -> Option<&'a mut Value> {
    let mut cur = root;
    for k in path {
        cur = match (cur, k) {
            (Value::Array(a), Value::Number(n)) => a.get_mut(n.as_u64()? as usize)?,
            (Value::Object(m), Value::String(s)) => m.get_mut(s)?,
            (Value::Object(m), Value::Number(n)) => m.get_mut(&n.to_string())?,
            _ => return None,
        };
    }
    Some(cur)
}

fn clean_ruby_hash(s: &str) -> String {
    if !s.contains('#') {
        return s.trim_end_matches('\\').to_string();
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let s2 = RE
        .get_or_init(|| Regex::new(r"#([{$@])").unwrap())
        .replace_all(s, "$1");
    s2.trim_end_matches('\\').to_string()
}

fn collapse_nl(s: &str) -> String {
    if !s.contains('\n') {
        return s.to_string();
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*\n\s*").unwrap())
        .replace_all(s, " ")
        .into_owned()
}

fn split_n(s: &str, n: usize) -> Vec<String> {
    if n <= 1 {
        return vec![s.to_string()];
    }
    let mut chunks = Vec::new();
    let mut cur_start = 0;
    let mut total_chars = 0usize;
    for (i, ch) in s.char_indices() {
        total_chars += 1;
        if ch == '￥' || ch == ' ' {
            let end = i + ch.len_utf8();
            chunks.push(&s[cur_start..end]);
            cur_start = end;
        }
    }
    if cur_start < s.len() {
        chunks.push(&s[cur_start..]);
    }
    let goal = (total_chars + n - 1) / n;
    let mut out = Vec::with_capacity(n);
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for c in chunks {
        let clen = c.chars().count();
        if !cur.is_empty() && out.len() < n - 1 && cur_len + clen > goal {
            out.push(std::mem::take(&mut cur));
            cur.push_str(c);
            cur_len = clen;
        } else {
            cur.push_str(c);
            cur_len += clen;
        }
    }
    out.push(cur);
    while out.len() < n {
        out.push(String::new());
    }
    out
}

fn wrap_run(t: &str, rn: &VarRun) -> String {
    static EMPTY_LINE: OnceLock<Regex> = OnceLock::new();
    static TRAIL_YEN: OnceLock<Regex> = OnceLock::new();
    if EMPTY_LINE
        .get_or_init(|| Regex::new(r"￥[\s　]*￥|^[\s　]*￥").unwrap())
        .is_match(&rn.text)
    {
        return t.to_string();
    }
    let exprs: Vec<&str> = rn
        .pieces
        .iter()
        .filter_map(|p| match p {
            RunPiece::Expr(e) => Some(e.as_str()),
            _ => None,
        })
        .collect();
    let vis = |x: &str| -> usize {
        if exprs.is_empty() {
            return x.chars().map(|c| if (c as u32) > 0xff { 2 } else { 1 }).sum();
        }
        let mut s = std::borrow::Cow::Borrowed(x);
        for e in &exprs {
            if s.contains(*e) {
                s = std::borrow::Cow::Owned(s.replace(*e, "xxxxxx"));
            }
        }
        s.chars().map(|c| if (c as u32) > 0xff { 2 } else { 1 }).sum()
    };
    let w = rn
        .text
        .split('￥')
        .map(|l| vis(l.trim()))
        .max()
        .unwrap_or(20)
        .max(20);
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut cur_vis = 0usize;
    let clean = if t.contains('￥') {
        std::borrow::Cow::Owned(t.replace('￥', " "))
    } else {
        std::borrow::Cow::Borrowed(t)
    };
    for word in clean.split_whitespace() {
        let wvis = vis(word);
        if cur.is_empty() {
            cur.push_str(word);
            cur_vis = wvis;
        } else if exprs.is_empty() {
            if cur_vis + 1 + wvis > w {
                lines.push(std::mem::take(&mut cur));
                cur.push_str(word);
                cur_vis = wvis;
            } else {
                cur.push(' ');
                cur.push_str(word);
                cur_vis += 1 + wvis;
            }
        } else {
            let mut cand = String::with_capacity(cur.len() + 1 + word.len());
            cand.push_str(&cur);
            cand.push(' ');
            cand.push_str(word);
            if vis(&cand) > w {
                lines.push(std::mem::take(&mut cur));
                cur.push_str(word);
            } else {
                cur = cand;
            }
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    let suffix = if TRAIL_YEN
        .get_or_init(|| Regex::new(r"￥[\s　]*$").unwrap())
        .is_match(&rn.text)
    {
        "￥"
    } else {
        ""
    };
    let mut out = lines.join("￥");
    out.push_str(suffix);
    out
}

fn fit_lines(t: &str, n: usize) -> Vec<String> {
    if n <= 1 {
        return vec![collapse_nl(t)];
    }
    let by_nl: Vec<String> = t.split('\n').map(|x| x.trim_end().to_string()).collect();
    if by_nl.len() == n {
        return by_nl;
    }
    let mut by_bar = Vec::new();
    let mut start = 0;
    let parts: Vec<&str> = t
        .match_indices("\\|")
        .map(|(i, _)| {
            let seg = &t[start..i + 2];
            start = i + 2;
            seg
        })
        .collect();
    if !parts.is_empty() {
        for s in parts {
            let s = s.trim();
            if !s.is_empty() {
                by_bar.push(s.to_string());
            }
        }
        let tail = t[start..].trim();
        if !tail.is_empty() {
            by_bar.push(tail.to_string());
        }
        if by_bar.len() == n {
            return by_bar;
        }
    }
    let words: Vec<(&str, usize)> = t
        .split_whitespace()
        .map(|w| (w, w.chars().count()))
        .collect();
    let total: usize = words
        .iter()
        .map(|(_, l)| *l)
        .sum::<usize>()
        .saturating_add(words.len().saturating_sub(1));
    let goal = (total + n - 1) / n;
    let mut out = Vec::with_capacity(n);
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for (w, wl) in words {
        let add_len = if cur.is_empty() { wl } else { cur_len + 1 + wl };
        if !cur.is_empty() && out.len() < n - 1 && add_len > goal {
            out.push(std::mem::take(&mut cur));
            cur.push_str(w);
            cur_len = wl;
        } else if cur.is_empty() {
            cur.push_str(w);
            cur_len = wl;
        } else {
            cur.push(' ');
            cur.push_str(w);
            cur_len = add_len;
        }
    }
    out.push(cur);
    while out.len() < n {
        out.push(String::new());
    }
    out
}

fn sync_402(list: &mut [Value], i: usize, k: i64, old_text: &str, new_text: &str) {
    let indent = list.get(i).and_then(|c| c.get("indent")).cloned();
    for c in list.iter_mut().skip(i + 1) {
        let code = c.get("code").and_then(Value::as_i64);
        if c.get("indent") == indent.as_ref() {
            if code == Some(404) {
                break;
            }
            if code == Some(402) {
                if let Some(params) = c.get_mut("parameters").and_then(Value::as_array_mut) {
                    if params.first().and_then(Value::as_i64) == Some(k)
                        && params.get(1).and_then(Value::as_str) == Some(old_text)
                    {
                        params[1] = Value::String(new_text.to_string());
                    }
                }
            }
        }
    }
}

fn replace_nth_rb_lit<F>(orig_s: &str, nth: usize, build: F) -> Option<String>
where
    F: FnOnce(bool) -> String,
{
    let mut cur_n = 0usize;
    for cap in rb_lit_regex().captures_iter(orig_s) {
        if cur_n == nth {
            let m = cap.get(0).unwrap();
            let dq = cap.get(1).is_some();
            let repl = build(dq);
            let mut out = String::with_capacity(orig_s.len() - m.len() + repl.len());
            out.push_str(&orig_s[..m.start()]);
            out.push_str(&repl);
            out.push_str(&orig_s[m.end()..]);
            return Some(out);
        }
        cur_n += 1;
    }
    None
}

fn replace_nth_note_tag<F>(orig_s: &str, re: &Regex, nth: usize, build: F) -> Option<String>
where
    F: FnOnce(&str, &str) -> String,
{
    let mut cur_n = 0usize;
    for cap in re.captures_iter(orig_s) {
        if cur_n == nth {
            let m = cap.get(0).unwrap();
            let repl = build(m.as_str(), &cap[1]);
            let mut out = String::with_capacity(orig_s.len() - m.len() + repl.len());
            out.push_str(&orig_s[..m.start()]);
            out.push_str(&repl);
            out.push_str(&orig_s[m.end()..]);
            return Some(out);
        }
        cur_n += 1;
    }
    None
}

fn apply_translations_refs(
    root: &mut Value,
    entries: &[&PatchEntry],
    problems: &mut Vec<String>,
    wrap: Option<&PatchWrapOpts<'_>>,
    stat: &mut PatchStat,
    bad_indices: &mut HashSet<usize>,
) {
    let mut blocks: HashMap<String, (Vec<Value>, Vec<(usize, usize)>)> = HashMap::new();
    let mut json_batches: HashMap<String, (Vec<Value>, Vec<(Vec<Value>, String, usize, bool)>)> =
        HashMap::new();

    let measure_fn = |line: &str| -> f64 {
        if let Some(w) = wrap {
            if w.px {
                if let Some(m) = w.measurer {
                    return measure_line_px(line, m, &w.font, w.font_size as f32);
                }
            }
        }
        vis_width(line) as f64
    };

    for (idx, e) in entries.iter().enumerate() {
        if !is_applicable(e) {
            continue;
        }
        let Ok(p) = serde_json::from_str::<Vec<Value>>(&e.path) else {
            problems.push(format!("{} {}: path JSON tidak valid", e.file, e.path));
            bad_indices.insert(idx);
            continue;
        };
        if e.kind == "block" {
            if let Some((last, list_path)) = p.split_last() {
                let row_i = last.as_u64().unwrap_or(0) as usize;
                let k = serde_json::to_string(list_path).unwrap();
                blocks
                    .entry(k)
                    .or_insert_with(|| (list_path.to_vec(), Vec::new()))
                    .1
                    .push((row_i, idx));
            }
            continue;
        }
        if e.category == "script-teks" && p.len() >= 3 {
            let nth = p[p.len() - 1].as_u64().unwrap_or(0) as usize;
            let holder_p = &p[..p.len() - 2];
            let Some(slot) = get_at_mut(root, holder_p) else {
                problems.push(format!(
                    "{} {}: script tidak cocok dengan file asli",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            };
            let Some(orig_s) = slot.as_str() else {
                problems.push(format!(
                    "{} {}: script tidak cocok dengan file asli",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            };
            let lead = e.meta.get("lead").and_then(Value::as_str).unwrap_or("");
            let trail = e.meta.get("trail").and_then(Value::as_str).unwrap_or("");
            let replaced = replace_nth_rb_lit(orig_s, nth, |dq| {
                let mut t = collapse_nl(&e.translation).trim().to_string();
                t = if dq {
                    t.replace('"', "'")
                } else {
                    t.replace('\'', "’")
                };
                t = clean_ruby_hash(&t);
                let q = if dq { '"' } else { '\'' };
                format!("{q}{lead}{t}{trail}{q}")
            });
            match replaced {
                Some(next) => *slot = Value::String(next),
                None => {
                    problems.push(format!(
                        "{} {}: string ke-{nth} tidak ditemukan di file asli",
                        e.file, e.path
                    ));
                    bad_indices.insert(idx);
                }
            }
            continue;
        }
        if e.category == "script-multi" && p.len() >= 3 && p[p.len() - 2] == json!("#run") {
            let n = p[p.len() - 1].as_u64().unwrap_or(0) as usize;
            let i = p[p.len() - 3].as_u64().unwrap_or(0) as usize;
            let list_p = &p[..p.len() - 3];
            let Some(list_val) = get_at_mut(root, list_p).and_then(Value::as_array_mut) else {
                problems.push(format!("{} {}: rentetan script tidak cocok", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            };
            let Some(rn) = read_run(list_val, i).filter(|r| r.n == n) else {
                problems.push(format!(
                    "{} {}: rentetan script tidak cocok dengan file asli",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            };
            if !nz_eq(&rn.text, &e.original) {
                problems.push(format!(
                    "{} {}: teks asli di posisi ini berbeda (posisi bergeser)",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            }
            let lead = e.meta.get("lead").and_then(Value::as_str).unwrap_or("");
            let trail = e.meta.get("trail").and_then(Value::as_str).unwrap_or("");
            let tr_one = collapse_nl(&e.translation.replace('\r', ""))
                .trim()
                .to_string();
            let t_all = format!("{lead}{}{trail}", wrap_run(&tr_one, &rn));
            let exprs: Vec<&str> = rn
                .pieces
                .iter()
                .filter_map(|pc| match pc {
                    RunPiece::Expr(ex) => Some(ex.as_str()),
                    _ => None,
                })
                .collect();
            let mut segs = Vec::new();
            let mut pos = 0;
            let mut bad_msg = None;
            for ex in &exprs {
                if let Some(rel) = t_all[pos..].find(ex) {
                    segs.push(&t_all[pos..pos + rel]);
                    pos += rel + ex.len();
                } else {
                    bad_msg = Some(format!("ekspresi {ex} hilang dari terjemahan"));
                    break;
                }
            }
            segs.push(&t_all[pos..]);
            let mut gaps = vec![0usize];
            for pc in &rn.pieces {
                if matches!(pc, RunPiece::Expr(_)) {
                    gaps.push(0);
                } else {
                    *gaps.last_mut().unwrap() += 1;
                }
            }
            if bad_msg.is_none()
                && segs
                    .iter()
                    .enumerate()
                    .any(|(g, s)| gaps[g] == 0 && !s.trim().is_empty())
            {
                bad_msg = Some(
                    "teks di antara dua ekspresi tidak punya baris untuk menampungnya".to_string(),
                );
            }
            if let Some(msg) = bad_msg {
                problems.push(format!("{} {}: {msg}", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            }
            let chunks: Vec<Vec<String>> = segs
                .iter()
                .enumerate()
                .map(|(g, s)| if gaps[g] > 0 { split_n(s, gaps[g]) } else { vec![] })
                .collect();
            let mut cursors = vec![0usize; chunks.len()];
            let mut g = 0;
            for (k, pc) in rn.pieces.iter().enumerate() {
                match pc {
                    RunPiece::Expr(_) => g += 1,
                    RunPiece::Lit {
                        lead: pl,
                        q,
                        trail: pt,
                        ..
                    } => {
                        let c_idx = cursors[g];
                        cursors[g] += 1;
                        let raw_body = &chunks[g][c_idx];
                        let body = if *q == '"' {
                            raw_body.replace('"', "'")
                        } else {
                            raw_body.replace('\'', "’")
                        };
                        let body = clean_ruby_hash(&body);
                        list_val[i + k]["parameters"][4] =
                            Value::String(format!("{pl}{q}{body}{q}{pt}"));
                    }
                }
            }
            continue;
        }
        if e.category == "script-multi" && p.len() >= 3 {
            let n = p[p.len() - 1].as_u64().unwrap_or(0) as usize;
            let i = p[p.len() - 3].as_u64().unwrap_or(0) as usize;
            let list_p = &p[..p.len() - 3];
            let Some(list_val) = get_at_mut(root, list_p).and_then(Value::as_array_mut) else {
                problems.push(format!(
                    "{} {}: string script multi-baris tidak cocok",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            };
            let Some(ml) = read_multi(list_val, i).filter(|m| m.n == n) else {
                problems.push(format!(
                    "{} {}: string script multi-baris tidak cocok dengan file asli",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            };
            if !nz_eq(&ml.segs.join(" "), &e.original) {
                problems.push(format!(
                    "{} {}: teks asli di posisi ini berbeda (posisi bergeser)",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            }
            let dq = ml.q == '"';
            let lead: Vec<&str> = e
                .meta
                .get("lead")
                .and_then(Value::as_str)
                .unwrap_or("")
                .split('\n')
                .collect();
            let trail: Vec<&str> = e
                .meta
                .get("trail")
                .and_then(Value::as_str)
                .unwrap_or("")
                .split('\n')
                .collect();
            let needed = n as isize - (lead.len() as isize - 1) - (trail.len() as isize - 1);
            if needed < 1 {
                problems.push(format!(
                    "{} {}: struktur baris string tidak valid",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            }
            let mut t2 = e.translation.replace('\r', "").trim().to_string();
            t2 = if dq {
                t2.replace('"', "'")
            } else {
                t2.replace('\'', "’")
            };
            t2 = clean_ruby_hash(&t2);
            let body: Vec<String> = fit_lines(&t2, needed as usize)
                .into_iter()
                .map(|x| x.trim_end_matches('\\').to_string())
                .collect();
            let mut segs: Vec<String> = lead[..lead.len() - 1]
                .iter()
                .map(|s| s.to_string())
                .collect();
            segs.push(format!("{}{}", lead.last().unwrap(), body[0]));
            segs.extend(body.into_iter().skip(1));
            segs.last_mut().unwrap().push_str(trail[0]);
            segs.extend(trail.iter().skip(1).map(|s| s.to_string()));
            if segs.len() != n {
                problems.push(format!(
                    "{} {}: jumlah baris hasil tidak sama dengan aslinya",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            }
            for (k, x) in segs.into_iter().enumerate() {
                let cur = list_val[i + k]["parameters"][0].as_str().unwrap_or("");
                let next_s = if k == 0 {
                    format!("{}{x}", &cur[..ml.at + 1])
                } else if k == n - 1 {
                    format!("{x}{}{}", ml.q, ml.tail)
                } else {
                    x
                };
                list_val[i + k]["parameters"][0] = Value::String(next_s);
            }
            continue;
        }
        if let Some(j_idx) = p.iter().position(|v| v == &json!("@json")) {
            let quoted = e.meta.get("quoted").and_then(Value::as_bool).unwrap_or(false);
            let prefix = e.meta.get("prefix").and_then(Value::as_str).unwrap_or("");
            let ws_lead = &e.original[..e.original.len() - e.original.trim_start_matches([' ', '\u{3000}']).len()];
            let ws_trail = &e.original[e.original.trim_end_matches([' ', '\u{3000}']).len()..];
            let inner = if quoted {
                std::borrow::Cow::Borrowed(e.translation.trim())
            } else {
                std::borrow::Cow::Owned(collapse_nl(&e.translation).trim().to_string())
            };
            let mut full = String::with_capacity(prefix.len() + ws_lead.len() + inner.len() + ws_trail.len());
            full.push_str(prefix);
            full.push_str(ws_lead);
            full.push_str(inner.as_ref());
            full.push_str(ws_trail);

            let head = &p[..j_idx];
            let sub = p[j_idx + 1..].to_vec();
            let key = serde_json::to_string(head).unwrap();
            json_batches
                .entry(key)
                .or_insert_with(|| (head.to_vec(), Vec::new()))
                .1
                .push((sub, full, idx, quoted));
            continue;
        }
        if e.category == "note-tag" && p.len() >= 3 {
            let nth = p[p.len() - 1].as_u64().unwrap_or(0) as usize;
            let tag = p[p.len() - 2].as_str().unwrap_or("");
            let note_p = &p[..p.len() - 2];
            let Some(slot) = get_at_mut(root, note_p) else {
                problems.push(format!(
                    "{} {}: note tidak cocok dengan file asli",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            };
            let Some(orig_s) = slot.as_str() else {
                problems.push(format!(
                    "{} {}: note tidak cocok dengan file asli",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            };
            let re = note_tag_regex(tag);
            let lead = e.meta.get("lead").and_then(Value::as_str).unwrap_or("");
            let trail = e.meta.get("trail").and_then(Value::as_str).unwrap_or("");
            let crlf = e.meta.get("crlf").and_then(Value::as_bool).unwrap_or(false);
            let replaced = replace_nth_note_tag(orig_s, &re, nth, |all, raw| {
                let mut t = e.translation.replace(['<', '>'], "").trim().to_string();
                if crlf {
                    t = t.replace("\r\n", "\n").replace('\n', "\r\n");
                }
                format!("{}{lead}{t}{trail}>", &all[..all.len() - raw.len() - 1])
            });
            match replaced {
                Some(next) => *slot = Value::String(next),
                None => {
                    problems.push(format!(
                        "{} {}: tag {tag} ke-{nth} tidak ditemukan di file asli",
                        e.file, e.path
                    ));
                    bad_indices.insert(idx);
                }
            }
            continue;
        }

        let Some(slot) = get_at_mut(root, &p) else {
            problems.push(format!(
                "{} {}: path tidak cocok dengan file asli",
                e.file, e.path
            ));
            bad_indices.insert(idx);
            continue;
        };
        let Some(old_str) = slot.as_str() else {
            problems.push(format!(
                "{} {}: path tidak cocok dengan file asli",
                e.file, e.path
            ));
            bad_indices.insert(idx);
            continue;
        };
        if e.kind == "choice" && !nz_eq(old_str, &e.original) {
            problems.push(format!(
                "{} {}: teks asli di posisi ini berbeda (posisi bergeser)",
                e.file, e.path
            ));
            bad_indices.insert(idx);
            continue;
        }
        let mut new_val = if e.kind == "choice" || e.category.starts_with("comment") {
            collapse_nl(&e.translation)
        } else if e.category == "plugin" {
            let pre = e.meta.get("prefix").and_then(Value::as_str).unwrap_or("");
            let suf = e.meta.get("suffix").and_then(Value::as_str).unwrap_or("");
            format!("{pre}{}{suf}", collapse_nl(&e.translation).trim())
        } else {
            e.translation.clone()
        };
        let key_str = p.last().and_then(Value::as_str).unwrap_or("");
        if e.kind == "field"
            && e.category != "plugin"
            && (key_str == "description" || key_str == "profile")
        {
            if let Some(w) = wrap {
                if let Some(wl) = wrap_lines(&new_val, w.width, &measure_fn) {
                    new_val = wl.join("\n");
                    stat.wrapped += 1;
                }
                if new_val.split('\n').count() > 2 {
                    stat.long += 1;
                }
            }
        }
        let old_owned = if e.kind == "choice" && p.len() >= 4 {
            Some(old_str.to_string())
        } else {
            None
        };
        *slot = Value::String(if old_owned.is_some() {
            new_val.clone()
        } else {
            new_val.clone()
        });

        if let Some(old) = old_owned {
            let i = p[p.len() - 4].as_u64().unwrap_or(0) as usize;
            let k = p[p.len() - 1].as_i64().unwrap_or(0);
            if let Some(list) = get_at_mut(root, &p[..p.len() - 4]).and_then(Value::as_array_mut) {
                sync_402(list, i, k, &old, &new_val);
            }
        }
    }

    // Batch `@json` mutations per outer plugin parameter so each JSON string is parsed/serialized once.
    for (_, (head, muts)) in json_batches {
        if head.is_empty() {
            for (_, _, idx, _) in muts {
                let e = entries[idx];
                problems.push(format!(
                    "{} {}: path tidak cocok dengan file asli",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
            }
            continue;
        }
        let Some(slot) = get_at_mut(root, &head) else {
            for (_, _, idx, _) in muts {
                let e = entries[idx];
                problems.push(format!(
                    "{} {}: path tidak cocok dengan file asli",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
            }
            continue;
        };
        let Some(cur_str) = slot.as_str() else {
            for (_, _, idx, _) in muts {
                let e = entries[idx];
                problems.push(format!(
                    "{} {}: path tidak cocok dengan file asli",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
            }
            continue;
        };
        let Ok(mut inner) = serde_json::from_str::<Value>(cur_str) else {
            for (_, _, idx, _) in muts {
                let e = entries[idx];
                problems.push(format!(
                    "{} {}: JSON bersarang di file asli tidak valid",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
            }
            continue;
        };
        let mut any_ok = false;
        for (sub, full, idx, quoted) in muts {
            let e = entries[idx];
            if let Err(err) = set_deep_value(&mut inner, &sub, &full, &e.original, quoted) {
                problems.push(format!("{} {}: {err}", e.file, e.path));
                bad_indices.insert(idx);
            } else {
                any_ok = true;
            }
        }
        if any_ok {
            if let Ok(s) = serde_json::to_string(&inner) {
                *slot = Value::String(s);
            }
        }
    }

    // Apply dialog/scroll blocks in a single linear forward pass per list (no O(N^2) splice).
    for (_, (list_p, mut arr)) in blocks {
        arr.sort_by_key(|(row_i, _)| *row_i);
        let Some(list) = get_at_mut(root, &list_p).and_then(Value::as_array_mut) else {
            continue;
        };
        let mut replacements: Vec<(usize, usize, Vec<Value>)> = Vec::new();
        for (i, idx) in arr {
            let e = entries[idx];
            let Some(head) = list.get(i) else {
                problems.push(format!(
                    "{} {}: header blok tidak cocok dengan file asli",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            };
            let body = match head.get("code").and_then(Value::as_i64) {
                Some(101) => 401,
                Some(105) => 405,
                _ => {
                    problems.push(format!(
                        "{} {}: header blok tidak cocok dengan file asli",
                        e.file, e.path
                    ));
                    bad_indices.insert(idx);
                    continue;
                }
            };
            let mut j = i + 1;
            let mut orig_joined = String::new();
            while j < list.len() && list[j].get("code").and_then(Value::as_i64) == Some(body) {
                if !orig_joined.is_empty() {
                    orig_joined.push('\n');
                }
                orig_joined.push_str(
                    list[j]
                        .get("parameters")
                        .and_then(|x| x.get(0))
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                );
                j += 1;
            }
            if !nz_eq(&orig_joined, &e.original) {
                problems.push(format!(
                    "{} {}: teks asli di posisi ini berbeda (posisi bergeser)",
                    e.file, e.path
                ));
                bad_indices.insert(idx);
                continue;
            }
            let pages: Vec<Vec<String>> = if body == 401 {
                if let Some(w) = wrap {
                    let face = head
                        .get("parameters")
                        .and_then(|x| x.get(0))
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.is_empty());
                    let box_w = if face { w.face } else { w.width };
                    if w.tag {
                        if !contains_ascii_ci(&e.translation, "</wordwrap>")
                            && !contains_ascii_ci(&e.original, "</wordwrap>")
                        {
                            static WW_RE: OnceLock<Regex> = OnceLock::new();
                            static BR_RE: OnceLock<Regex> = OnceLock::new();
                            let joined = e
                                .translation
                                .trim_matches('\n')
                                .split('\n')
                                .map(str::trim)
                                .filter(|x| !x.is_empty())
                                .collect::<Vec<_>>()
                                .join(" ");
                            let one = WW_RE
                                .get_or_init(|| Regex::new(r"(?i)<WordWrap>\s*").unwrap())
                                .replace_all(&joined, "")
                                .trim()
                                .to_string();
                            let has_br = BR_RE
                                .get_or_init(|| Regex::new(r"(?i)<(?:br|line break)>").unwrap())
                                .is_match(&one);
                            let est = if box_w > 0.0 && !has_br {
                                wrap_lines(&one, box_w, &measure_fn).unwrap_or_else(|| vec![one])
                            } else {
                                vec![one]
                            };
                            let split = if w.rows > 0 {
                                split_pages(&est, w.rows)
                            } else {
                                vec![est]
                            };
                            let pg_out: Vec<Vec<String>> = split
                                .into_iter()
                                .map(|pg| vec![format!("<WordWrap>{}", pg.join(" "))])
                                .collect();
                            stat.tagged += 1;
                            if pg_out.len() > 1 {
                                stat.paged += pg_out.len() - 1;
                            }
                            pg_out
                        } else {
                            vec![e
                                .translation
                                .trim_matches('\n')
                                .split('\n')
                                .map(str::to_string)
                                .collect()]
                        }
                    } else {
                        let lines = if let Some(wl) = wrap_lines(&e.translation, box_w, &measure_fn)
                        {
                            stat.wrapped += 1;
                            wl
                        } else {
                            e.translation
                                .trim_matches('\n')
                                .split('\n')
                                .map(str::to_string)
                                .collect()
                        };
                        let pg_out = if box_w > 0.0 && w.rows > 0 {
                            split_pages(&lines, w.rows)
                        } else {
                            vec![lines]
                        };
                        if pg_out.len() > 1 {
                            stat.paged += pg_out.len() - 1;
                        }
                        pg_out
                    }
                } else {
                    vec![e
                        .translation
                        .trim_matches('\n')
                        .split('\n')
                        .map(str::to_string)
                        .collect()]
                }
            } else {
                vec![e
                    .translation
                    .trim_matches('\n')
                    .split('\n')
                    .map(str::to_string)
                    .collect()]
            };

            let indent = head.get("indent").cloned().unwrap_or(json!(0));
            let mut repl = Vec::with_capacity(pages.len() * 2);
            for (k, pg) in pages.into_iter().enumerate() {
                if k > 0 {
                    repl.push(head.clone());
                }
                for t in pg {
                    let mut cmd = Map::with_capacity(3);
                    cmd.insert("code".to_string(), json!(body));
                    cmd.insert("indent".to_string(), indent.clone());
                    cmd.insert("parameters".to_string(), json!([t]));
                    repl.push(Value::Object(cmd));
                }
            }
            replacements.push((i + 1, j, repl));
        }

        if !replacements.is_empty() {
            let old = std::mem::take(list);
            let mut out = Vec::with_capacity(old.len());
            let mut cursor = 0usize;
            let mut old_iter = old.into_iter();
            for (start, end, repl) in replacements {
                if start > cursor {
                    out.extend(old_iter.by_ref().take(start - cursor));
                }
                let _ = old_iter.by_ref().take(end - start).count();
                out.extend(repl);
                cursor = end;
            }
            out.extend(old_iter);
            *list = out;
        }
    }
}

pub fn apply_translations(
    root: &mut Value,
    entries: &[PatchEntry],
    problems: &mut Vec<String>,
    wrap: Option<&PatchWrapOpts<'_>>,
    stat: &mut PatchStat,
    bad_indices: &mut HashSet<usize>,
) {
    let refs: Vec<&PatchEntry> = entries.iter().collect();
    apply_translations_refs(root, &refs, problems, wrap, stat, bad_indices);
}

pub fn fix_ace_cmds(v: &mut Value) {
    match v {
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                if is_cmd(item) {
                    if let Some(o) = item.as_object_mut() {
                        if !o.contains_key("__c") && o.len() == 3 {
                            let mut next = Map::with_capacity(4);
                            next.insert("__c".to_string(), json!("RPG::EventCommand"));
                            for (k, val) in std::mem::take(o) {
                                next.insert(k, val);
                            }
                            *o = next;
                        }
                    }
                }
                fix_ace_cmds(item);
            }
        }
        Value::Object(map) => {
            for val in map.values_mut() {
                fix_ace_cmds(val);
            }
        }
        _ => {}
    }
}

fn fmt_lang(work: &Value, orig: &str) -> String {
    static IND_RE: OnceLock<Regex> = OnceLock::new();
    let indent_str = IND_RE
        .get_or_init(|| Regex::new(r"\n([ \t]+)\S").unwrap())
        .captures(orig)
        .map(|cap| {
            let ws = &cap[1];
            if ws.starts_with('\t') {
                "\t".to_string()
            } else {
                " ".repeat(ws.len().min(10))
            }
        });
    let s = if let Some(ref ind) = indent_str {
        let mut buf = Vec::with_capacity(orig.len());
        let fmt = serde_json::ser::PrettyFormatter::with_indent(ind.as_bytes());
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
        if work.serialize(&mut ser).is_ok() {
            String::from_utf8(buf).unwrap_or_else(|_| serde_json::to_string(work).unwrap_or_default())
        } else {
            serde_json::to_string(work).unwrap_or_default()
        }
    } else {
        serde_json::to_string(work).unwrap_or_default()
    };
    if orig.contains("\r\n") {
        s.replace('\n', "\r\n")
    } else {
        s
    }
}

pub fn build_patch(
    files: &[PatchFile],
    entries: &[PatchEntry],
    opts: &PatchBuildOptions<'_>,
) -> PatchBuildResult {
    let mut by_file: HashMap<&str, Vec<&PatchEntry>> = HashMap::new();
    let mut stat = PatchStat::default();
    for e in entries {
        if is_applicable(e) {
            by_file.entry(e.file.as_str()).or_default().push(e);
        }
        match e.status.as_str() {
            "pending" | "translating" => stat.pending += 1,
            "error" => stat.error += 1,
            "skipped" => stat.skipped += 1,
            _ => {}
        }
    }

    let mut out = Vec::new();
    let mut problems = Vec::new();
    let mut warnings = Vec::new();
    let src = if opts.src.is_empty() {
        "all"
    } else {
        opts.src.as_str()
    };

    for f in files {
        let Some(es) = by_file.get(f.path.as_str()) else {
            continue;
        };
        let is_pl = is_plugins_path(&f.path);
        let (orig, mut work, pj) = if is_pl {
            match parse_plugins_js(&f.text) {
                Some(mut p) => {
                    let orig_arr = std::mem::replace(&mut p.arr, Value::Null);
                    let work_arr = orig_arr.clone();
                    (orig_arr, work_arr, Some(p))
                }
                None => {
                    problems.push(format!("{}: file asli tidak bisa dibaca", f.path));
                    continue;
                }
            }
        } else {
            match serde_json::from_str::<Value>(&f.text) {
                Ok(v) => (v.clone(), v, None),
                Err(_) => {
                    problems.push(format!("{}: file asli tidak bisa dibaca", f.path));
                    continue;
                }
            }
        };

        let mut pr = Vec::new();
        let mut bad_idx = HashSet::new();
        let mut st = PatchStat::default();
        let mut applied_count = es.len();
        apply_translations_refs(&mut work, es, &mut pr, opts.wrap.as_ref(), &mut st, &mut bad_idx);
        if !bad_idx.is_empty() {
            warnings.extend(pr);
            stat.mismatch += bad_idx.len();
            let use_es: Vec<&PatchEntry> = es
                .iter()
                .enumerate()
                .filter(|(i, _)| !bad_idx.contains(i))
                .map(|(_, &e)| e)
                .collect();
            applied_count = use_es.len();
            work = orig.clone();
            pr = Vec::new();
            st = PatchStat::default();
            let mut dummy_bad = HashSet::new();
            apply_translations_refs(
                &mut work,
                &use_es,
                &mut pr,
                opts.wrap.as_ref(),
                &mut st,
                &mut dummy_bad,
            );
        }
        stat.wrapped += st.wrapped;
        stat.paged += st.paged;
        stat.tagged += st.tagged;
        stat.long += st.long;
        if applied_count == 0 {
            continue;
        }

        let is_lang = is_lang_path(&f.path);
        let text = if let Some(ref pjs) = pj {
            build_plugins_js(pjs, &work)
        } else if is_lang {
            fmt_lang(&work, &f.text)
        } else {
            serde_json::to_string(&work).unwrap_or_default()
        };
        drop(work);

        let re = if pj.is_some() {
            parse_plugins_js(&text).map(|p| p.arr)
        } else {
            serde_json::from_str::<Value>(&text).ok()
        };
        let Some(mut re_val) = re else {
            pr.push(format!("{}: hasil tidak bisa dibaca ulang", f.path));
            problems.extend(pr);
            continue;
        };
        if pr.is_empty() {
            pr.extend(diff_guard(&orig, &re_val, &f.path, opts.allow.as_ref(), src));
        }
        drop(orig);

        let mut rv_bytes = None;
        if pr.is_empty() && is_rvdata2_path(&f.path) {
            // Reuse parsed `re_val` instead of parsing `text` a second time.
            fix_ace_cmds(&mut re_val);
            match view_to_marshal(&re_val) {
                Ok(data) => match marshal_to_view(&data) {
                    Ok(round) if round == re_val => rv_bytes = Some(data),
                    Ok(_) => pr.push(format!(
                        "{}: hasil rvdata2 tidak sama dengan data yang diterjemahkan",
                        f.path
                    )),
                    Err(e) => pr.push(format!("{}: gagal memverifikasi rvdata2 ({e})", f.path)),
                },
                Err(e) => pr.push(format!("{}: gagal menulis rvdata2 ({e})", f.path)),
            }
        }
        if !pr.is_empty() {
            problems.extend(pr);
            continue;
        }
        let data = rv_bytes.unwrap_or_else(|| {
            if is_lang && opts.bom.get(&f.path).copied().unwrap_or(false) {
                let mut out_b = Vec::with_capacity(3 + text.len());
                out_b.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
                out_b.extend_from_slice(text.as_bytes());
                out_b
            } else {
                text.into_bytes()
            }
        });
        out.push((f.path.clone(), data));
        stat.files += 1;
        stat.applied += applied_count;
    }

    let mut lines = vec![
        "RPG Maker Translator - patch-report".to_string(),
        format!("Tanggal: {}", Utc::now().to_rfc3339()),
        format!("Model: {}", opts.model),
    ];
    lines.extend(opts.notes.iter().cloned());
    lines.extend([
        format!("File diubah: {}", stat.files),
        format!("Teks diterapkan: {}", stat.applied),
        format!("Teks dipecah ulang agar muat: {}", stat.wrapped),
        format!(
            "Kotak pesan tambahan dari dialog yang lebih dari batas baris: {}",
            stat.paged
        ),
        format!(
            "Dialog diberi <WordWrap> (plugin Message Core): {}",
            stat.tagged
        ),
        format!(
            "Deskripsi/profil lebih dari 2 baris (mungkin terpotong di game): {}",
            stat.long
        ),
        format!("Belum diterjemahkan (tetap asli): {}", stat.pending),
        format!("Error (tetap asli): {}", stat.error),
        format!("Dilewati: {}", stat.skipped),
        format!(
            "Posisi tidak cocok dengan file asli (tetap asli): {}",
            stat.mismatch
        ),
    ]);
    if !warnings.is_empty() {
        lines.push(String::new());
        lines.extend(warnings.iter().take(50).cloned());
        if warnings.len() > 50 {
            lines.push(format!("...dan {} lainnya", warnings.len() - 50));
        }
    }
    lines.push(String::new());
    for (name, _) in &out {
        lines.push(name.clone());
    }

    let ok = problems.is_empty() && !out.is_empty();
    let empty = problems.is_empty() && out.is_empty();
    PatchBuildResult {
        ok,
        empty,
        problems,
        warnings,
        files: out,
        report: lines.join("\n"),
        stat,
    }
}

pub fn export_patch_zip(out_zip: &Path, result: &PatchBuildResult) -> Result<(), RpgtlError> {
    if !result.ok {
        return Err(RpgtlError::DiffGuard(result.problems.join("; ")));
    }
    let iter = result
        .files
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .chain(std::iter::once(("patch-report.txt", result.report.as_bytes())));
    write_zip_to_file_refs(out_zip, iter, true)
}

pub fn export_rgss3a_patch<R: Read + Seek, W: Write>(
    orig_rgss3a: &mut R,
    out_rgss3a: &mut W,
    result: &PatchBuildResult,
) -> Result<RgssRebuildReport, RpgtlError> {
    if !result.ok {
        return Err(RpgtlError::DiffGuard(result.problems.join("; ")));
    }
    let repl: HashMap<String, &[u8]> = result
        .files
        .iter()
        .filter(|(name, _)| is_rvdata2_path(name))
        .map(|(name, data)| (name.clone(), data.as_slice()))
        .collect();
    rebuild_rgss3a_refs(orig_rgss3a, out_rgss3a, &repl)
}
