use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Mutex, OnceLock};

use fancy_regex::Regex as FancyRegex;
use regex::Regex;

use crate::config::{cut_max_for, ui_msg, ProjectConfig, CUT_RATIO, LINE_WARN};
use crate::vocab::{
    detect_lang, esc_fast_regex, esc_regex, is_ja, may_have_esc, needs_fancy_esc, replace_esc,
    safe_fancy_replace_all, ESC_FAST_PATTERN, ESC_PATTERN,
};

pub trait TextMeasurer: Send + Sync {
    fn measure_px(&self, text: String, font: String, size: f32) -> f32;
}

/// Per-operation cache wrapping a `TextMeasurer` to eliminate redundant JNI/FFI round-trips
/// (including `SAMPLE_ID` inside `limit_for` and repeated wrapped-line measurements).
pub struct CachedTextMeasurer<'a> {
    inner: &'a dyn TextMeasurer,
    cache: Mutex<HashMap<(String, String, u32), f32>>,
}

impl<'a> CachedTextMeasurer<'a> {
    pub fn new(inner: &'a dyn TextMeasurer) -> Self {
        Self {
            inner,
            cache: Mutex::new(HashMap::new()),
        }
    }
}

impl TextMeasurer for CachedTextMeasurer<'_> {
    fn measure_px(&self, text: String, font: String, size: f32) -> f32 {
        let bits = size.to_bits();
        if let Ok(g) = self.cache.lock() {
            if let Some(&v) = g.get(&(text.clone(), font.clone(), bits)) {
                return v;
            }
        }
        let v = self.inner.measure_px(text.clone(), font.clone(), size);
        if let Ok(mut g) = self.cache.lock() {
            if g.len() < 4096 {
                g.insert((text, font, bits), v);
            }
        }
        v
    }
}

fn mask_pattern_with(esc_pat: &str) -> String {
    [
        r"\\[A-Za-z]+\[\\[A-Za-z]+\[\d+\]\]",
        r"%\d+\$[sd]",
        r"\\[A-Za-z]+\[[A-Za-z0-9_]{1,12}\]",
        esc_pat,
        r"\{[A-Za-z_][A-Za-z0-9_]{0,24}\}",
        r"%[sd]\b",
        r"&(?:nbsp|amp|lt|gt|quot|#\d+);",
    ]
    .join("|")
}

pub fn mask_pattern() -> String {
    mask_pattern_with(ESC_PATTERN)
}

pub fn mask_regex() -> &'static FancyRegex {
    static RE: OnceLock<FancyRegex> = OnceLock::new();
    RE.get_or_init(|| FancyRegex::new(&mask_pattern()).expect("MASK regex must compile"))
}

fn mask_fast_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&mask_pattern_with(ESC_FAST_PATTERN)).expect("MASK_FAST regex must compile")
    })
}

fn esc_lead_regex() -> &'static FancyRegex {
    static RE: OnceLock<FancyRegex> = OnceLock::new();
    RE.get_or_init(|| {
        let pat = format!(r"^(?:\s*(?:{}))+\s*", mask_pattern());
        FancyRegex::new(&pat).expect("ESC_LEAD regex must compile")
    })
}

fn esc_lead_fast_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let pat = format!(r"^(?:\s*(?:{}))+\s*", mask_pattern_with(ESC_FAST_PATTERN));
        Regex::new(&pat).expect("ESC_LEAD_FAST regex must compile")
    })
}

fn esc_trail_regex() -> &'static FancyRegex {
    static RE: OnceLock<FancyRegex> = OnceLock::new();
    RE.get_or_init(|| {
        let pat = format!(r"(?:\s*(?:{}))+\s*$", mask_pattern());
        FancyRegex::new(&pat).expect("ESC_TRAIL regex must compile")
    })
}

fn esc_trail_fast_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let pat = format!(r"(?:\s*(?:{}))+\s*$", mask_pattern_with(ESC_FAST_PATTERN));
        Regex::new(&pat).expect("ESC_TRAIL_FAST regex must compile")
    })
}

#[inline]
pub fn may_have_mask_token(text: &str) -> bool {
    text.bytes()
        .any(|b| matches!(b, b'\\' | b'<' | b'%' | b'{' | b'$' | b'[' | b'&'))
        || text.contains(['¥', '￥'])
}

#[inline]
fn is_nvp_prefix(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3
        && b[0] == b'\\'
        && b[2] == b'['
        && matches!(b[1], b'N' | b'n' | b'V' | b'v' | b'P' | b'p')
}

#[inline]
fn is_icon_prefix(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0] == b'\\' && b[2] == b'[' && matches!(b[1], b'I' | b'i')
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaskedText {
    pub text: String,
    pub tokens: Vec<String>,
    pub lead: String,
    pub trail: String,
}

