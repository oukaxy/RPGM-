use std::collections::HashSet;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::RpgtlError;
use crate::text::is_translatable;
use crate::vocab::{may_have_esc, replace_esc};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginAllow {
    #[serde(default)]
    pub mz: Vec<String>,
    #[serde(default)]
    pub mv: Vec<String>,
    #[serde(default)]
    pub param: Vec<String>,
    #[serde(default)]
    pub auto: bool,
    #[serde(default)]
    pub skip: Vec<String>,
}

pub fn parse_allow(text: &str) -> PluginAllow {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)^(mz|mv|param)\s+(\S.*)$").unwrap());
    let mut o = PluginAllow::default();
    for line in text.split('\n') {
        if let Some(cap) = re.captures(line.trim()) {
            let k = &cap[1];
            let v = cap[2].trim();
            if k.eq_ignore_ascii_case("param") {
                if v.eq_ignore_ascii_case("auto") {
                    o.auto = true;
                } else if let Some(rest) = v.strip_prefix('!') {
                    o.skip.push(rest.trim().to_string());
                } else {
                    o.param.push(v.to_string());
                }
            } else if k.eq_ignore_ascii_case("mz") {
                o.mz.push(v.to_string());
            } else if k.eq_ignore_ascii_case("mv") {
                o.mv.push(v.to_string());
            }
        }
    }
    o
}

pub fn is_ww_plugin(name: &str) -> bool {
    matches!(name, "YEP_MessageCore" | "VisuMZ_1_MessageCore")
}

pub fn detect_message_plugins(text: &str) -> Vec<String> {
    static ENTRY_RE: OnceLock<Regex> = OnceLock::new();
    static MSG_PLUGIN: OnceLock<Regex> = OnceLock::new();
    let entry_re = ENTRY_RE.get_or_init(|| {
        Regex::new(r#""name"\s*:\s*"([^"]*)"\s*,\s*"status"\s*:\s*(true|false)"#).unwrap()
    });
    let msg_re = MSG_PLUGIN.get_or_init(|| {
        Regex::new(r"(?i)^(?:YEP_MessageCore|VisuMZ_1_MessageCore)$|word.?wrap|line.?wrap|auto.?wrap|text.?wrap|message.?wrap").unwrap()
    });
    let mut out = Vec::new();
    for cap in entry_re.captures_iter(text) {
        if &cap[2] == "true" && msg_re.is_match(&cap[1]) {
            out.push(cap[1].to_string());
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct PluginsJs {
    pub pre: String,
    pub post: String,
    pub arr: Value,
}

pub fn parse_plugins_js(text: &str) -> Option<PluginsJs> {
    let a = text.find('[')?;
    let b = text.rfind(']')?;
    if b < a {
        return None;
    }
    let arr: Value = serde_json::from_str(&text[a..=b]).ok()?;
    if !arr.is_array() {
        return None;
    }
    Some(PluginsJs {
        pre: text[..a].to_string(),
        post: text[b + 1..].to_string(),
        arr,
    })
}

pub fn build_plugins_js(pj: &PluginsJs, arr: &Value) -> String {
    let mut out = String::with_capacity(pj.pre.len() + pj.post.len() + 64);
    out.push_str(&pj.pre);
    out.push_str("[\n");
    if let Some(a) = arr.as_array() {
        for (i, x) in a.iter().enumerate() {
            if i > 0 {
                out.push_str(",\n");
            }
            if let Ok(s) = serde_json::to_string(x) {
                out.push_str(&s);
            }
        }
    }
    out.push_str("\n]");
    out.push_str(&pj.post);
    out
}

pub fn norm_plugins_path(p: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let fixed = if p.contains('\\') {
        std::borrow::Cow::Owned(p.replace('\\', "/"))
    } else {
        std::borrow::Cow::Borrowed(p)
    };
    let re = RE.get_or_init(|| Regex::new(r"(?:^|/)(www/)?js/plugins\.js$").unwrap());
    let prefix = re
        .captures(&fixed)
        .and_then(|c| c.get(1).map(|m| m.as_str()))
        .unwrap_or("");
    let mut out = String::with_capacity(prefix.len() + 13);
    out.push_str(prefix);
    out.push_str("js/plugins.js");
    out
}

#[inline]
pub fn looks_struct(v: &str) -> bool {
    v.trim_start().starts_with(['[', '{'])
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

pub fn param_risky_key(k: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)file|folder|path|image|picture|pict\b|movie|video|sound|bgm|bgs|script|formula|condition|eval|regex|symbol|\btag\b|notetag|meta|\burl\b|font|event\s*name|eventname|plugin\s*command").unwrap()
    })
    .is_match(k)
        && !contains_ascii_ci(k, "description")
}

fn param_soft_key(k: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)switch|variable").unwrap())
        .is_match(k)
}

fn param_label_end(k: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:name|text|label|title|message|msg|word|term|caption|help)s?$").unwrap()
    })
    .is_match(k)
}

