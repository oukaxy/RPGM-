use std::collections::HashSet;
use std::sync::OnceLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::RpgtlError;
use crate::text::is_translatable;
use crate::vocab::replace_esc;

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
            let k = cap[1].to_lowercase();
            let v = cap[2].trim();
            match k.as_str() {
                "param" if v.eq_ignore_ascii_case("auto") => o.auto = true,
                "param" if v.starts_with('!') => o.skip.push(v[1..].trim().to_string()),
                "param" => o.param.push(v.to_string()),
                "mz" => o.mz.push(v.to_string()),
                "mv" => o.mv.push(v.to_string()),
                _ => {}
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
    let items: Vec<String> = arr
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| serde_json::to_string(x).unwrap_or_default())
                .collect()
        })
        .unwrap_or_default();
    format!("{}[\n{}\n]{}", pj.pre, items.join(",\n"), pj.post)
}

pub fn norm_plugins_path(p: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let fixed = p.replace('\\', "/");
    let re = RE.get_or_init(|| Regex::new(r"(?:^|/)(www/)?js/plugins\.js$").unwrap());
    let prefix = re
        .captures(&fixed)
        .and_then(|c| c.get(1).map(|m| m.as_str()))
        .unwrap_or("");
    format!("{prefix}js/plugins.js")
}

pub fn looks_struct(v: &str) -> bool {
    v.trim_start().starts_with(['[', '{'])
}

fn param_risky_key(k: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)file|folder|path|image|picture|pict\b|movie|video|sound|bgm|bgs|script|formula|condition|eval|regex|symbol|\btag\b|notetag|meta|\burl\b|font|event\s*name|eventname|plugin\s*command").unwrap()
    })
    .is_match(k)
        && !k.to_lowercase().contains("description")
}

fn param_soft_key(k: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)switch|variable").unwrap()).is_match(k)
}