pub fn mask_text(text: &str) -> MaskedText {
    if !may_have_mask_token(text) {
        return MaskedText {
            text: text.to_string(),
            tokens: Vec::new(),
            lead: String::new(),
            trail: String::new(),
        };
    }

    let mut lead = String::new();
    let mut trail = String::new();
    let mut core = text;
    let use_fancy = needs_fancy_esc(text);

    if !use_fancy {
        if let Some(m) = esc_lead_fast_regex().find(core) {
            if m.start() == 0 {
                lead = m.as_str().to_string();
                core = &core[m.end()..];
            }
        }
        if let Some(m) = esc_trail_fast_regex().find(core) {
            if m.end() == core.len() {
                trail = m.as_str().to_string();
                core = &core[..m.start()];
            }
        }
        if core.trim().is_empty() {
            lead.clear();
            trail.clear();
            core = text;
        }
        let mut tokens = Vec::new();
        let mut out = String::with_capacity(core.len());
        let mut last = 0;
        for m in mask_fast_regex().find_iter(core) {
            out.push_str(&core[last..m.start()]);
            let idx = tokens.len();
            tokens.push(m.as_str().to_string());
            let _ = write!(out, "⟦{idx}⟧");
            last = m.end();
        }
        out.push_str(&core[last..]);
        return MaskedText {
            text: out,
            tokens,
            lead,
            trail,
        };
    }

    if let Ok(Some(m)) = esc_lead_regex().find(core) {
        if m.start() == 0 {
            lead = m.as_str().to_string();
            core = &core[m.end()..];
        }
    }
    // Trim trailing whitespace before matching trail regex to avoid nested \s* backtracking.
    let trimmed_core = core.trim_end();
    if let Ok(Some(m)) = esc_trail_regex().find(trimmed_core) {
        if m.end() == trimmed_core.len() {
            trail = core[m.start()..].to_string();
            core = &core[..m.start()];
        }
    }
    if core.trim().is_empty() {
        lead.clear();
        trail.clear();
        core = text;
    }

    let mut tokens = Vec::new();
    let re = mask_regex();
    let mut out = String::with_capacity(core.len());
    let mut last = 0;
    while let Ok(Some(m)) = re.find_from_pos(core, last) {
        out.push_str(&core[last..m.start()]);
        let idx = tokens.len();
        tokens.push(m.as_str().to_string());
        let _ = write!(out, "⟦{idx}⟧");
        last = m.end();
        if last >= core.len() {
            break;
        }
    }
    out.push_str(&core[last..]);

    MaskedText {
        text: out,
        tokens,
        lead,
        trail,
    }
}

pub fn unmask_text(text: &str, tokens: &[String]) -> (bool, String) {
    if !text.contains('⟦') {
        return (tokens.is_empty(), text.to_string());
    }
    static TOK_RE: OnceLock<Regex> = OnceLock::new();
    let mut seen = vec![0usize; tokens.len()];
    let mut ok = true;
    let out = TOK_RE
        .get_or_init(|| Regex::new(r"⟦(\d+)⟧").unwrap())
        .replace_all(text, |caps: &regex::Captures| {
            let idx = caps[1].parse::<usize>().ok();
            match idx.and_then(|i| tokens.get(i).map(|tok| (i, tok))) {
                Some((i, tok)) => {
                    seen[i] += 1;
                    tok.clone()
                }
                None => {
                    ok = false;
                    caps[0].to_string()
                }
            }
        });
    let all_once = ok && seen.iter().all(|&c| c == 1);
    (all_once, out.into_owned())
}

pub fn unmask_full(text: &str, masked: &MaskedText) -> (bool, String) {
    let (ok, core) = unmask_text(text, &masked.tokens);
    let mut out = String::with_capacity(masked.lead.len() + core.len() + masked.trail.len());
    out.push_str(&masked.lead);
    out.push_str(&core);
    out.push_str(&masked.trail);
    (ok, out)
}

pub fn kw_lost(orig: &str, tr: &str) -> bool {
    if !orig
        .bytes()
        .any(|b| matches!(b, b'=' | b'<' | b'>' | b'&' | b'|' | b'(' | b'!' | b'$' | b'@'))
    {
        return false;
    }
    static CODEY: OnceLock<Regex> = OnceLock::new();
    static CODE_WORDS: OnceLock<Regex> = OnceLock::new();
    let codey = CODEY.get_or_init(|| {
        Regex::new(r"[=!<>]=|&&|\|\||\b(?:if|elsif|unless|while)\b\s*\(|\b(?:if|elsif|unless|while)\s+[!$@]+[A-Za-z_]|\b[A-Za-z_][A-Za-z0-9_]*\s*=\s*[^\s=]").unwrap()
    });
    if !codey.is_match(orig) {
        return false;
    }
    let cw = CODE_WORDS.get_or_init(|| {
        Regex::new(r"\b(?:if|elsif|else|unless|while|true|false|nil|null|return)\b").unwrap()
    });
    fn count<'a>(x: &'a str, cw: &Regex) -> HashMap<&'a str, usize> {
        let mut m = HashMap::new();
        for mat in cw.find_iter(x) {
            *m.entry(mat.as_str()).or_insert(0) += 1;
        }
        m
    }
    let a = count(orig, cw);
    let b = count(tr, cw);
    a.iter().any(|(w, &n)| b.get(w).copied().unwrap_or(0) < n)
}

