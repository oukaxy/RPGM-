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
use crate::extract::{is_cmd, is_lang_path, note_tag_regex, rb_lit_regex, read_multi, read_run, RunPiece, VarRun};
use crate::marshal::{marshal_to_view, view_to_marshal};
use crate::plugins::{build_plugins_js, parse_plugins_js, set_deep, PluginAllow};
use crate::rgss3a::{rebuild_rgss3a, RgssRebuildReport};
use crate::text::{measure_line_px, split_pages, vis_width, wrap_lines, TextMeasurer};
use crate::zip_io::write_zip_to_file;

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

fn is_applicable(e: &PatchEntry) -> bool {
    (e.status == "done" || e.status == "edited") && !e.translation.trim().is_empty()
}

fn nz(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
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
    static RE: OnceLock<Regex> = OnceLock::new();
    let s2 = RE
        .get_or_init(|| Regex::new(r"#([{$@])").unwrap())
        .replace_all(s, "$1");
    s2.trim_end_matches('\\').to_string()
}

fn collapse_nl(s: &str) -> String {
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
    for (i, ch) in s.char_indices() {
        if ch == '￥' || ch == ' ' {
            let end = i + ch.len_utf8();
            chunks.push(&s[cur_start..end]);
            cur_start = end;
        }
    }
    if cur_start < s.len() {
        chunks.push(&s[cur_start..]);
    }
    let goal = (s.chars().count() + n - 1) / n;
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in chunks {
        if !cur.is_empty()
            && out.len() < n - 1
            && cur.chars().count() + c.chars().count() > goal
        {
            out.push(cur);
            cur = c.to_string();
        } else {
            cur.push_str(c);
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
        let mut s = x.to_string();
        for e in &exprs {
            s = s.replace(e, "xxxxxx");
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
    let clean = t.replace('￥', " ");
    for word in clean.split_whitespace() {
        let cand = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if !cur.is_empty() && vis(&cand) > w {
            lines.push(cur);
            cur = word.to_string();
        } else {
            cur = cand;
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
    format!("{}{suffix}", lines.join("￥"))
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
    let parts: Vec<&str> = t.match_indices("\\|").map(|(i, _)| {
        let seg = &t[start..i + 2];
        start = i + 2;
        seg
    }).collect();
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
    let words: Vec<&str> = t.split_whitespace().collect();
    let total = words.join(" ").chars().count();
    let goal = (total + n - 1) / n;
    let mut out = Vec::new();
    let mut cur = String::new();
    for w in words {
        let add_len = if cur.is_empty() {
            w.chars().count()
        } else {
            cur.chars().count() + 1 + w.chars().count()
        };
        if !cur.is_empty() && out.len() < n - 1 && add_len > goal {
            out.push(cur);
            cur = w.to_string();
        } else if cur.is_empty() {
            cur = w.to_string();
        } else {
            cur.push(' ');
            cur.push_str(w);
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

pub fn apply_translations(
    root: &mut Value,
    entries: &[PatchEntry],
    problems: &mut Vec<String>,
    wrap: Option<&PatchWrapOpts<'_>>,
    stat: &mut PatchStat,
    bad_indices: &mut HashSet<usize>,
) {
    let mut blocks: HashMap<String, Vec<(Vec<Value>, usize)>> = HashMap::new();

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
            if let Some((_, list_path)) = p.split_last() {
                let k = serde_json::to_string(list_path).unwrap();
                blocks.entry(k).or_default().push((p, idx));
            }
            continue;
        }
        if e.category == "script-teks" && p.len() >= 3 {
            let nth = p[p.len() - 1].as_u64().unwrap_or(0) as usize;
            let holder_p = &p[..p.len() - 2];
            let Some(slot) = get_at_mut(root, holder_p) else {
                problems.push(format!("{} {}: script tidak cocok dengan file asli", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            };
            let Some(orig_s) = slot.as_str().map(str::to_string) else {
                problems.push(format!("{} {}: script tidak cocok dengan file asli", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            };
            let mut cur_n = 0usize;
            let mut hit = false;
            let lead = e.meta.get("lead").and_then(Value::as_str).unwrap_or("");
            let trail = e.meta.get("trail").and_then(Value::as_str).unwrap_or("");
            let replaced = rb_lit_regex()
                .replace_all(&orig_s, |caps: &regex::Captures| {
                    let n = cur_n;
                    cur_n += 1;
                    if n != nth {
                        return caps[0].to_string();
                    }
                    hit = true;
                    let dq = caps.get(1).is_some();
                    let mut t = collapse_nl(&e.translation).trim().to_string();
                    t = if dq {
                        t.replace('"', "'")
                    } else {
                        t.replace('\'', "’")
                    };
                    t = clean_ruby_hash(&t);
                    let q = if dq { '"' } else { '\'' };
                    format!("{q}{lead}{t}{trail}{q}")
                })
                .into_owned();
            if !hit {
                problems.push(format!("{} {}: string ke-{nth} tidak ditemukan di file asli", e.file, e.path));
                bad_indices.insert(idx);
            } else {
                *slot = Value::String(replaced);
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
                problems.push(format!("{} {}: rentetan script tidak cocok dengan file asli", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            };
            if nz(&rn.text) != nz(&e.original) {
                problems.push(format!("{} {}: teks asli di posisi ini berbeda (posisi bergeser)", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            }
            let lead = e.meta.get("lead").and_then(Value::as_str).unwrap_or("");
            let trail = e.meta.get("trail").and_then(Value::as_str).unwrap_or("");
            let tr_one = collapse_nl(&e.translation.replace('\r', "")).trim().to_string();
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
            if bad_msg.is_none() && segs.iter().enumerate().any(|(g, s)| gaps[g] == 0 && !s.trim().is_empty()) {
                bad_msg = Some("teks di antara dua ekspresi tidak punya baris untuk menampungnya".to_string());
            }
            if let Some(msg) = bad_msg {
                problems.push(format!("{} {}: {msg}", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            }
            let mut chunks: Vec<Vec<String>> = segs
                .iter()
                .enumerate()
                .map(|(g, s)| if gaps[g] > 0 { split_n(s, gaps[g]) } else { vec![] })
                .collect();
            let mut g = 0;
            for (k, pc) in rn.pieces.iter().enumerate() {
                match pc {
                    RunPiece::Expr(_) => g += 1,
                    RunPiece::Lit { lead: pl, q, trail: pt, .. } => {
                        let mut body = chunks[g].remove(0);
                        body = if *q == '"' {
                            body.replace('"', "'")
                        } else {
                            body.replace('\'', "’")
                        };
                        body = clean_ruby_hash(&body);
                        list_val[i + k]["parameters"][4] = Value::String(format!("{pl}{q}{body}{q}{pt}"));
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
                problems.push(format!("{} {}: string script multi-baris tidak cocok", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            };
            let Some(ml) = read_multi(list_val, i).filter(|m| m.n == n) else {
                problems.push(format!("{} {}: string script multi-baris tidak cocok dengan file asli", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            };
            if nz(&ml.segs.join(" ")) != nz(&e.original) {
                problems.push(format!("{} {}: teks asli di posisi ini berbeda (posisi bergeser)", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            }
            let dq = ml.q == '"';
            let lead: Vec<&str> = e.meta.get("lead").and_then(Value::as_str).unwrap_or("").split('\n').collect();
            let trail: Vec<&str> = e.meta.get("trail").and_then(Value::as_str).unwrap_or("").split('\n').collect();
            let needed = n as isize - (lead.len() as isize - 1) - (trail.len() as isize - 1);
            if needed < 1 {
                problems.push(format!("{} {}: struktur baris string tidak valid", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            }
            static RE_HASH: OnceLock<Regex> = OnceLock::new();
            let mut t2 = e.translation.replace('\r', "").trim().to_string();
            t2 = if dq { t2.replace('"', "'") } else { t2.replace('\'', "’") };
            t2 = RE_HASH.get_or_init(|| Regex::new(r"#([{$@])").unwrap()).replace_all(&t2, "$1").into_owned();
            let body: Vec<String> = fit_lines(&t2, needed as usize)
                .into_iter()
                .map(|x| x.trim_end_matches('\\').to_string())
                .collect();
            let mut segs: Vec<String> = lead[..lead.len() - 1].iter().map(|s| s.to_string()).collect();
            segs.push(format!("{}{}", lead.last().unwrap(), body[0]));
            segs.extend(body.into_iter().skip(1));
            segs.last_mut().unwrap().push_str(trail[0]);
            segs.extend(trail.iter().skip(1).map(|s| s.to_string()));
            if segs.len() != n {
                problems.push(format!("{} {}: jumlah baris hasil tidak sama dengan aslinya", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            }
            for (k, x) in segs.into_iter().enumerate() {
                let cur = list_val[i + k]["parameters"][0].as_str().unwrap_or("").to_string();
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
        if p.iter().any(|v| v == &json!("@json")) {
            let quoted = e.meta.get("quoted").and_then(Value::as_bool).unwrap_or(false);
            let prefix = e.meta.get("prefix").and_then(Value::as_str).unwrap_or("");
            let ws_lead = e.original.chars().take_while(|&c| c == ' ' || c == '\u{3000}').collect::<String>();
            let ws_trail = e.original.chars().rev().take_while(|&c| c == ' ' || c == '\u{3000}').collect::<String>().chars().rev().collect::<String>();
            let inner = if quoted {
                e.translation.trim().to_string()
            } else {
                collapse_nl(&e.translation).trim().to_string()
            };
            let full = format!("{prefix}{ws_lead}{inner}{ws_trail}");
            if let Err(err) = set_deep(root, &p, &full, &e.original, quoted) {
                problems.push(format!("{} {}: {err}", e.file, e.path));
                bad_indices.insert(idx);
            }
            continue;
        }
        if e.category == "note-tag" && p.len() >= 3 {
            let nth = p[p.len() - 1].as_u64().unwrap_or(0) as usize;
            let tag = p[p.len() - 2].as_str().unwrap_or("");
            let note_p = &p[..p.len() - 2];
            let Some(slot) = get_at_mut(root, note_p) else {
                problems.push(format!("{} {}: note tidak cocok dengan file asli", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            };
            let Some(orig_s) = slot.as_str().map(str::to_string) else {
                problems.push(format!("{} {}: note tidak cocok dengan file asli", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            };
            let re = note_tag_regex(tag);
            let mut cur_n = 0usize;
            let mut hit = false;
            let lead = e.meta.get("lead").and_then(Value::as_str).unwrap_or("");
            let trail = e.meta.get("trail").and_then(Value::as_str).unwrap_or("");
            let crlf = e.meta.get("crlf").and_then(Value::as_bool).unwrap_or(false);
            let replaced = re
                .replace_all(&orig_s, |caps: &regex::Captures| {
                    let n = cur_n;
                    cur_n += 1;
                    if n != nth {
                        return caps[0].to_string();
                    }
                    hit = true;
                    let mut t = e.translation.replace(['<', '>'], "").trim().to_string();
                    if crlf {
                        t = t.replace("\r\n", "\n").replace('\n', "\r\n");
                    }
                    let all = &caps[0];
                    let raw = &caps[1];
                    format!("{}{lead}{t}{trail}>", &all[..all.len() - raw.len() - 1])
                })
                .into_owned();
            if !hit {
                problems.push(format!("{} {}: tag {tag} ke-{nth} tidak ditemukan di file asli", e.file, e.path));
                bad_indices.insert(idx);
            } else {
                *slot = Value::String(replaced);
            }
            continue;
        }

        let Some(slot) = get_at_mut(root, &p) else {
            problems.push(format!("{} {}: path tidak cocok dengan file asli", e.file, e.path));
            bad_indices.insert(idx);
            continue;
        };
        let Some(old) = slot.as_str().map(str::to_string) else {
            problems.push(format!("{} {}: path tidak cocok dengan file asli", e.file, e.path));
            bad_indices.insert(idx);
            continue;
        };
        if e.kind == "choice" && nz(&old) != nz(&e.original) {
            problems.push(format!("{} {}: teks asli di posisi ini berbeda (posisi bergeser)", e.file, e.path));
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
        if e.kind == "field" && e.category != "plugin" && (key_str == "description" || key_str == "profile") {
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
        *slot = Value::String(new_val.clone());

        if e.kind == "choice" && p.len() >= 4 {
            let i = p[p.len() - 4].as_u64().unwrap_or(0) as usize;
            let k = p[p.len() - 1].as_i64().unwrap_or(0);
            if let Some(list) = get_at_mut(root, &p[..p.len() - 4]).and_then(Value::as_array_mut) {
                sync_402(list, i, k, &old, &new_val);
            }
        }
    }

    for (list_key, mut arr) in blocks {
        let Ok(list_p) = serde_json::from_str::<Vec<Value>>(&list_key) else {
            continue;
        };
        arr.sort_by(|a, b| {
            let ia = a.0.last().and_then(Value::as_u64).unwrap_or(0);
            let ib = b.0.last().and_then(Value::as_u64).unwrap_or(0);
            ib.cmp(&ia)
        });
        let Some(list) = get_at_mut(root, &list_p).and_then(Value::as_array_mut) else {
            continue;
        };
        for (p, idx) in arr {
            let e = &entries[idx];
            let i = p.last().and_then(Value::as_u64).unwrap_or(0) as usize;
            let Some(head) = list.get(i).cloned() else {
                problems.push(format!("{} {}: header blok tidak cocok dengan file asli", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            };
            let body = match head.get("code").and_then(Value::as_i64) {
                Some(101) => 401,
                Some(105) => 405,
                _ => {
                    problems.push(format!("{} {}: header blok tidak cocok dengan file asli", e.file, e.path));
                    bad_indices.insert(idx);
                    continue;
                }
            };
            let mut j = i + 1;
            let mut orig_lines = Vec::new();
            while j < list.len() && list[j].get("code").and_then(Value::as_i64) == Some(body) {
                orig_lines.push(
                    list[j]
                        .get("parameters")
                        .and_then(|x| x.get(0))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                );
                j += 1;
            }
            if nz(&orig_lines.join("\n")) != nz(&e.original) {
                problems.push(format!("{} {}: teks asli di posisi ini berbeda (posisi bergeser)", e.file, e.path));
                bad_indices.insert(idx);
                continue;
            }
            let mut lines: Vec<String> = e.translation.trim_matches('\n').split('\n').map(str::to_string).collect();
            let mut pages: Vec<Vec<String>> = vec![lines.clone()];
            if body == 401 {
                if let Some(w) = wrap {
                    let face = head
                        .get("parameters")
                        .and_then(|x| x.get(0))
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.is_empty());
                    let box_w = if face { w.face } else { w.width };
                    if w.tag {
                        let low_t = e.translation.to_lowercase();
                        let low_o = e.original.to_lowercase();
                        if !low_t.contains("</wordwrap>") && !low_o.contains("</wordwrap>") {
                            static WW_RE: OnceLock<Regex> = OnceLock::new();
                            static BR_RE: OnceLock<Regex> = OnceLock::new();
                            let joined = lines
                                .iter()
                                .map(|x| x.trim())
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
                            pages = split
                                .into_iter()
                                .map(|pg| vec![format!("<WordWrap>{}", pg.join(" "))])
                                .collect();
                            stat.tagged += 1;
                            if pages.len() > 1 {
                                stat.paged += pages.len() - 1;
                            }
                        }
                    } else {
                        if let Some(wl) = wrap_lines(&e.translation, box_w, &measure_fn) {
                            lines = wl;
                            stat.wrapped += 1;
                        }
                        pages = if box_w > 0.0 && w.rows > 0 {
                            split_pages(&lines, w.rows)
                        } else {
                            vec![lines]
                        };
                        if pages.len() > 1 {
                            stat.paged += pages.len() - 1;
                        }
                    }
                }
            }

            let indent = head.get("indent").cloned().unwrap_or(json!(0));
            let mut repl = Vec::new();
            for (k, pg) in pages.into_iter().enumerate() {
                if k > 0 {
                    repl.push(head.clone());
                }
                for t in pg {
                    let mut cmd = Map::new();
                    cmd.insert("code".to_string(), json!(body));
                    cmd.insert("indent".to_string(), indent.clone());
                    cmd.insert("parameters".to_string(), json!([t]));
                    repl.push(Value::Object(cmd));
                }
            }
            list.splice((i + 1)..j, repl);
        }
    }
}

pub fn fix_ace_cmds(v: &mut Value) {
    match v {
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                if is_cmd(item) {
                    if let Some(o) = item.as_object_mut() {
                        if !o.contains_key("__c") && o.len() == 3 {
                            let mut next = Map::new();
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
        let mut buf = Vec::new();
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
    let mut by_file: HashMap<&str, Vec<PatchEntry>> = HashMap::new();
    let mut stat = PatchStat::default();
    for e in entries {
        by_file.entry(e.file.as_str()).or_default().push(e.clone());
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
    let plugins_re = Regex::new(r"(?:^|/)js/plugins\.js$").unwrap();
    let src = if opts.src.is_empty() { "all" } else { opts.src.as_str() };

    for f in files {
        let Some(all_es) = by_file.get(f.path.as_str()) else {
            continue;
        };
        let es: Vec<PatchEntry> = all_es.iter().filter(|e| is_applicable(e)).cloned().collect();
        if es.is_empty() {
            continue;
        }
        let is_pl = plugins_re.is_match(&f.path);
        let (orig, mut work, pj) = if is_pl {
            match parse_plugins_js(&f.text) {
                Some(p) => (p.arr.clone(), p.arr.clone(), Some(p)),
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
        let mut use_es = es.clone();
        apply_translations(&mut work, &use_es, &mut pr, opts.wrap.as_ref(), &mut st, &mut bad_idx);
        if !bad_idx.is_empty() {
            warnings.extend(pr);
            stat.mismatch += bad_idx.len();
            use_es = es
                .into_iter()
                .enumerate()
                .filter(|(i, _)| !bad_idx.contains(i))
                .map(|(_, e)| e)
                .collect();
            work = orig.clone();
            pr = Vec::new();
            st = PatchStat::default();
            let mut dummy_bad = HashSet::new();
            apply_translations(&mut work, &use_es, &mut pr, opts.wrap.as_ref(), &mut st, &mut dummy_bad);
        }
        stat.wrapped += st.wrapped;
        stat.paged += st.paged;
        stat.tagged += st.tagged;
        stat.long += st.long;
        if use_es.is_empty() {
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
        let re = if pj.is_some() {
            parse_plugins_js(&text).map(|p| p.arr)
        } else {
            serde_json::from_str::<Value>(&text).ok()
        };
        let Some(re_val) = re else {
            pr.push(format!("{}: hasil tidak bisa dibaca ulang", f.path));
            problems.extend(pr);
            continue;
        };
        if pr.is_empty() {
            pr.extend(diff_guard(&orig, &re_val, &f.path, opts.allow.as_ref(), src));
        }

        let mut rv_bytes = None;
        if pr.is_empty() && f.path.to_lowercase().ends_with(".rvdata2") {
            let mut w2: Value = serde_json::from_str(&text).unwrap();
            fix_ace_cmds(&mut w2);
            match view_to_marshal(&w2) {
                Ok(data) => match marshal_to_view(&data) {
                    Ok(round) if round == w2 => rv_bytes = Some(data),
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
        stat.applied += use_es.len();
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
        format!("Kotak pesan tambahan dari dialog yang lebih dari batas baris: {}", stat.paged),
        format!("Dialog diberi <WordWrap> (plugin Message Core): {}", stat.tagged),
        format!("Deskripsi/profil lebih dari 2 baris (mungkin terpotong di game): {}", stat.long),
        format!("Belum diterjemahkan (tetap asli): {}", stat.pending),
        format!("Error (tetap asli): {}", stat.error),
        format!("Dilewati: {}", stat.skipped),
        format!("Posisi tidak cocok dengan file asli (tetap asli): {}", stat.mismatch),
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
    let mut entries = result.files.clone();
    entries.push(("patch-report.txt".to_string(), result.report.as_bytes().to_vec()));
    write_zip_to_file(out_zip, &entries, true)
}

pub fn export_rgss3a_patch<R: Read + Seek, W: Write>(
    orig_rgss3a: &mut R,
    out_rgss3a: &mut W,
    result: &PatchBuildResult,
) -> Result<RgssRebuildReport, RpgtlError> {
    if !result.ok {
        return Err(RpgtlError::DiffGuard(result.problems.join("; ")));
    }
    let repl: HashMap<String, Vec<u8>> = result
        .files
        .iter()
        .filter(|(name, _)| name.to_lowercase().ends_with(".rvdata2"))
        .cloned()
        .collect();
    rebuild_rgss3a(orig_rgss3a, out_rgss3a, &repl)
}