fn leaf_key(k: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:name|text|label|title|message|msg|word|term|caption|help|hint|desc|description|comment|info|format|display|string)s?$").unwrap()
    })
    .is_match(k)
}

fn label_ctx(k: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:name|text|label|title|message|msg|word|term|caption|help|hint|desc|description|info|format|display|string)s?$").unwrap()
    })
    .is_match(k)
}

fn id_key(k: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(?:id|key|code|type|class|ext|switch|variable)s?$").unwrap())
        .is_match(k)
}

#[inline]
fn is_quoted_json_str(x: &str) -> bool {
    let t = x.trim();
    t.len() >= 2 && t.starts_with('"') && t.ends_with('"')
}

#[inline]
fn has_backslash_word(v: &str) -> bool {
    if !v.contains('\\') {
        return false;
    }
    let b = v.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'\\' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_alphabetic() {
                j += 1;
            }
            if j - (i + 1) >= 2 && (j == b.len() || b[j] != b'[') {
                return true;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    false
}

fn auto_val(v: &str, src: &str) -> bool {
    static PLUGIN_PH: OnceLock<Regex> = OnceLock::new();
    static RISKY_BODY: OnceLock<Regex> = OnceLock::new();
    static ASSET_EXT: OnceLock<Regex> = OnceLock::new();
    static PATH_ONLY: OnceLock<Regex> = OnceLock::new();

    if is_quoted_json_str(v) || has_backslash_word(v) {
        return false;
    }
    let no_ph = if v.contains('{') {
        PLUGIN_PH
            .get_or_init(|| Regex::new(r"\{[A-Za-z_][A-Za-z0-9_]{0,24}\}").unwrap())
            .replace_all(v, "")
    } else {
        std::borrow::Cow::Borrowed(v)
    };
    if RISKY_BODY
        .get_or_init(|| Regex::new(r"[=$@{}]|[A-Za-z0-9_]_[A-Za-z0-9_]|//|/\*").unwrap())
        .is_match(&no_ph)
    {
        return false;
    }
    let stripped = if may_have_esc(v) {
        std::borrow::Cow::Owned(replace_esc(v, ""))
    } else {
        std::borrow::Cow::Borrowed(v)
    };
    let t = stripped.trim();
    if t.is_empty() {
        return false;
    }
    if !is_translatable(t, src) {
        return false;
    }
    !(ASSET_EXT
        .get_or_init(|| {
            Regex::new(
                r"(?i)\.(?:png|jpe?g|gif|webp|ogg|m4a|wav|mp3|webm|mp4|js|json|css|html?)\s*$",
            )
            .unwrap()
        })
        .is_match(t)
        || PATH_ONLY
            .get_or_init(|| Regex::new(r"^[A-Za-z0-9_\-./]+$").unwrap())
            .is_match(t))
}

pub fn auto_param(k: &str, v: &str, src: &str) -> bool {
    if looks_struct(v) || param_risky_key(k) || (param_soft_key(k) && !param_label_end(k)) {
        return false;
    }
    auto_val(v, src)
}

#[derive(Debug, Clone)]
pub struct DrawLit {
    pub q: char,
    pub raw: String,
    pub at: usize,
}

/// Linear scanner replacing the backreference FancyRegex for `drawText` / `drawTextEx`.
pub fn draw_lits(s: &str) -> Vec<DrawLit> {
    if !s.contains("drawText") {
        return Vec::new();
    }
    static CALL_RE: OnceLock<Regex> = OnceLock::new();
    let call_re = CALL_RE.get_or_init(|| Regex::new(r"\bdraw(?:TextEx|Text)\(\s*").unwrap());
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut min_pos = 0usize;
    for m in call_re.find_iter(s) {
        if m.start() < min_pos {
            continue;
        }
        let start = m.end();
        let Some(&qb) = bytes.get(start) else {
            break;
        };
        if !matches!(qb, b'`' | b'"' | b'\'') {
            continue;
        }
        let mut i = start + 1;
        let mut found_end = None;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'\\' {
                if i + 1 < bytes.len() {
                    let ch_len = s[i + 1..].chars().next().map_or(1, char::len_utf8);
                    i += 1 + ch_len;
                    continue;
                }
                break;
            }
            if b == qb {
                found_end = Some(i);
                break;
            }
            i += 1;
        }
        let Some(end) = found_end else {
            continue;
        };
        let rest = s[end + 1..].trim_start();
        if rest.starts_with(',') || rest.starts_with(')') {
            out.push(DrawLit {
                q: qb as char,
                raw: s[start + 1..end].to_string(),
                at: start + 1,
            });
            min_pos = end + 1;
        }
    }
    out
}