fn ja_angle_match(s: &str) -> bool {
    if !s.contains('<') {
        return false;
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<[^<>\n]*[\u{3000}-\u{9fff}\u{ff00}-\u{ffef}][^<>\n]*>").unwrap())
        .is_match(s)
}

fn is_angle_tag(s: &str) -> bool {
    if !s.starts_with('<') {
        return false;
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^</?[A-Za-z][^<>]*>$").unwrap())
        .is_match(s)
}

pub fn code_problem(masked_orig: &str, masked_tr: &str) -> Option<&'static str> {
    if may_have_mask_token(masked_tr) {
        let ign = ja_angle_match(masked_orig);
        if !needs_fancy_esc(masked_tr) {
            for m in mask_fast_regex().find_iter(masked_tr) {
                if !(ign && is_angle_tag(m.as_str())) {
                    return Some(ui_msg::CODE_ADDED);
                }
            }
        } else {
            let re = mask_regex();
            let mut pos = 0;
            while let Ok(Some(m)) = re.find_from_pos(masked_tr, pos) {
                let tok = m.as_str();
                if !(ign && is_angle_tag(tok)) {
                    return Some(ui_msg::CODE_ADDED);
                }
                pos = m.end();
                if pos >= masked_tr.len() {
                    break;
                }
            }
        }
    }
    if kw_lost(masked_orig, masked_tr) {
        Some(ui_msg::CODE_WORD)
    } else {
        None
    }
}

fn collect_mask_tokens<'a>(x: &'a str, ign: bool, out: &mut Vec<&'a str>) {
    out.clear();
    if !may_have_mask_token(x) {
        return;
    }
    if !needs_fancy_esc(x) {
        for m in mask_fast_regex().find_iter(x) {
            let s = m.as_str();
            if !(ign && is_angle_tag(s)) {
                out.push(s);
            }
        }
    } else {
        let re = mask_regex();
        let mut pos = 0;
        while let Ok(Some(m)) = re.find_from_pos(x, pos) {
            let s = m.as_str();
            if !(ign && is_angle_tag(s)) {
                out.push(s);
            }
            pos = m.end();
            if pos >= x.len() {
                break;
            }
        }
    }
    out.sort_unstable();
}

pub fn code_diff(original: &str, translation: &str, status: &str) -> bool {
    let t = translation.trim();
    if t.is_empty() || status == "skipped" || status == "pending" {
        return false;
    }
    let ign = ja_angle_match(original);
    let mut a = Vec::new();
    let mut b = Vec::new();
    collect_mask_tokens(original, ign, &mut a);
    collect_mask_tokens(t, ign, &mut b);
    if a != b {
        return true;
    }
    kw_lost(&strip_escapes(original), &strip_escapes(t))
}

pub fn strip_escapes(s: &str) -> String {
    replace_esc(s, "")
}

#[inline]
fn raw_vis_width(s: &str) -> usize {
    let mut w = 0usize;
    for c in s.chars() {
        w += if (c as u32) >= 0x2e80 { 2 } else { 1 };
    }
    w
}

pub fn vis_width(line: &str) -> usize {
    if !may_have_esc(line) {
        return raw_vis_width(line);
    }
    let mut width = 0usize;
    let mut last = 0usize;
    if !needs_fancy_esc(line) {
        for m in esc_fast_regex().find_iter(line) {
            width += raw_vis_width(&line[last..m.start()]);
            let s = m.as_str();
            if is_nvp_prefix(s) {
                width += 4;
            } else if is_icon_prefix(s) {
                width += 2;
            }
            last = m.end();
        }
    } else {
        let re = esc_regex();
        while let Ok(Some(m)) = re.find_from_pos(line, last) {
            width += raw_vis_width(&line[last..m.start()]);
            let s = m.as_str();
            if is_nvp_prefix(s) {
                width += 4;
            } else if is_icon_prefix(s) {
                width += 2;
            }
            last = m.end();
            if last >= line.len() {
                break;
            }
        }
    }
    width + raw_vis_width(&line[last..])
}

