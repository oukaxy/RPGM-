use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::OnceLock;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use fancy_regex::Regex as FancyRegex;
use flate2::read::ZlibDecoder;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::error::RpgtlError;
use crate::marshal::marshal_to_view;
use crate::plugins::{allow_sets, auto_param, looks_struct, nested_leaves, PluginAllow};
use crate::text::{is_translatable, key_only};
use crate::vocab::{detect_lang, is_ja, lang_allowed, replace_esc, LangSkipStats, ESC_PATTERN};

pub const NOTE_TAGS: &[&str] = &["図鑑特徴"];
const SYS_LISTS: &[&str] = &["skillTypes", "weaponTypes", "armorTypes", "equipTypes", "elements"];
const SYS_LISTS_ACE: &[&str] = &["skill_types", "weapon_types", "armor_types", "elements"];

pub fn db_fields(base: &str) -> Option<&'static [&'static str]> {
    Some(match base {
        "Actors" => &["name", "nickname", "profile"],
        "Classes" => &["name"],
        "Skills" => &["name", "description", "message1", "message2"],
        "Items" => &["name", "description"],
        "Weapons" => &["name", "description"],
        "Armors" => &["name", "description"],
        "Enemies" => &["name"],
        "States" => &["name", "message1", "message2", "message3", "message4"],
        _ => return None,
    })
}

pub fn db_cat(base: &str, field: &str) -> String {
    let b = base.to_lowercase();
    if matches!(base, "Skills" | "Items" | "Weapons" | "Armors") {
        return match field {
            "name" => format!("{b}-label"),
            "description" => format!("{b}-deskripsi"),
            _ => b,
        };
    }
    if (field == "name" && matches!(base, "Classes" | "Enemies" | "States"))
        || (base == "Actors" && field == "nickname")
    {
        return format!("{b}-label");
    }
    b
}

pub fn normalize_data_path(p: &str) -> Option<String> {
    static ACE_RE: OnceLock<Regex> = OnceLock::new();
    let ace_re = ACE_RE.get_or_init(|| {
        Regex::new(r"(?i)^(?:System|Map\d+|CommonEvents|Troops|Actors|Classes|Skills|Items|Weapons|Armors|Enemies|States)\.rvdata2$").unwrap()
    });
    let fixed = p.replace('\\', "/");
    let parts: Vec<&str> = fixed.split('/').collect();
    if parts.len() >= 2
        && parts[parts.len() - 2].eq_ignore_ascii_case("data")
        && ace_re.is_match(parts[parts.len() - 1])
    {
        return Some(format!("Data/{}", parts[parts.len() - 1]));
    }
    let idx = parts.iter().rposition(|&x| x.eq_ignore_ascii_case("data"))?;
    if idx != parts.len() - 2 || !parts[idx + 1].to_lowercase().ends_with(".json") {
        return None;
    }
    let www = if idx > 0 && parts[idx - 1].eq_ignore_ascii_case("www") {
        "www/"
    } else {
        ""
    };
    Some(format!("{www}data/{}", parts[idx + 1]))
}

pub fn is_lang_path(path: &str) -> bool {
    let low = path.replace('\\', "/").to_lowercase();
    let trimmed = low.strip_prefix("./").unwrap_or(&low);
    trimmed.starts_with("languages/") && trimmed.ends_with(".json")
}

pub fn rb_lit_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#""((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'"#).unwrap())
}

pub fn note_tag_regex(tag: &str) -> Regex {
    static CACHE: OnceLock<std::sync::Mutex<HashMap<String, Regex>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap();
    if let Some(re) = guard.get(tag) {
        return re.clone();
    }
    let pat = format!(r"(?s)<{}[:：]([\s\S]*?)>", regex::escape(tag));
    let re = Regex::new(&pat).expect("note_tag regex");
    guard.insert(tag.to_string(), re.clone());
    re
}

pub fn is_comment_text(s: &str, src: &str) -> Option<&'static str> {
    if !is_translatable(s, src) {
        return None;
    }
    static RISKY: OnceLock<Regex> = OnceLock::new();
    static WORD: OnceLock<Regex> = OnceLock::new();
    let stripped = replace_esc(s, "");
    let t = stripped.trim();
    if RISKY
        .get_or_init(|| Regex::new(r"[=$@{}]|[A-Za-z0-9_]_[A-Za-z0-9_]").unwrap())
        .is_match(t)
    {
        return None;
    }
    let words = WORD
        .get_or_init(|| Regex::new(r"[A-Za-z']+").unwrap())
        .find_iter(t)
        .count();
    let ja = is_ja(t);
    let esc = stripped != s;
    let non_latin = src == "all" && t.chars().any(|c| (c as u32) > 0x7f);
    if !ja && !non_latin && words < 3 {
        return None;
    }
    let long = if ja {
        t.chars().count() >= 10 || t.ends_with(['。', '！', '？', '…', '」', '』'])
    } else {
        words >= 4
    };
    if esc {
        Some("comment")
    } else if long {
        Some("comment-teks")
    } else {
        Some("comment-label")
    }
}

#[derive(Debug, Clone)]
pub struct MultiScript {
    pub n: usize,
    pub q: char,
    pub at: usize,
    pub segs: Vec<String>,
    pub tail: String,
    pub end_re: Regex,
}