pub fn decode_js_lit(raw: &str) -> Option<String> {
    if raw.contains("${") {
        return None;
    }
    if !raw.contains('\\') {
        return Some(raw.to_string());
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(esc @ ('\\' | '`' | '"' | '\'')) => out.push(esc),
                _ => return None,
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

pub fn encode_js_lit(t: &str, q: char) -> String {
    let mut out = String::with_capacity(t.len() + 4);
    let bytes = t.as_bytes();
    for (idx, ch) in t.char_indices() {
        if ch == '\\' {
            out.push_str("\\\\");
        } else if q == '`' && ch == '`' {
            out.push_str("\\`");
        } else if q == '`' && ch == '$' && bytes.get(idx + 1) == Some(&b'{') {
            out.push_str("\\${");
        } else if ch == q {
            out.push('\\');
            out.push(q);
        } else {
            out.push(ch);
        }
    }
    out
}

fn quoted_inner(x: &str) -> Option<String> {
    if !is_quoted_json_str(x) {
        return None;
    }
    serde_json::from_str::<Value>(x)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
}

#[derive(Debug, Clone)]
pub struct NestedLeaf {
    pub path: Vec<Value>,
    pub text: String,
    pub quoted: bool,
}

pub fn nested_leaves(
    s: &str,
    base_path: &[Value],
    src: &str,
    depth: usize,
    pkey: Option<&str>,
) -> Vec<NestedLeaf> {
    let Ok(node) = serde_json::from_str::<Value>(s) else {
        return Vec::new();
    };
    let mut out = Vec::new();

    struct KeyFlags {
        is_script: bool,
        leaf_ok: bool,
        ctx_ok: bool,
    }

    fn key_flags(key: Option<&str>, ctx: bool) -> KeyFlags {
        static SCRIPT_END: OnceLock<Regex> = OnceLock::new();
        match key {
            Some(k) => {
                let risky = param_risky_key(k);
                KeyFlags {
                    is_script: SCRIPT_END.get_or_init(|| Regex::new(r"(?i)script$").unwrap()).is_match(k),
                    leaf_ok: !risky && leaf_key(k),
                    ctx_ok: ctx && !risky && !id_key(k),
                }
            }
            None => KeyFlags {
                is_script: false,
                leaf_ok: false,
                ctx_ok: ctx,
            },
        }
    }

    fn walk(
        x: &Value,
        path: &mut Vec<Value>,
        key: Option<&str>,
        ctx: bool,
        flags: &KeyFlags,
        src: &str,
        depth: usize,
        out: &mut Vec<NestedLeaf>,
    ) {
        static RISKY: OnceLock<Regex> = OnceLock::new();
        match x {
            Value::String(s) => {
                if looks_struct(s) {
                    if depth < 4 {
                        out.extend(nested_leaves(s, path, src, depth + 1, key));
                    }
                    return;
                }
                if flags.is_script && s.contains("drawText") {
                    for (n, lit) in draw_lits(s).into_iter().enumerate() {
                        if let Some(t) = decode_js_lit(&lit.raw) {
                            let cleaned = if may_have_esc(&t) {
                                std::borrow::Cow::Owned(replace_esc(&t, ""))
                            } else {
                                std::borrow::Cow::Borrowed(t.as_str())
                            };
                            if is_translatable(cleaned.trim(), src)
                                && !RISKY
                                    .get_or_init(|| {
                                        Regex::new(r"[=$@{}]|[A-Za-z0-9_]_[A-Za-z0-9_]|//|/\*")
                                            .unwrap()
                                    })
                                    .is_match(cleaned.as_ref())
                            {
                                let mut p = path.clone();
                                p.push(json!("#d"));
                                p.push(json!(n));
                                out.push(NestedLeaf {
                                    path: p,
                                    text: t,
                                    quoted: false,
                                });
                            }
                        }
                    }
                    return;
                }
                if !(flags.leaf_ok || flags.ctx_ok) {
                    return;
                }
                let q = quoted_inner(s);
                let val = q.as_deref().unwrap_or(s.as_str());
                if auto_val(val, src) {
                    out.push(NestedLeaf {
                        path: path.clone(),
                        text: if q.is_some() {
                            val.to_string()
                        } else {
                            s.clone()
                        },
                        quoted: q.is_some(),
                    });
                }
            }
            Value::Array(arr) => {
                for (i, y) in arr.iter().enumerate() {
                    path.push(json!(i));
                    walk(y, path, key, ctx, flags, src, depth, out);
                    path.pop();
                }
            }
            Value::Object(map) => {
                for (k, y) in map {
                    let next_ctx = ctx || label_ctx(k);
                    let next_flags = key_flags(Some(k.as_str()), next_ctx);
                    path.push(json!(k));
                    walk(y, path, Some(k.as_str()), next_ctx, &next_flags, src, depth, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }

    let mut start_path = base_path.to_vec();
    start_path.push(json!("@json"));
    let init_ctx = pkey.is_some_and(|k| label_ctx(k) && !param_risky_key(k));
    let init_flags = key_flags(pkey, init_ctx);
    walk(&node, &mut start_path, pkey, init_ctx, &init_flags, src, depth, &mut out);
    out
}

#[inline]
fn nz_eq(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

fn get_mut_at<'a>(root: &'a mut Value, path: &[Value]) -> Option<&'a mut Value> {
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

/// Apply one mutation directly inside an already-parsed JSON `Value` (used to batch
/// multiple `@json` leaves under the same outer plugin parameter with a single parse/serialize).
pub fn set_deep_value(
    root: &mut Value,
    path: &[Value],
    text: &str,
    orig: &str,
    quoted: bool,
) -> Result<(), RpgtlError> {
    let dn = if path.len() >= 2 && path[path.len() - 2] == json!("#d") {
        path[path.len() - 1].as_u64().map(|x| x as usize)
    } else {
        None
    };
    let pa = if dn.is_some() {
        &path[..path.len() - 2]
    } else {
        path
    };
    let j = pa.iter().position(|v| v == &json!("@json"));
    let head = match j {
        Some(idx) => &pa[..idx],
        None => pa,
    };
    let slot = if head.is_empty() {
        root
    } else {
        get_mut_at(root, head)
            .ok_or_else(|| RpgtlError::InvalidInput("path tidak cocok dengan file asli".to_string()))?
    };
    let cur_str = slot
        .as_str()
        .ok_or_else(|| RpgtlError::InvalidInput("path tidak cocok dengan file asli".to_string()))?;

    let Some(j_idx) = j else {
        if let Some(nth) = dn {
            let lits = draw_lits(cur_str);
            let lit = lits
                .get(nth)
                .ok_or_else(|| RpgtlError::InvalidInput("literal teks di skrip tidak ditemukan".to_string()))?;
            let cur = decode_js_lit(&lit.raw)
                .ok_or_else(|| RpgtlError::InvalidInput("literal teks di skrip tidak ditemukan".to_string()))?;
            if !nz_eq(&cur, orig) {
                return Err(RpgtlError::InvalidInput(
                    "teks asli di posisi ini berbeda (posisi bergeser)".to_string(),
                ));
            }
            let updated = format!(
                "{}{}{}",
                &cur_str[..lit.at],
                encode_js_lit(text, lit.q),
                &cur_str[lit.at + lit.raw.len()..]
            );
            *slot = Value::String(updated);
            return Ok(());
        }
        let cur = if quoted {
            quoted_inner(cur_str)
                .ok_or_else(|| RpgtlError::InvalidInput("nilai asli bukan literal string JSON".to_string()))?
        } else {
            cur_str.to_string()
        };
        if !nz_eq(&cur, orig) {
            return Err(RpgtlError::InvalidInput(
                "teks asli di posisi ini berbeda (posisi bergeser)".to_string(),
            ));
        }
        *slot = if quoted {
            json!(serde_json::to_string(text)?)
        } else {
            Value::String(text.to_string())
        };
        return Ok(());
    };

    let mut inner: Value = serde_json::from_str(cur_str)
        .map_err(|_| RpgtlError::InvalidInput("JSON bersarang di file asli tidak valid".to_string()))?;
    let mut sub_path = pa[j_idx + 1..].to_vec();
    if let Some(nth) = dn {
        sub_path.push(json!("#d"));
        sub_path.push(json!(nth));
    }
    set_deep_value(&mut inner, &sub_path, text, orig, quoted)?;
    *slot = Value::String(serde_json::to_string(&inner)?);
    Ok(())
}

pub fn set_deep(
    root: &mut Value,
    path: &[Value],
    text: &str,
    orig: &str,
    quoted: bool,
) -> Result<(), RpgtlError> {
    if !path.iter().any(|v| v == &json!("@json")) && path.is_empty() {
        return Err(RpgtlError::InvalidInput("path tidak cocok dengan file asli".to_string()));
    }
    set_deep_value(root, path, text, orig, quoted)
}

pub fn allow_sets(
    a: Option<&PluginAllow>,
) -> (
    HashSet<String>,
    HashSet<String>,
    HashSet<String>,
    bool,
    HashSet<String>,
) {
    match a {
        Some(al) => (
            al.mz.iter().cloned().collect(),
            al.mv.iter().cloned().collect(),
            al.param.iter().cloned().collect(),
            al.auto,
            al.skip.iter().cloned().collect(),
        ),
        None => (
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
            false,
            HashSet::new(),
        ),
    }
}