pub fn measure_line_px(line: &str, measurer: &dyn TextMeasurer, font: &str, size: f32) -> f64 {
    let f = if font.trim().is_empty() {
        "Arial"
    } else {
        font.trim()
    };
    let px = size.max(8.0);
    if !may_have_esc(line) {
        return measurer.measure_px(line.to_string(), f.to_string(), px) as f64;
    }
    let mut icons = 0usize;
    let mut sub = String::with_capacity(line.len());
    let mut last = 0usize;
    if !needs_fancy_esc(line) {
        for m in esc_fast_regex().find_iter(line) {
            sub.push_str(&line[last..m.start()]);
            let s = m.as_str();
            if is_icon_prefix(s) {
                icons += 1;
            } else if is_nvp_prefix(s) {
                sub.push_str("0000");
            }
            last = m.end();
        }
    } else {
        let re = esc_regex();
        while let Ok(Some(m)) = re.find_from_pos(line, last) {
            sub.push_str(&line[last..m.start()]);
            let s = m.as_str();
            if is_icon_prefix(s) {
                icons += 1;
            } else if is_nvp_prefix(s) {
                sub.push_str("0000");
            }
            last = m.end();
            if last >= line.len() {
                break;
            }
        }
    }
    sub.push_str(&line[last..]);
    measurer.measure_px(sub, f.to_string(), px) as f64 + (icons as f64) * 36.0
}