pub fn read_multi(list: &[Value], i: usize) -> Option<MultiScript> {
    let c = list.get(i)?;
    let code = c.get("code")?.as_i64()?;
    if code != 355 && code != 655 {
        return None;
    }
    let s = c.get("parameters")?.get(0)?.as_str()?;
    let rest = rb_lit_regex()
        .replace_all(s, |caps: &regex::Captures| " ".repeat(caps[0].len()))
        .into_owned();
    let q_pos = rest.find(['"', '\''])?;
    if rest[..q_pos].contains('#') {
        return None;
    }
    let q = rest.as_bytes()[q_pos] as char;
    static END_DQ: OnceLock<Regex> = OnceLock::new();
    static END_SQ: OnceLock<Regex> = OnceLock::new();
    let end_re = if q == '"' {
        END_DQ
            .get_or_init(|| Regex::new(r#"(?s)^((?:[^"\\]|\\[\s\S])*)\x22"#).unwrap())
            .clone()
    } else {
        END_SQ
            .get_or_init(|| Regex::new(r"(?s)^((?:[^'\\]|\\[\s\S])*)'").unwrap())
            .clone()
    };
    if end_re.is_match(&s[q_pos + 1..]) {
        return None;
    }
    let mut segs = vec![s[q_pos + 1..].to_string()];
    let max_j = list.len().min(i + 61);
    for j in (i + 1)..max_j {
        let d = &list[j];
        if d.get("code").and_then(Value::as_i64) != Some(655) {
            return None;
        }
        let t = d.get("parameters").and_then(|p| p.get(0)).and_then(Value::as_str)?;
        if let Some(em) = end_re.captures(t) {
            let m0 = em.get(0).unwrap();
            segs.push(em[1].to_string());
            return Some(MultiScript {
                n: j - i + 1,
                q,
                at: q_pos,
                segs,
                tail: t[m0.end()..].to_string(),
                end_re,
            });
        }
        segs.push(t.to_string());
    }
    None
}

#[derive(Debug, Clone)]
pub enum RunPiece {
    Lit {
        lead: String,
        q: char,
        body: String,
        trail: String,
    },
    Expr(String),
}

#[derive(Debug, Clone)]
pub struct VarRun {
    pub n: usize,
    pub pieces: Vec<RunPiece>,
    pub text: String,
}

pub fn lit_fancy_regex() -> &'static FancyRegex {
    static RE: OnceLock<FancyRegex> = OnceLock::new();
    RE.get_or_init(|| FancyRegex::new(r#"^(\s*)(["'])((?:(?!\2)[^\\]|\\[\s\S])*)\2(\s*)$"#).unwrap())
}

pub fn expr_fancy_regex() -> &'static FancyRegex {
    static RE: OnceLock<FancyRegex> = OnceLock::new();
    RE.get_or_init(|| {
        let pat = format!(r"^\s*(?:{})\s*$", ESC_PATTERN);
        FancyRegex::new(&pat).unwrap()
    })
}

pub fn read_run(list: &[Value], i: usize) -> Option<VarRun> {
    let c0 = list.get(i)?;
    if c0.get("code")?.as_i64()? != 122 {
        return None;
    }
    let p0 = c0.get("parameters")?.as_array()?;
    if p0.get(3).and_then(Value::as_i64) != Some(4) || !p0.get(4).is_some_and(Value::is_string) {
        return None;
    }
    let mut pieces = Vec::new();
    let max_j = list.len().min(i + 120);
    for j in i..max_j {
        let c = &list[j];
        if c.get("code").and_then(Value::as_i64) != Some(122) {
            break;
        }
        let Some(p) = c.get("parameters").and_then(Value::as_array) else {
            break;
        };
        if p.get(3).and_then(Value::as_i64) != Some(4)
            || p.get(0) != p0.get(0)
            || p.get(1) != p0.get(1)
            || p.get(2) != p0.get(2)
        {
            break;
        }
        let Some(s) = p.get(4).and_then(Value::as_str) else {
            break;
        };
        if let Ok(Some(cap)) = lit_fancy_regex().captures(s) {
            pieces.push(RunPiece::Lit {
                lead: cap[1].to_string(),
                q: cap[2].chars().next().unwrap(),
                body: cap[3].to_string(),
                trail: cap[4].to_string(),
            });
        } else if expr_fancy_regex().is_match(s).unwrap_or(false) {
            pieces.push(RunPiece::Expr(s.trim().to_string()));
        } else {
            break;
        }
    }
    let lit_count = pieces
        .iter()
        .filter(|x| matches!(x, RunPiece::Lit { .. }))
        .count();
    if lit_count < 2 {
        return None;
    }
    let text = pieces
        .iter()
        .map(|x| match x {
            RunPiece::Lit { body, .. } => body.as_str(),
            RunPiece::Expr(e) => e.as_str(),
        })
        .collect::<String>();
    Some(VarRun {
        n: pieces.len(),
        pieces,
        text,
    })
}

pub fn script_sentence(x: &str, src: &str) -> bool {
    static RISKY: OnceLock<Regex> = OnceLock::new();
    static BRACKET_KV: OnceLock<Regex> = OnceLock::new();
    static ASSET_ID: OnceLock<Regex> = OnceLock::new();
    static ASSET_EXT: OnceLock<Regex> = OnceLock::new();
    static NON_LATIN: OnceLock<Regex> = OnceLock::new();
    static WORD: OnceLock<Regex> = OnceLock::new();

    let stripped = replace_esc(x, "");
    let t = stripped.trim();
    if t.is_empty()
        || RISKY
            .get_or_init(|| Regex::new(r"[=$@{}]|[A-Za-z0-9_]_[A-Za-z0-9_]").unwrap())
            .is_match(t)
    {
        return false;
    }
    if BRACKET_KV
        .get_or_init(|| Regex::new(r"^\[[^\]\n]*:[^\]\n]*\]$").unwrap())
        .is_match(t)
    {
        return false;
    }
    if !is_ja(t)
        && (ASSET_ID
            .get_or_init(|| Regex::new(r"^[A-Za-z0-9_\-./\\#:]+$").unwrap())
            .is_match(t)
            || ASSET_EXT
                .get_or_init(|| {
                    Regex::new(r"(?i)\.(?:png|jpg|jpeg|ogg|wav|m4a|mp3|rb|json|txt|ttf|otf)\b").unwrap()
                })
                .is_match(t))
    {
        return false;
    }
    let wc = WORD
        .get_or_init(|| Regex::new(r"[A-Za-z']+").unwrap())
        .find_iter(t)
        .count();
    if src == "all" {
        return is_ja(t)
            || NON_LATIN
                .get_or_init(|| Regex::new(r"[^\x00-\x7f\p{P}\p{S}\p{Z}]").unwrap())
                .is_match(t)
            || (t.chars().any(char::is_whitespace) && wc >= 2);
    }
    (is_ja(t) || wc >= 3) && detect_lang(t) != Some("id")
}

pub fn is_cmd(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|o| o.get("code").is_some_and(Value::is_number) && o.get("parameters").is_some_and(Value::is_array))
}

pub fn is_cmd_map(j: &Value) -> bool {
    let Some(o) = j.as_object() else {
        return false;
    };
    !o.is_empty()
        && o.values()
            .all(|v| v.as_array().is_some_and(|a| a.iter().all(is_cmd)))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedEntry {
    pub file: String,
    pub path: String,
    pub kind: String,
    pub category: String,
    pub original: String,
    pub translation: String,
    pub status: String,
    pub order: usize,
    pub line_count: usize,
    pub meta: Value,
    pub source: String,
    pub error: String,
}

#[derive(Debug, Clone, Default)]
pub struct ExtractOptions {
    pub src: String,
    pub allow: Option<PluginAllow>,
    pub strict: bool,
    pub skip_keys: bool,
}

pub fn extract_file(path: &str, json: &Value, opts: &ExtractOptions) -> Vec<ExtractedEntry> {
    extract_file_with_stats(path, json, opts, None, None)
}

pub fn extract_file_with_stats(
    path: &str,
    json_val: &Value,
    opts: &ExtractOptions,
    mut stats: Option<&mut LangSkipStats>,
    mut skipped: Option<&mut u32>,
) -> Vec<ExtractedEntry> {
    struct Extractor<'a> {
        path: &'a str,
        src: &'a str,
        opts: &'a ExtractOptions,
        a_mz: HashSet<String>,
        a_mv: HashSet<String>,
        a_param: HashSet<String>,
        a_auto: bool,
        a_skip: HashSet<String>,
        stats: Option<&'a mut LangSkipStats>,
        skipped: Option<&'a mut u32>,
        out: Vec<ExtractedEntry>,
    }

    impl<'a> Extractor<'a> {
        fn add(&mut self, p: Vec<Value>, kind: &str, category: &str, original: &str, meta: Value, line_count: usize) {
            if self.opts.skip_keys && key_only(original) {
                if let Some(sk) = self.skipped.as_deref_mut() {
                    *sk += 1;
                }
                return;
            }
            if !is_translatable(original, self.src) {
                return;
            }
            if self.opts.strict && !lang_allowed(original, self.src, self.stats.as_deref_mut()) {
                return;
            }
            let stripped = replace_esc(original, "");
            let source = match self.src {
                "auto" => detect_lang(stripped.trim()).unwrap_or("").to_string(),
                "all" => {
                    if is_ja(original) {
                        "ja".to_string()
                    } else {
                        detect_lang(stripped.trim()).unwrap_or("all").to_string()
                    }
                }
                other => other.to_string(),
            };
            let order = self.out.len();
            self.out.push(ExtractedEntry {
                file: self.path.to_string(),
                path: serde_json::to_string(&p).unwrap(),
                kind: kind.to_string(),
                category: category.to_string(),
                original: original.to_string(),
                translation: String::new(),
                status: "pending".to_string(),
                order,
                line_count,
                meta,
                source,
                error: String::new(),
            });
        }

        fn script_lits(&mut self, s: &str, p: &[Value]) {
            for (n, cap) in rb_lit_regex().captures_iter(s).enumerate() {
                let raw = cap.get(1).or_else(|| cap.get(2)).unwrap().as_str();
                if script_sentence(raw, self.src) {
                    let trimmed = raw.trim();
                    let lead_len = raw.len() - raw.trim_start().len();
                    let trail_len = raw.trim_end().len();
                    let mut lp = p.to_vec();
                    lp.push(json!("#s"));
                    lp.push(json!(n));
                    self.add(
                        lp,
                        "field",
                        "script-teks",
                        trimmed,
                        json!({ "lead": &raw[..lead_len], "trail": &raw[trail_len..] }),
                        1,
                    );
                }
            }
        }

        fn scan_list(&mut self, list_val: Option<&Value>, p: &[Value]) {
            let Some(list) = list_val.and_then(Value::as_array) else {
                return;
            };
            let mut i = 0;
            while i < list.len() {
                let c = &list[i];
                let code = c.get("code").and_then(Value::as_i64).unwrap_or(-1);
                let params = c.get("parameters").and_then(Value::as_array);
                let get_p = |idx: usize| params.and_then(|arr| arr.get(idx));

                if code == 101 || code == 105 {
                    let body = if code == 101 { 401 } else { 405 };
                    if code == 101 {
                        if let Some(sp) = get_p(4).and_then(Value::as_str) {
                            let mut lp = p.to_vec();
                            lp.push(json!(i));
                            lp.push(json!("parameters"));
                            lp.push(json!(4));
                            self.add(lp, "speaker", "speaker", sp, json!({}), 1);
                        }
                    }
                    let mut lines = Vec::new();
                    let mut j = i + 1;
                    while j < list.len() && list[j].get("code").and_then(Value::as_i64) == Some(body) {
                        if let Some(line) = list[j]
                            .get("parameters")
                            .and_then(|x| x.get(0))
                            .and_then(Value::as_str)
                        {
                            lines.push(line);
                        }
                        j += 1;
                    }
                    if !lines.is_empty() {
                        let speaker = get_p(4).and_then(Value::as_str).unwrap_or("");
                        let face = get_p(0).and_then(Value::as_str).is_some_and(|s| !s.is_empty());
                        let mut lp = p.to_vec();
                        lp.push(json!(i));
                        self.add(
                            lp,
                            "block",
                            if body == 401 { "dialog" } else { "scroll" },
                            &lines.join("\n"),
                            json!({ "speaker": speaker, "face": face }),
                            lines.len(),
                        );
                    }
                    i = j;
                    continue;
                } else if code == 102 {
                    if let Some(choices) = get_p(0).and_then(Value::as_array) {
                        for (k, t) in choices.iter().enumerate() {
                            if let Some(ts) = t.as_str() {
                                let mut lp = p.to_vec();
                                lp.push(json!(i));
                                lp.push(json!("parameters"));
                                lp.push(json!(0));
                                lp.push(json!(k));
                                self.add(lp, "choice", "choice", ts, json!({}), 1);
                            }
                        }
                    }
                } else if code == 108 || code == 408 {
                    if let Some(s) = get_p(0).and_then(Value::as_str) {
                        if let Some(cat) = is_comment_text(s, self.src) {
                            let mut lp = p.to_vec();
                            lp.push(json!(i));
                            lp.push(json!("parameters"));
                            lp.push(json!(0));
                            self.add(lp, "field", cat, s, json!({}), 1);
                        }
                    }
                } else if matches!(code, 320 | 324 | 325) {
                    if let Some(s) = get_p(1).and_then(Value::as_str) {
                        let mut lp = p.to_vec();
                        lp.push(json!(i));
                        lp.push(json!("parameters"));
                        lp.push(json!(1));
                        self.add(lp, "field", "actorname", s, json!({}), 1);
                    }
                } else if code == 357 && !self.a_mz.is_empty() {
                    if let (Some(plug), Some(cmd), Some(args)) = (
                        get_p(0).and_then(Value::as_str),
                        get_p(1).and_then(Value::as_str),
                        get_p(3).and_then(Value::as_object),
                    ) {
                        for (k, v) in args {
                            if let Some(vs) = v.as_str() {
                                if !looks_struct(vs) && self.a_mz.contains(&format!("{plug}.{cmd}.{k}")) {
                                    let mut lp = p.to_vec();
                                    lp.push(json!(i));
                                    lp.push(json!("parameters"));
                                    lp.push(json!(3));
                                    lp.push(json!(k));
                                    self.add(lp, "field", "plugin", vs, json!({}), 1);
                                }
                            }
                        }
                    }
                } else if code == 356 && !self.a_mv.is_empty() {
                    if let Some(s) = get_p(0).and_then(Value::as_str) {
                        static MV_CMD: OnceLock<Regex> = OnceLock::new();
                        static MV_TAIL_NUM: OnceLock<Regex> = OnceLock::new();
                        if let Some(cap) = MV_CMD
                            .get_or_init(|| Regex::new(r"(?s)^(\S+)\s+(\S[\s\S]*)$").unwrap())
                            .captures(s)
                        {
                            let cmd = &cap[1];
                            let rest = &cap[2];
                            if self.a_mv.contains(cmd) {
                                let body = MV_TAIL_NUM
                                    .get_or_init(|| Regex::new(r"(?s)^([\s\S]*?\S)((?:\s+[-+]?\d+(?:\.\d+)?)+)\s*$").unwrap())
                                    .captures(rest)
                                    .map(|tc| tc[1].to_string())
                                    .unwrap_or_else(|| rest.to_string());
                                let prefix = &s[..s.len() - rest.len()];
                                let suffix = &rest[body.len()..];
                                let mut lp = p.to_vec();
                                lp.push(json!(i));
                                lp.push(json!("parameters"));
                                lp.push(json!(0));
                                self.add(
                                    lp,
                                    "field",
                                    "plugin",
                                    &body,
                                    json!({ "prefix": prefix, "suffix": suffix }),
                                    1,
                                );
                            }
                        }
                    }
                } else if code == 355 || code == 655 {
                    if let Some(s) = get_p(0).and_then(Value::as_str) {
                        let mut lp = p.to_vec();
                        lp.push(json!(i));
                        lp.push(json!("parameters"));
                        lp.push(json!(0));
                        self.script_lits(s, &lp);
                        if let Some(ml) = read_multi(list, i) {
                            let joined = ml.segs.join("\n");
                            let trimmed = joined.trim();
                            if !trimmed.is_empty() && script_sentence(trimmed, self.src) {
                                let lead_len = joined.len() - joined.trim_start().len();
                                let trail_len = joined.trim_end().len();
                                let mut mp = p.to_vec();
                                mp.push(json!(i));
                                mp.push(json!("#ml"));
                                mp.push(json!(ml.n));
                                self.add(
                                    mp,
                                    "field",
                                    "script-multi",
                                    trimmed,
                                    json!({ "lead": &joined[..lead_len], "trail": &joined[trail_len..] }),
                                    1,
                                );
                                i += ml.n;
                                continue;
                            }
                        }
                    }
                } else if code == 122 && get_p(3).and_then(Value::as_i64) == Some(4) {
                    if let Some(s) = get_p(4).and_then(Value::as_str) {
                        if let Some(rn) = read_run(list, i) {
                            let trimmed = rn.text.trim();
                            if !trimmed.is_empty() && script_sentence(trimmed, self.src) {
                                let lead_len = rn.text.len() - rn.text.trim_start().len();
                                let trail_len = rn.text.trim_end().len();
                                let mut rp = p.to_vec();
                                rp.push(json!(i));
                                rp.push(json!("#run"));
                                rp.push(json!(rn.n));
                                self.add(
                                    rp,
                                    "field",
                                    "script-multi",
                                    trimmed,
                                    json!({ "lead": &rn.text[..lead_len], "trail": &rn.text[trail_len..] }),
                                    1,
                                );
                                i += rn.n;
                                continue;
                            }
                        }
                        let mut lp = p.to_vec();
                        lp.push(json!(i));
                        lp.push(json!("parameters"));
                        lp.push(json!(4));
                        self.script_lits(s, &lp);
                    }
                }

                i += 1;
            }
        }

        fn walk_sys(&mut self, v: &Value, p: Vec<Value>) {
            match v {
                Value::String(s) => self.add(p, "field", "system", s, json!({}), 1),
                Value::Array(arr) => {
                    for (i, x) in arr.iter().enumerate() {
                        let mut np = p.clone();
                        np.push(json!(i));
                        self.walk_sys(x, np);
                    }
                }
                Value::Object(map) => {
                    for (k, x) in map {
                        if !k.starts_with("__") {
                            let mut np = p.clone();
                            np.push(json!(k));
                            self.walk_sys(x, np);
                        }
                    }
                }
                _ => {}
            }
        }

        fn scan_pages(&mut self, pg: Option<&Value>, p: &[Value]) {
            let Some(arr) = pg.and_then(Value::as_array) else {
                return;
            };
            for (pi, pa) in arr.iter().enumerate() {
                let mut lp = p.to_vec();
                lp.push(json!("pages"));
                lp.push(json!(pi));
                lp.push(json!("list"));
                self.scan_list(pa.get("list"), &lp);
            }
        }
    }

    let src = if opts.src.is_empty() { "ja" } else { opts.src.as_str() };
    let (a_mz, a_mv, a_param, a_auto, a_skip) = allow_sets(opts.allow.as_ref());
    let file_name = path.rsplit('/').next().unwrap_or(path);
    let base = file_name
        .strip_suffix(".json")
        .or_else(|| file_name.strip_suffix(".JSON"))
        .or_else(|| file_name.strip_suffix(".rvdata2"))
        .or_else(|| file_name.strip_suffix(".RVDATA2"))
        .unwrap_or(file_name);
    let ace = file_name.to_lowercase().ends_with(".rvdata2");

    let mut ex = Extractor {
        path,
        src,
        opts,
        a_mz,
        a_mv,
        a_param,
        a_auto,
        a_skip,
        stats: stats.take(),
        skipped: skipped.take(),
        out: Vec::new(),
    };

    static MAP_RE: OnceLock<Regex> = OnceLock::new();
    if is_lang_path(path) {
        fn walk_lang(ex: &mut Extractor<'_>, v: &Value, p: Vec<Value>, cat: &str) {
            match v {
                Value::String(s) => ex.add(p, "field", cat, s, json!({}), 1),
                Value::Array(arr) => {
                    for (i, x) in arr.iter().enumerate() {
                        let mut np = p.clone();
                        np.push(json!(i));
                        walk_lang(ex, x, np, cat);
                    }
                }
                Value::Object(map) => {
                    for (k, x) in map {
                        let mut np = p.clone();
                        np.push(json!(k));
                        walk_lang(ex, x, np, cat);
                    }
                }
                _ => {}
            }
        }
        match json_val {
            Value::Array(_) => walk_lang(&mut ex, json_val, Vec::new(), "lang:umum"),
            Value::Object(map) => {
                for (k, v) in map {
                    let cat = if v.is_string() {
                        "lang:umum".to_string()
                    } else {
                        format!("lang:{k}")
                    };
                    walk_lang(&mut ex, v, vec![json!(k)], &cat);
                }
            }
            _ => {}
        }
    } else if base == "System" {
        for k in ["gameTitle", "currencyUnit", "game_title", "currency_unit"] {
            if let Some(s) = json_val.get(k).and_then(Value::as_str) {
                ex.add(vec![json!(k)], "field", "system", s, json!({}), 1);
            }
        }
        if let Some(terms) = json_val.get("terms") {
            ex.walk_sys(terms, vec![json!("terms")]);
        }
        for k in if ace { SYS_LISTS_ACE } else { SYS_LISTS } {
            if let Some(arr) = json_val.get(*k) {
                if arr.is_array() {
                    ex.walk_sys(arr, vec![json!(*k)]);
                }
            }
        }
    } else if MAP_RE.get_or_init(|| Regex::new(r"^Map\d+$").unwrap()).is_match(base) {
        let dk = if ace { "display_name" } else { "displayName" };
        if let Some(s) = json_val.get(dk).and_then(Value::as_str) {
            ex.add(vec![json!(dk)], "field", "map", s, json!({}), 1);
        }
        if ace {
            if let Some(ev_map) = json_val.get("events").and_then(Value::as_object) {
                for (k, ev) in ev_map {
                    if !k.starts_with("__") {
                        ex.scan_pages(ev.get("pages"), &[json!("events"), json!(k)]);
                    }
                }
            }
        } else if let Some(evs) = json_val.get("events").and_then(Value::as_array) {
            for (ei, ev) in evs.iter().enumerate() {
                if !ev.is_null() {
                    ex.scan_pages(ev.get("pages"), &[json!("events"), json!(ei)]);
                }
            }
        }
    } else if base == "CommonEvents" {
        if let Some(arr) = json_val.as_array() {
            for (i, ev) in arr.iter().enumerate() {
                if !ev.is_null() {
                    ex.scan_list(ev.get("list"), &[json!(i), json!("list")]);
                }
            }
        }
    } else if base == "Troops" {
        if let Some(arr) = json_val.as_array() {
            for (i, t) in arr.iter().enumerate() {
                if !t.is_null() {
                    ex.scan_pages(t.get("pages"), &[json!(i)]);
                }
            }
        }
    } else if is_cmd_map(json_val) {
        if let Some(map) = json_val.as_object() {
            for (k, v) in map {
                let kp = if k.chars().all(|c| c.is_ascii_digit()) && !k.is_empty() {
                    json!(k.parse::<u64>().unwrap_or(0))
                } else {
                    json!(k)
                };
                ex.scan_list(Some(v), &[kp]);
            }
        }
    } else if base == "plugins" || file_name.eq_ignore_ascii_case("plugins.js") {
        if let Some(arr) = json_val.as_array() {
            for (i, pl) in arr.iter().enumerate() {
                if pl.get("status").and_then(Value::as_bool) == Some(false) {
                    continue;
                }
                let Some(pname) = pl.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let Some(params) = pl.get("parameters").and_then(Value::as_object) else {
                    continue;
                };
                for (k, v) in params {
                    let Some(vs) = v.as_str() else {
                        continue;
                    };
                    let fq = format!("{pname}.{k}");
                    if !looks_struct(vs)
                        && (ex.a_param.contains(&fq)
                            || (ex.a_auto && !ex.a_skip.contains(&fq) && auto_param(k, vs, ex.src)))
                    {
                        ex.add(
                            vec![json!(i), json!("parameters"), json!(k)],
                            "field",
                            "plugin",
                            vs,
                            json!({}),
                            1,
                        );
                    } else if ex.a_auto && looks_struct(vs) && !ex.a_skip.contains(&fq) && !is_param_risky_wrap(k) {
                        for lf in nested_leaves(vs, &[json!(i), json!("parameters"), json!(k)], ex.src, 0, Some(k)) {
                            let meta = if lf.quoted {
                                json!({ "quoted": true })
                            } else {
                                json!({})
                            };
                            ex.add(lf.path, "field", "plugin", &lf.text, meta, 1);
                        }
                    }
                }
            }
        }
    } else if let Some(fields) = db_fields(base) {
        if let Some(arr) = json_val.as_array() {
            for (i, it) in arr.iter().enumerate() {
                if it.is_null() {
                    continue;
                }
                for f in fields {
                    if let Some(s) = it.get(*f).and_then(Value::as_str) {
                        ex.add(vec![json!(i), json!(*f)], "field", &db_cat(base, f), s, json!({}), 1);
                    }
                }
                if let Some(note) = it.get("note").and_then(Value::as_str) {
                    if note.contains('<') {
                        for tag in NOTE_TAGS {
                            let re = note_tag_regex(tag);
                            for (n, cap) in re.captures_iter(note).enumerate() {
                                let raw = &cap[1];
                                let lead_len = raw.len() - raw.trim_start().len();
                                let trail_len = raw.trim_end().len();
                                let trimmed = raw.trim().replace("\r\n", "\n");
                                let crlf = raw.contains("\r\n");
                                ex.add(
                                    vec![json!(i), json!("note"), json!(*tag), json!(n)],
                                    "field",
                                    "note-tag",
                                    &trimmed,
                                    json!({
                                        "lead": &raw[..lead_len],
                                        "trail": &raw[trail_len..],
                                        "crlf": crlf
                                    }),
                                    1,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    ex.out
}

fn is_param_risky_wrap(k: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)file|folder|path|image|picture|pict\b|movie|video|sound|bgm|bgs|script|formula|condition|eval|regex|symbol|\btag\b|notetag|meta|\burl\b|font|event\s*name|eventname|plugin\s*command").unwrap()
    })
    .is_match(k)
        && !k.to_lowercase().contains("description")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GapGroup {
    pub n: u32,
    pub samples: Vec<String>,
}

fn code_name(code: i64) -> &'static str {
    match code {
        101 => "Show Text",
        401 => "baris Show Text",
        102 => "Show Choices",
        402 => "cabang pilihan",
        105 => "Scroll Text",
        405 => "baris Scroll Text",
        108 => "Comment",
        408 => "lanjutan Comment",
        355 => "Script",
        655 => "lanjutan Script",
        356 => "Plugin Command",
        357 => "Plugin Command MZ",
        _ => "lainnya",
    }
}

pub fn scan_gaps(path: &str, json_val: &Value, covered: &HashSet<String>) -> Vec<(String, GapGroup)> {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    let base = file_name
        .strip_suffix(".json")
        .or_else(|| file_name.strip_suffix(".rvdata2"))
        .unwrap_or(file_name);
    if base.eq_ignore_ascii_case("TrpParticles") {
        return Vec::new();
    }
    let mut groups: HashMap<String, GapGroup> = HashMap::new();

    fn sentence(x: &str) -> bool {
        static RISKY: OnceLock<Regex> = OnceLock::new();
        static WORD: OnceLock<Regex> = OnceLock::new();
        if x.trim().is_empty() {
            return false;
        }
        let stripped = replace_esc(x, "");
        let t = stripped.trim();
        !t.is_empty()
            && !RISKY.get_or_init(|| Regex::new(r"[=$@{}]|[A-Za-z0-9_]_[A-Za-z0-9_]").unwrap()).is_match(t)
            && (is_ja(t) || WORD.get_or_init(|| Regex::new(r"[A-Za-z']+").unwrap()).find_iter(t).count() >= 3)
            && detect_lang(t) != Some("id")
    }

    fn note(groups: &mut HashMap<String, GapGroup>, label: String, t: &str) {
        let g = groups.entry(label).or_default();
        g.n += 1;
        if g.samples.len() < 2 {
            let norm = t.split_whitespace().collect::<Vec<_>>().join(" ");
            g.samples.push(norm.chars().take(50).collect());
        }
    }

    fn is_non_text_gap_code(code: i64) -> bool {
        matches!(
            code,
            111..=113
                | 115
                | 117..=119
                | 45
                | 121..=129
                | 132..=140
                | 201..=205
                | 211..=214
                | 216..=217
                | 221..=225
                | 230..=235
                | 241..=246
                | 249..=251
                | 261
                | 281..=285
                | 301..=303
                | 311..=319
                | 321..=323
                | 326
                | 331..=340
                | 351..=354
                | 505
        )
    }

    fn is_asset_path_lit(s: &str) -> bool {
        let low = s.to_lowercase();
        low.starts_with("audio/")
            || low.starts_with("graphics/")
            || low.starts_with("img/")
            || low.starts_with("movies/")
            || low.starts_with("fonts/")
    }

    fn walk(v: &Value, key: &str, cmd_code: Option<i64>, base: &str, covered: &HashSet<String>, groups: &mut HashMap<String, GapGroup>) {
        match v {
            Value::String(s) => {
                if covered.contains(s.trim()) {
                    return;
                }
                if let Some(code) = cmd_code {
                    if code == 355 || code == 655 {
                        for cap in rb_lit_regex().captures_iter(s) {
                            let t = cap.get(1).or_else(|| cap.get(2)).unwrap().as_str().trim();
                            if !t.is_empty() && !is_asset_path_lit(t) && sentence(t) && !covered.contains(t) {
                                note(groups, format!("kode {code} ({})", code_name(code)), t);
                            }
                        }
                        return;
                    }
                } else if matches!(
                    key,
                    "variables"
                        | "switches"
                        | "name"
                        | "formula"
                        | "b64"
                        | "note"
                        | "characterName"
                        | "character_name"
                        | "battlerName"
                        | "battler_name"
                        | "faceName"
                        | "face_name"
                        | "tilesetNames"
                        | "tileset_names"
                        | "parallaxName"
                        | "parallax_name"
                        | "battleback1Name"
                        | "battleback2Name"
                        | "battleback1_name"
                        | "battleback2_name"
                        | "encryptionKey"
                        | "title1Name"
                        | "title2Name"
                        | "mainFontFilename"
                        | "numberFontFilename"
                        | "fontFilename"
                        | "fallbackFonts"
                ) {
                    return;
                }
                if sentence(s) {
                    let lbl = match cmd_code {
                        Some(code) => format!("kode {code} ({})", code_name(code)),
                        None => format!("{base}.{key}"),
                    };
                    note(groups, lbl, s);
                }
            }
            Value::Array(arr) => {
                for x in arr {
                    walk(x, key, cmd_code, base, covered, groups);
                }
            }
            Value::Object(map) => {
                let next_cmd = if is_cmd(v) {
                    let c = map.get("code").and_then(Value::as_i64);
                    if let Some(code) = c {
                        if is_non_text_gap_code(code) {
                            return;
                        }
                    }
                    c
                } else {
                    cmd_code
                };
                for (k, x) in map {
                    if k.starts_with("__") || matches!(k.as_str(), "_original" | "_orig" | "_translation") {
                        continue;
                    }
                    if next_cmd == Some(101) && k == "parameters" {
                        if let Some(arr) = x.as_array() {
                            for p_item in arr.iter().skip(1) {
                                walk(p_item, k.as_str(), next_cmd, base, covered, groups);
                            }
                            continue;
                        }
                    }
                    let nk = if !k.is_empty() && k.chars().all(|c| c.is_ascii_digit()) {
                        key
                    } else {
                        k.as_str()
                    };
                    walk(x, nk, next_cmd, base, covered, groups);
                }
            }
            _ => {}
        }
    }

    walk(json_val, "", None, base, covered, &mut groups);
    let mut out: Vec<(String, GapGroup)> = groups.into_iter().collect();
    out.sort_by(|a, b| b.1.n.cmp(&a.1.n));
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptHit {
    pub name: String,
    pub count: u32,
    pub samples: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptsDiag {
    pub total: usize,
    pub found: Vec<ScriptHit>,
    pub hits: u32,
}

pub fn scan_scripts(bytes: &[u8]) -> Result<ScriptsDiag, RpgtlError> {
    let root = marshal_to_view(bytes)?;
    let arr = root
        .as_array()
        .ok_or_else(|| RpgtlError::Marshal("format Scripts.rvdata2 tidak dikenal".to_string()))?;
    let str_of = |v: &Value| -> String {
        if let Some(s) = v.as_str() {
            s.to_string()
        } else if let Some(a) = v.get("__a").and_then(Value::as_str) {
            a.to_string()
        } else if let Some(sb) = v.get("__s").and_then(Value::as_str) {
            B64.decode(sb)
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default()
        } else {
            String::new()
        }
    };
    let sentence = |x: &str| {
        static RISKY: OnceLock<Regex> = OnceLock::new();
        static WORD: OnceLock<Regex> = OnceLock::new();
        let stripped = replace_esc(x, "");
        let t = stripped.trim();
        !t.is_empty()
            && !RISKY.get_or_init(|| Regex::new(r"[=$@{}]|[A-Za-z0-9_]_[A-Za-z0-9_]").unwrap()).is_match(t)
            && (is_ja(t) || WORD.get_or_init(|| Regex::new(r"[A-Za-z']+").unwrap()).find_iter(t).count() >= 3)
            && detect_lang(t) != Some("id")
    };

    let mut found = Vec::new();
    for e in arr {
        let Some(parts) = e.as_array() else {
            continue;
        };
        let Some(b64_code) = parts.get(2).and_then(|v| v.get("__s")).and_then(Value::as_str) else {
            continue;
        };
        let Ok(compressed) = B64.decode(b64_code) else {
            continue;
        };
        let mut decoder = ZlibDecoder::new(compressed.as_slice());
        let mut code = String::new();
        if decoder.read_to_string(&mut code).is_err() {
            let mut raw = Vec::new();
            let mut dec2 = ZlibDecoder::new(compressed.as_slice());
            if dec2.read_to_end(&mut raw).is_err() {
                continue;
            }
            code = String::from_utf8_lossy(&raw).into_owned();
        }
        let mut n = 0u32;
        let mut in_block = false;
        let mut samples = Vec::new();
        for line in code.split('\n') {
            let line = line.trim_end_matches('\r');
            if line.starts_with("=begin") {
                in_block = true;
                continue;
            }
            if line.starts_with("=end") {
                in_block = false;
                continue;
            }
            if in_block || line.trim_start().starts_with('#') {
                continue;
            }
            for cap in rb_lit_regex().captures_iter(line) {
                let t = cap.get(1).or_else(|| cap.get(2)).unwrap().as_str().trim();
                if !t.is_empty() && sentence(t) {
                    n += 1;
                    if samples.len() < 2 {
                        samples.push(t.chars().take(50).collect());
                    }
                }
            }
        }
        if n > 0 {
            let fallback = format!("#{}", parts.first().unwrap_or(&json!(0)));
            let name = parts
                .get(1)
                .map(str_of)
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback);
            found.push(ScriptHit {
                name,
                count: n,
                samples,
            });
        }
    }
    found.sort_by(|a, b| b.count.cmp(&a.count));
    let hits = found.iter().map(|h| h.count).sum();
    Ok(ScriptsDiag {
        total: arr.len(),
        found,
        hits,
    })
}

#[allow(dead_code)]
fn _unused_map_guard(_m: Map<String, Value>) {}