fn param_label_end(k: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(?:name|text|label|title|message|msg|word|term|caption|help)s?$").unwrap())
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

fn auto_val(v: &str, src: &str) -> bool {
    static PLUGIN_PH: OnceLock<Regex> = OnceLock::new();
    static RISKY_BODY: OnceLock<Regex> = OnceLock::new();
    static QUOTED: OnceLock<Regex> = OnceLock::new();
    static BACKSLASH_WORD: OnceLock<FancyRegex> = OnceLock::new();
    static ASSET_EXT: OnceLock<Regex> = OnceLock::new();
    static PATH_ONLY: OnceLock<Regex> = OnceLock::new();

    if !is_translatable(v, src) {
        return false;
    }
    let no_ph = PLUGIN_PH
        .get_or_init(|| Regex::new(r"\{[A-Za-z_][A-Za-z0-9_]{0,24}\}").unwrap())
        .replace_all(v, "");
    if RISKY_BODY
        .get_or_init(|| Regex::new(r"[=$@{}]|[A-Za-z0-9_]_[A-Za-z0-9_]|//|/\*").unwrap())
        .is_match(&no_ph)
    {
        return false;
    }
    if QUOTED
        .get_or_init(|| Regex::new(r#"(?s)^\s*"[\s\S]*"\s*$"#).unwrap())
        .is_match(v)
    {
        return false;
    }
    if BACKSLASH_WORD
        .get_or_init(|| FancyRegex::new(r"\\[A-Za-z]{2,}(?![A-Za-z\[])").unwrap())
        .is_match(v)
        .unwrap_or(false)
    {
        return false;
    }
    let stripped = replace_esc(v, "");
    let t = stripped.trim();
    !(ASSET_EXT
        .get_or_init(|| {
            Regex::new(r"(?i)\.(?:png|jpe?g|gif|webp|ogg|m4a|wav|mp3|webm|mp4|js|json|css|html?)\s*$").unwrap()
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

pub fn draw_lits(s: &str) -> Vec<DrawLit> {
    static RE: OnceLock<FancyRegex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        FancyRegex::new(r#"\bdraw(?:TextEx|Text)\(\s*(`|"|')((?:\\[\s\S]|(?!\1)[^\\])*)\1(?=\s*[,)])"#)
            .unwrap()
    });
    let mut out = Vec::new();
    let mut pos = 0;
    while let Ok(Some(cap)) = re.captures_from_pos(s, pos) {
        let full = cap.get(0).unwrap();
        let q = cap.get(1).unwrap().as_str().chars().next().unwrap();
        let raw_m = cap.get(2).unwrap();
        out.push(DrawLit {
            q,
            raw: raw_m.as_str().to_string(),
            at: raw_m.start(),
        });
        pos = full.end();
        if pos >= s.len() {
            break;
        }
    }
    out
}

pub fn decode_js_lit(raw: &str) -> Option<String> {
    if raw.contains("${") {
        return None;
    }
    static ESC_GOOD: OnceLock<Regex> = OnceLock::new();
    let stripped = ESC_GOOD
        .get_or_init(|| Regex::new(r#"\\[\\`"']"#).unwrap())
        .replace_all(raw, "");
    if stripped.contains('\\') {
        return None;
    }
    Some(
        ESC_GOOD
            .get()
            .unwrap()
            .replace_all(raw, |caps: &regex::Captures| caps[0][1..].to_string())
            .into_owned(),
    )
}

pub fn encode_js_lit(t: &str, q: char) -> String {
    let mut o = t.replace('\\', "\\\\");
    if q == '`' {
        o = o.replace('`', "\\`").replace("${", "\\${");
    } else {
        o = o.replace(q, &format!("\\{q}"));
    }
    o
}

fn quoted_inner(x: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    if !RE
        .get_or_init(|| Regex::new(r#"(?s)^\s*"[\s\S]*"\s*$"#).unwrap())
        .is_match(x)
    {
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

    fn walk(
        x: &Value,
        path: Vec<Value>,
        key: Option<&str>,
        ctx: bool,
        src: &str,
        depth: usize,
        out: &mut Vec<NestedLeaf>,
    ) {
        static SCRIPT_END: OnceLock<Regex> = OnceLock::new();
        static DRAW_CALL: OnceLock<Regex> = OnceLock::new();
        static RISKY: OnceLock<Regex> = OnceLock::new();
        match x {
            Value::String(s) => {
                if looks_struct(s) {
                    if depth < 4 {
                        out.extend(nested_leaves(s, &path, src, depth + 1, key));
                    }
                    return;
                }
                if let Some(k) = key {
                    if SCRIPT_END
                        .get_or_init(|| Regex::new(r"(?i)script$").unwrap())
                        .is_match(k)
                        && DRAW_CALL
                            .get_or_init(|| Regex::new(r"\bdraw(?:TextEx|Text)\(").unwrap())
                            .is_match(s)
                    {
                        for (n, lit) in draw_lits(s).into_iter().enumerate() {
                            if let Some(t) = decode_js_lit(&lit.raw) {
                                let cleaned = replace_esc(&t, "");
                                if is_translatable(&t, src)
                                    && !RISKY
                                        .get_or_init(|| Regex::new(r"[=$@{}]|[A-Za-z0-9_]_[A-Za-z0-9_]|//|/\*").unwrap())
                                        .is_match(&cleaned)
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
                }
                let q = quoted_inner(s);
                let val = q.as_deref().unwrap_or(s.as_str());
                let is_leaf_ok = key.is_some_and(|k| !param_risky_key(k) && leaf_key(k) && auto_val(val, src));
                let is_ctx_ok = ctx
                    && key.map_or(true, |k| !param_risky_key(k) && !id_key(k))
                    && auto_val(val, src);
                if is_leaf_ok || is_ctx_ok {
                    out.push(NestedLeaf {
                        path,
                        text: if q.is_some() { val.to_string() } else { s.clone() },
                        quoted: q.is_some(),
                    });
                }
            }
            Value::Array(arr) => {
                for (i, y) in arr.iter().enumerate() {
                    let mut p = path.clone();
                    p.push(json!(i));
                    walk(y, p, key, ctx, src, depth, out);
                }
            }
            Value::Object(map) => {
                for (k, y) in map {
                    let mut p = path.clone();
                    p.push(json!(k));
                    walk(y, p, Some(k.as_str()), ctx || label_ctx(k), src, depth, out);
                }
            }
            _ => {}
        }
    }

    let mut start_path = base_path.to_vec();
    start_path.push(json!("@json"));
    let init_ctx = pkey.is_some_and(|k| label_ctx(k) && !param_risky_key(k));
    walk(&node, start_path, pkey, init_ctx, src, depth, &mut out);
    out
}

fn nz(x: &str) -> String {
    x.split_whitespace().collect::<Vec<_>>().join(" ")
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

pub fn set_deep(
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
    if head.is_empty() {
        return Err(RpgtlError::InvalidInput("path tidak cocok dengan file asli".to_string()));
    }
    let slot = get_mut_at(root, head)
        .ok_or_else(|| RpgtlError::InvalidInput("path tidak cocok dengan file asli".to_string()))?;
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
            if nz(&cur) != nz(orig) {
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
        if nz(&cur) != nz(orig) {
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

    let inner: Value = serde_json::from_str(cur_str)
        .map_err(|_| RpgtlError::InvalidInput("JSON bersarang di file asli tidak valid".to_string()))?;
    let mut wrapped = Value::Array(vec![inner]);
    let mut sub_path = vec![json!(0)];
    sub_path.extend_from_slice(&pa[j_idx + 1..]);
    if let Some(nth) = dn {
        sub_path.push(json!("#d"));
        sub_path.push(json!(nth));
    }
    set_deep(&mut wrapped, &sub_path, text, orig, quoted)?;
    *slot = Value::String(serde_json::to_string(&wrapped[0])?);
    Ok(())
}

pub fn allow_sets(a: Option<&PluginAllow>) -> (HashSet<String>, HashSet<String>, HashSet<String>, bool, HashSet<String>) {
    match a {
        Some(al) => (
            al.mz.iter().cloned().collect(),
            al.mv.iter().cloned().collect(),
            al.param.iter().cloned().collect(),
            al.auto,
            al.skip.iter().cloned().collect(),
        ),
        None => (HashSet::new(), HashSet::new(), HashSet::new(), false, HashSet::new()),
    }
}