pub fn has_long_line(text: &str) -> bool {
    text.split('\n').any(|l| vis_width(l) > LINE_WARN)
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineLimit {
    pub line: usize,
    pub lines: usize,
    pub box_w: f64,
    pub px: bool,
    pub wrap: bool,
    pub page: bool,
}

const SAMPLE_ID: &str = "Saya tidak tahu apa yang harus dilakukan terhadap hal itu, kata dia.";

/// Split on whitespace outside `<...>` tags without invoking FancyRegex.
fn split_words_outside_tags(joined: &str) -> Vec<&str> {
    if !joined.contains('<') {
        return joined.split_whitespace().collect();
    }
    let mut words = Vec::new();
    let bytes = joined.as_bytes();
    let mut start = 0usize;
    let mut in_tag = false;
    let mut i = 0usize;
    while i < joined.len() {
        let ch = joined[i..].chars().next().unwrap();
        let next = i + ch.len_utf8();
        if ch == '<' {
            // Check whether a closing '>' follows without another '<'.
            if let Some(gt) = bytes[next..].iter().position(|&b| b == b'>' || b == b'<') {
                if bytes[next + gt] == b'>' {
                    in_tag = true;
                }
            }
        } else if ch == '>' && in_tag {
            in_tag = false;
        } else if ch.is_whitespace() && !in_tag {
            if start < i {
                words.push(&joined[start..i]);
            }
            start = next;
        }
        i = next;
    }
    if start < joined.len() {
        words.push(&joined[start..]);
    }
    words
}

pub fn wrap_lines(text: &str, width: f64, measure: &dyn Fn(&str) -> f64) -> Option<Vec<String>> {
    let trimmed = text.trim_matches('\n');
    if width <= 0.0 || trimmed.split('\n').all(|l| measure(l) <= width) {
        return None;
    }
    let joined = if trimmed.contains('\n') {
        std::borrow::Cow::Owned(trimmed.replace('\n', " "))
    } else {
        std::borrow::Cow::Borrowed(trimmed)
    };
    let words = split_words_outside_tags(&joined);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cand = String::new();
    for w in words {
        if cur.is_empty() {
            cur.push_str(w);
            continue;
        }
        cand.clear();
        cand.reserve(cur.len() + 1 + w.len());
        cand.push_str(&cur);
        cand.push(' ');
        cand.push_str(w);
        if measure(&cand) > width {
            out.push(std::mem::take(&mut cur));
            cur.push_str(w);
        } else {
            cur.push(' ');
            cur.push_str(w);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Some(out)
}

pub fn split_pages(lines: &[String], rows: usize) -> Vec<Vec<String>> {
    static ENDS_SENT: OnceLock<Regex> = OnceLock::new();
    let ends_sent = ENDS_SENT
        .get_or_init(|| Regex::new(r#"[.!?…。！？」』”"')）]\s*$"#).unwrap());
    let n = lines.len();
    let r = rows.max(1);
    if n <= r {
        return vec![lines.to_vec()];
    }
    let k = (n + r - 1) / r;
    let mut out = Vec::with_capacity(k);
    let mut at = 0usize;
    for pg in 0..(k - 1) {
        let left = k - pg - 1;
        let t = ((n * (pg + 1)) as f64 / k as f64).round() as usize;
        let lo = (at + 1).max(n.saturating_sub(r * left));
        let hi = (at + r).min(n - left);
        let mut cut = t.max(lo).min(hi);
        for c in [t, t.saturating_sub(1), t + 1] {
            if c >= lo && c <= hi && ends_sent.is_match(&strip_escapes(&lines[c - 1])) {
                cut = c;
                break;
            }
        }
        out.push(lines[at..cut].to_vec());
        at = cut;
    }
    out.push(lines[at..].to_vec());
    out
}

/// Extract the final element of a JSON array path without allocating a full AST.
fn path_last_key(path_json: &str) -> std::borrow::Cow<'_, str> {
    let trimmed = path_json.trim_end();
    if let Some(inner) = trimmed.strip_suffix(']') {
        let inner = inner.trim_end();
        if let Some(without_q) = inner.strip_suffix('"') {
            let mut escaped = false;
            let bytes = without_q.as_bytes();
            let mut i = bytes.len();
            while i > 0 {
                i -= 1;
                if bytes[i] == b'"' {
                    let mut bs = 0usize;
                    let mut j = i;
                    while j > 0 && bytes[j - 1] == b'\\' {
                        bs += 1;
                        j -= 1;
                    }
                    if bs % 2 == 0 {
                        let raw = &without_q[i + 1..];
                        if !escaped {
                            return std::borrow::Cow::Borrowed(raw);
                        }
                        if let Ok(s) = serde_json::from_str::<String>(&without_q[i..].to_string().chars().chain(std::iter::once('"')).collect::<String>()) {
                            return std::borrow::Cow::Owned(s);
                        }
                        return std::borrow::Cow::Borrowed(raw);
                    }
                } else if bytes[i] == b'\\' {
                    escaped = true;
                }
            }
        }
        if let Some(pos) = inner.rfind([',', '[']) {
            let tok = inner[pos + 1..].trim();
            if !tok.is_empty() {
                return std::borrow::Cow::Borrowed(tok);
            }
        }
    }
    serde_json::from_str::<Vec<serde_json::Value>>(path_json)
        .ok()
        .and_then(|arr| arr.last().cloned())
        .map(|v| match v {
            serde_json::Value::String(s) => std::borrow::Cow::Owned(s),
            other => std::borrow::Cow::Owned(other.to_string()),
        })
        .unwrap_or_default()
}

#[inline]
fn is_message_key(key: &str) -> bool {
    let b = key.as_bytes();
    b.len() == 8 && &b[..7] == b"message" && b[7].is_ascii_digit()
}

pub fn limit_for(
    kind: &str,
    category: &str,
    path_json: &str,
    has_face: bool,
    cfg: &ProjectConfig,
    measurer: Option<&dyn TextMeasurer>,
) -> Option<LineLimit> {
    let rows = cfg.wrap_rows.max(1) as usize;
    let (px, width, face) =
        if cfg.wrap_px && measurer.is_some() && (cfg.wrap_box > 0.0 || cfg.wrap_box_face > 0.0) {
            (true, cfg.wrap_box.max(0.0), cfg.wrap_box_face.max(0.0))
        } else {
            (false, cfg.wrap_width as f64, cfg.wrap_face as f64)
        };

    let (box_w, lines, wrap, page) = if kind == "block" && category == "dialog" {
        (if has_face { face } else { width }, rows, true, true)
    } else if kind == "field" && category != "plugin" {
        let key = path_last_key(path_json);
        if key == "description" || key == "profile" {
            (width, 2, true, false)
        } else if is_message_key(&key) {
            (width, 1, false, false)
        } else {
            return None;
        }
    } else {
        return None;
    };

    if box_w <= 0.0 {
        return None;
    }

    let line = if px {
        let m = measurer.unwrap();
        let avg = measure_line_px(SAMPLE_ID, m, &cfg.wrap_font, cfg.wrap_font_size as f32)
            / (SAMPLE_ID.chars().count() as f64);
        if avg > 0.0 {
            ((box_w / avg) * 0.95).floor().max(8.0) as usize
        } else {
            box_w as usize
        }
    } else {
        box_w as usize
    };

    Some(LineLimit {
        line,
        lines,
        box_w,
        px,
        wrap,
        page,
    })
}

#[inline]
fn vis_width_flat_trimmed(s: &str) -> usize {
    let trimmed = s.trim();
    if !trimmed.contains('\n') {
        return vis_width(trimmed);
    }
    vis_width(&trimmed.replace('\n', " "))
}

pub fn cut_risk(
    kind: &str,
    category: &str,
    path_json: &str,
    has_face: bool,
    original: &str,
    translation: &str,
    status: &str,
    cfg: &ProjectConfig,
    measurer: Option<&dyn TextMeasurer>,
) -> Option<String> {
    if translation.trim().is_empty() || status == "skipped" || status == "pending" {
        return None;
    }
    if let Some(lim) = limit_for(kind, category, path_json, has_face, cfg, measurer) {
        let font = cfg.wrap_font.as_str();
        let fsize = cfg.wrap_font_size as f32;
        let measure_fn = |l: &str| -> f64 {
            if lim.px {
                measure_line_px(l, measurer.unwrap(), font, fsize)
            } else {
                vis_width(l) as f64
            }
        };
        let wrapped = if lim.wrap {
            wrap_lines(translation, lim.box_w, &measure_fn)
        } else {
            None
        };
        let (line_count, max_w) = if let Some(ref wlines) = wrapped {
            let max_w = wlines.iter().map(|l| measure_fn(l)).fold(0.0_f64, f64::max);
            (wlines.len(), max_w)
        } else {
            let mut cnt = 0usize;
            let mut max_w = 0.0_f64;
            for l in translation.trim_matches('\n').split('\n') {
                cnt += 1;
                max_w = max_w.max(measure_fn(l));
            }
            (cnt, max_w)
        };
        if !lim.page && line_count > lim.lines {
            return Some(format!("{line_count} baris (maks {})", lim.lines));
        }
        if max_w > lim.box_w {
            return if lim.px {
                Some(format!(
                    "baris {}px (maks {}px)",
                    max_w.round() as i64,
                    lim.box_w as i64
                ))
            } else {
                Some(format!(
                    "baris {} (maks {})",
                    max_w as i64, lim.box_w as i64
                ))
            };
        }
        return None;
    }

    let max = cut_max_for(category)?;
    let tw = vis_width_flat_trimmed(translation);
    let ow = vis_width_flat_trimmed(original);
    if tw > max && tw > ow {
        return Some(format!("lebar {tw} (asli {ow})"));
    }
    if tw >= 10 && ow > 0 && (tw as f64) > (ow as f64) * CUT_RATIO {
        return Some(format!("lebar {tw} (asli {ow})"));
    }
    None
}

pub fn label_limit(kind: &str, category: &str, original: &str, cfg: &ProjectConfig) -> usize {
    if !cfg.label_max || kind == "block" {
        return 0;
    }
    let Some(max) = cut_max_for(category) else {
        return 0;
    };
    let ow = vis_width_flat_trimmed(original);
    let mut lim = max.max(ow);
    if ow > 0 {
        lim = lim.min(((ow as f64) * CUT_RATIO).floor().max(9.0) as usize);
    }
    lim
}

pub fn is_translatable(s: &str, src: &str) -> bool {
    let t = replace_esc(s, "");
    let t = t.trim();
    if src == "all" {
        return !t.is_empty();
    }
    if src == "auto" {
        return matches!(detect_lang(t), Some("ja" | "en"));
    }
    !t.is_empty() && (!(src == "ja" || src == "zh") || is_ja(t))
}

pub fn key_only(s: &str) -> bool {
    if !s.contains("#{") && !s.contains("${") && !s.contains("{{") {
        return false;
    }
    let no_esc = replace_esc(s, "");
    let mut letters = 0usize;
    for ch in no_esc.chars() {
        if ch.is_alphabetic() {
            letters += 1;
            if letters > 1 {
                return false;
            }
        }
    }
    true
}

fn kanji_digit(c: char) -> Option<i64> {
    Some(match c {
        '一' => 1,
        '二' => 2,
        '两' => 2,
        '兩' => 2,
        '三' => 3,
        '四' => 4,
        '五' => 5,
        '六' => 6,
        '七' => 7,
        '八' => 8,
        '九' => 9,
        _ => return None,
    })
}

fn kanji_num(k: &str) -> Option<i64> {
    if let Some(i) = k.find('十') {
        let a = &k[..i];
        let b = &k[i + '十'.len_utf8()..];
        let left = if a.is_empty() {
            1
        } else {
            kanji_digit(a.chars().next()?)?
        };
        let right = if b.is_empty() {
            0
        } else {
            kanji_digit(b.chars().next()?)?
        };
        Some(left * 10 + right)
    } else if k.chars().count() == 1 {
        kanji_digit(k.chars().next()?)
    } else {
        None
    }
}

fn num_unit_mult(unit: &str) -> f64 {
    match unit {
        "万" | "萬" => 1e4,
        "億" => 1e8,
        "千" => 1e3,
        "百" => 100.0,
        "割" => 10.0,
        _ if unit.eq_ignore_ascii_case("ribu")
            || unit.eq_ignore_ascii_case("rb")
            || unit.eq_ignore_ascii_case("k")
            || unit.eq_ignore_ascii_case("thousand") =>
        {
            1e3
        }
        _ if unit.eq_ignore_ascii_case("ratus") => 100.0,
        _ if unit.eq_ignore_ascii_case("juta")
            || unit.eq_ignore_ascii_case("jt")
            || unit.eq_ignore_ascii_case("million") =>
        {
            1e6
        }
        _ if unit.eq_ignore_ascii_case("miliar") || unit.eq_ignore_ascii_case("billion") => 1e9,
        _ => 1.0,
    }
}

#[inline]
fn has_kanji_digit_char(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, '一' | '二' | '两' | '兩' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '十'))
}

#[inline]
fn has_any_digit_or_kanji(s: &str, kanji: bool) -> bool {
    if s.bytes().any(|b| b.is_ascii_digit()) {
        return true;
    }
    if s.chars().any(|c| ('０'..='９').contains(&c)) {
        return true;
    }
    kanji && has_kanji_digit_char(s)
}

fn replace_kanji_with_re(input: &str, re: &FancyRegex) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last = 0;
    while let Ok(Some(cap)) = re.captures_from_pos(input, last) {
        let m = cap.get(0).unwrap();
        out.push_str(&input[last..m.start()]);
        if let Some(v) = kanji_num(m.as_str()) {
            let _ = write!(out, "{v}");
        } else {
            out.push_str(m.as_str());
        }
        last = m.end();
        if last >= input.len() {
            break;
        }
    }
    out.push_str(&input[last..]);
    out
}

fn num_vals(x: &str, kanji: bool) -> Vec<String> {
    if !has_any_digit_or_kanji(x, kanji) {
        return Vec::new();
    }
    static TOK: OnceLock<Regex> = OnceLock::new();
    static KANJI_UNIT: OnceLock<FancyRegex> = OnceLock::new();
    static KANJI_CTR: OnceLock<FancyRegex> = OnceLock::new();
    static THOUS: OnceLock<FancyRegex> = OnceLock::new();
    static DEC_COMMA: OnceLock<FancyRegex> = OnceLock::new();
    static MAN_COMB: OnceLock<FancyRegex> = OnceLock::new();
    static NUM_RE: OnceLock<FancyRegex> = OnceLock::new();

    let mut t0 = if x.contains('⟦') {
        TOK.get_or_init(|| Regex::new(r"⟦\d+⟧").unwrap())
            .replace_all(x, " ")
            .into_owned()
    } else {
        x.to_string()
    };
    if may_have_esc(&t0) {
        t0 = replace_esc(&t0, " ");
    }
    if kanji && has_kanji_digit_char(&t0) {
        let re_unit = KANJI_UNIT.get_or_init(|| {
            FancyRegex::new(r"([一二两兩三四五六七八九十]{1,3})(?=万|萬|億|千|百|割)").unwrap()
        });
        t0 = replace_kanji_with_re(&t0, re_unit);
        let re_ctr = KANJI_CTR.get_or_init(|| {
            FancyRegex::new(
                r"([一二两兩三四五六七八九十]{1,3})(?=件|个|個|回|次|ターン|倍|人|名|枚|本|匹|体|秒|分|時|时|日|天|年|月|週|周|種|种|段|層|层|階|阶|番|つ|度|章|話|话|撃|击|発|发|羽|頭|头|隻|只|台|組|组|套|点|點|級|级|星|%|％)|[两兩]",
            )
            .unwrap()
        });
        t0 = replace_kanji_with_re(&t0, re_ctr);
    }

    let fullwidth_norm: std::borrow::Cow<'_, str> = if t0.chars().any(|c| ('０'..='９').contains(&c)) {
        std::borrow::Cow::Owned(
            t0.chars()
                .map(|c| {
                    if ('０'..='９').contains(&c) {
                        char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)
                    } else {
                        c
                    }
                })
                .collect(),
        )
    } else {
        std::borrow::Cow::Borrowed(&t0)
    };
    if !fullwidth_norm.bytes().any(|b| b.is_ascii_digit()) {
        return Vec::new();
    }
    let t1 = if fullwidth_norm.contains('.') || fullwidth_norm.contains(',') {
        let a = safe_fancy_replace_all(
            THOUS.get_or_init(|| FancyRegex::new(r"(\d)[.,](?=\d{3}(?!\d))").unwrap()),
            &fullwidth_norm,
            "$1",
        );
        std::borrow::Cow::Owned(safe_fancy_replace_all(
            DEC_COMMA.get_or_init(|| FancyRegex::new(r"(\d),(\d{1,2})(?!\d)").unwrap()),
            &a,
            "$1.$2",
        ))
    } else {
        fullwidth_norm
    };
    let t_man: std::borrow::Cow<'_, str> = if t1.contains('万') {
        let man_re = MAN_COMB.get_or_init(|| FancyRegex::new(r"(\d+)万(\d{1,4})(?!\d)").unwrap());
        let mut s = String::with_capacity(t1.len());
        let mut last = 0;
        while let Ok(Some(cap)) = man_re.captures_from_pos(&t1, last) {
            let m = cap.get(0).unwrap();
            s.push_str(&t1[last..m.start()]);
            let a: i64 = cap[1].parse().unwrap_or(0);
            let b: i64 = cap[2].parse().unwrap_or(0);
            let _ = write!(s, "{}", a * 10000 + b);
            last = m.end();
            if last >= t1.len() {
                break;
            }
        }
        s.push_str(&t1[last..]);
        std::borrow::Cow::Owned(s)
    } else {
        t1
    };

    let num_re = NUM_RE.get_or_init(|| {
        FancyRegex::new(r"(?i)(\d+(?:\.\d+)?)(?:\s*(?:(万|萬|億|千|百|割)|(ribu|rb|k|thousand|ratus|juta|jt|million|miliar|billion)(?![A-Za-z])))?").unwrap()
    });
    let mut out = Vec::new();
    let mut pos = 0;
    while let Ok(Some(cap)) = num_re.captures_from_pos(&t_man, pos) {
        let m = cap.get(0).unwrap();
        let val: f64 = cap[1].parse().unwrap_or(0.0);
        let mult = cap
            .get(2)
            .or_else(|| cap.get(3))
            .map(|u| num_unit_mult(u.as_str()))
            .unwrap_or(1.0);
        let rounded = (val * mult * 1000.0).round() / 1000.0;
        let s = if (rounded - rounded.round()).abs() < 1e-9 {
            format!("{}", rounded.round() as i64)
        } else {
            format!("{rounded}")
        };
        out.push(s);
        pos = m.end();
        if pos >= t_man.len() {
            break;
        }
    }
    out
}

fn num_word_value(w: &str) -> Option<&'static str> {
    Some(match w {
        "one" => "1",
        "two" => "2",
        "three" => "3",
        "four" => "4",
        "five" => "5",
        "six" => "6",
        "seven" => "7",
        "eight" => "8",
        "nine" => "9",
        "ten" => "10",
        "eleven" => "11",
        "twelve" => "12",
        "twenty" => "20",
        "thirty" => "30",
        "forty" => "40",
        "fifty" => "50",
        "hundred" => "100",
        _ => return None,
    })
}

pub fn num_diff(orig: &str, t: &str) -> bool {
    static NUM_WORD_RE: OnceLock<Regex> = OnceLock::new();
    let a = num_vals(orig, false);
    let b = num_vals(t, false);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let mut ca: HashMap<&str, usize> = HashMap::with_capacity(a.len());
    let mut cb: HashMap<String, usize> = HashMap::with_capacity(b.len());
    for d in &a {
        *ca.entry(d.as_str()).or_insert(0) += 1;
    }
    for d in b {
        *cb.entry(d).or_insert(0) += 1;
    }
    let maps_eq = |ca: &HashMap<&str, usize>, cb: &HashMap<String, usize>| -> bool {
        ca.len() == cb.len()
            && ca.iter().all(|(k, &v)| cb.get(*k).copied().unwrap_or(0) == v)
    };
    if maps_eq(&ca, &cb) {
        return false;
    }
    if has_kanji_digit_char(orig) {
        let soft = num_vals(orig, true);
        let mut extra_soft: HashMap<String, usize> = HashMap::new();
        for d in soft {
            *extra_soft.entry(d).or_insert(0) += 1;
        }
        for (k, &v) in &ca {
            if let Some(sv) = extra_soft.get_mut(*k) {
                if *sv <= v {
                    extra_soft.remove(*k);
                } else {
                    *sv -= v;
                }
            }
        }
        for (d, n) in extra_soft {
            for _ in 0..n {
                let b_cnt = cb.get(d.as_str()).copied().unwrap_or(0);
                let a_cnt = ca.get(d.as_str()).copied().unwrap_or(0);
                if b_cnt > a_cnt {
                    if b_cnt == 1 {
                        cb.remove(d.as_str());
                    } else if let Some(slot) = cb.get_mut(d.as_str()) {
                        *slot -= 1;
                    }
                }
            }
        }
    }
    if maps_eq(&ca, &cb) {
        return false;
    }
    let low = orig.to_lowercase();
    for m in NUM_WORD_RE
        .get_or_init(|| {
            Regex::new(r"\b(?:one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|twenty|thirty|forty|fifty|hundred)\b").unwrap()
        })
        .find_iter(&low)
    {
        if let Some(d) = num_word_value(m.as_str()) {
            let b_cnt = cb.get(d).copied().unwrap_or(0);
            let a_cnt = ca.get(d).copied().unwrap_or(0);
            if b_cnt > a_cnt {
                if b_cnt == 1 {
                    cb.remove(d);
                } else if let Some(slot) = cb.get_mut(d) {
                    *slot -= 1;
                }
            }
        }
    }
    !maps_eq(&ca, &cb)
}

pub fn len_off(t: &str, orig: &str) -> bool {
    static TOK: OnceLock<Regex> = OnceLock::new();
    static WS: OnceLock<Regex> = OnceLock::new();
    let strip = |x: &str| -> String {
        let s = if x.contains('⟦') {
            TOK.get_or_init(|| Regex::new(r"⟦\d+⟧").unwrap())
                .replace_all(x, "")
        } else {
            std::borrow::Cow::Borrowed(x)
        };
        let s = if may_have_esc(&s) {
            std::borrow::Cow::Owned(replace_esc(&s, " "))
        } else {
            s
        };
        WS.get_or_init(|| Regex::new(r"\s+").unwrap())
            .replace_all(&s, " ")
            .trim()
            .to_string()
    };
    let a = strip(orig);
    let a_len = a.chars().count();
    if is_ja(&a) || a_len < 40 {
        return false;
    }
    let b = strip(t);
    let b_len = b.chars().count() as f64;
    let al = a_len as f64;
    b_len < al * 0.3 || b_len > al * 3.5
}
