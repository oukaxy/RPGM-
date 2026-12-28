use std::collections::HashMap;
use std::sync::OnceLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;

use crate::config::{cut_max_for, ui_msg, ProjectConfig, CUT_RATIO, LINE_WARN};
use crate::vocab::{
    detect_lang, esc_regex, is_ja, needs_fancy_esc, replace_esc, safe_fancy_replace_all,
    ESC_FAST_PATTERN, ESC_PATTERN,
};

pub trait TextMeasurer: Send + Sync {
    fn measure_px(&self, text: String, font: String, size: f32) -> f32;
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
    RE.get_or_init(|| Regex::new(&mask_pattern_with(ESC_FAST_PATTERN)).expect("MASK_FAST regex must compile"))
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaskedText {
    pub text: String,
    pub tokens: Vec<String>,
    pub lead: String,
    pub trail: String,
}

pub fn mask_text(text: &str) -> MaskedText {
    if !text
        .bytes()
        .any(|b| matches!(b, b'\\' | b'<' | b'%' | b'{' | b'$' | b'[' | b'&'))
        && !text.contains(['¥', '￥'])
    {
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
            out.push('⟦');
            out.push_str(&idx.to_string());
            out.push('⟧');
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
    if let Ok(Some(m)) = esc_trail_regex().find(core) {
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
    let re = mask_regex();
    let mut out = String::with_capacity(core.len());
    let mut last = 0;
    while let Ok(Some(m)) = re.find_from_pos(core, last) {
        out.push_str(&core[last..m.start()]);
        let idx = tokens.len();
        tokens.push(m.as_str().to_string());
        out.push('⟦');
        out.push_str(&idx.to_string());
        out.push('⟧');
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
    (ok, format!("{}{}{}", masked.lead, core, masked.trail))
}

pub fn kw_lost(orig: &str, tr: &str) -> bool {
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
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<[^<>\n]*[\u{3000}-\u{9fff}\u{ff00}-\u{ffef}][^<>\n]*>").unwrap())
        .is_match(s)
}

fn is_angle_tag(s: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^</?[A-Za-z][^<>]*>$").unwrap())
        .is_match(s)
}

pub fn code_problem(masked_orig: &str, masked_tr: &str) -> Option<&'static str> {
    let ign = ja_angle_match(masked_orig);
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
    if kw_lost(masked_orig, masked_tr) {
        Some(ui_msg::CODE_WORD)
    } else {
        None
    }
}

pub fn code_diff(original: &str, translation: &str, status: &str) -> bool {
    let t = translation.trim();
    if t.is_empty() || status == "skipped" || status == "pending" {
        return false;
    }
    let ign = ja_angle_match(original);
    let sig = |x: &str| {
        let mut toks = Vec::new();
        let re = mask_regex();
        let mut pos = 0;
        while let Ok(Some(m)) = re.find_from_pos(x, pos) {
            let s = m.as_str();
            if !(ign && is_angle_tag(s)) {
                toks.push(s.to_string());
            }
            pos = m.end();
            if pos >= x.len() {
                break;
            }
        }
        toks.sort();
        toks.join("\u{0001}")
    };
    sig(original) != sig(t) || kw_lost(&strip_escapes(original), &strip_escapes(t))
}

pub fn strip_escapes(s: &str) -> String {
    replace_esc(s, "")
}

pub fn vis_width(line: &str) -> usize {
    static NVP: OnceLock<Regex> = OnceLock::new();
    static ICON: OnceLock<Regex> = OnceLock::new();
    let nvp = NVP.get_or_init(|| Regex::new(r"^\\[NnVvPp]\[").unwrap());
    let icon = ICON.get_or_init(|| Regex::new(r"^\\[Ii]\[").unwrap());
    let re = esc_regex();
    let mut sub = String::with_capacity(line.len());
    let mut last = 0;
    while let Ok(Some(m)) = re.find_from_pos(line, last) {
        sub.push_str(&line[last..m.start()]);
        let s = m.as_str();
        if nvp.is_match(s) {
            sub.push_str("0000");
        } else if icon.is_match(s) {
            sub.push_str("00");
        }
        last = m.end();
        if last >= line.len() {
            break;
        }
    }
    sub.push_str(&line[last..]);
    sub.chars().map(|c| if (c as u32) >= 0x2e80 { 2 } else { 1 }).sum()
}

pub fn measure_line_px(line: &str, measurer: &dyn TextMeasurer, font: &str, size: f32) -> f64 {
    static NVP: OnceLock<Regex> = OnceLock::new();
    static ICON: OnceLock<Regex> = OnceLock::new();
    let nvp = NVP.get_or_init(|| Regex::new(r"^\\[NnVvPp]\[").unwrap());
    let icon = ICON.get_or_init(|| Regex::new(r"^\\[Ii]\[").unwrap());
    let re = esc_regex();
    let mut icons = 0usize;
    let mut sub = String::with_capacity(line.len());
    let mut last = 0;
    while let Ok(Some(m)) = re.find_from_pos(line, last) {
        sub.push_str(&line[last..m.start()]);
        let s = m.as_str();
        if icon.is_match(s) {
            icons += 1;
        } else if nvp.is_match(s) {
            sub.push_str("0000");
        }
        last = m.end();
        if last >= line.len() {
            break;
        }
    }
    sub.push_str(&line[last..]);
    let f = if font.trim().is_empty() { "Arial" } else { font.trim() };
    let px = size.max(8.0);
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

pub fn wrap_lines(text: &str, width: f64, measure: &dyn Fn(&str) -> f64) -> Option<Vec<String>> {
    static SPLIT_WS: OnceLock<FancyRegex> = OnceLock::new();
    let trimmed = text.trim_matches('\n');
    let lines: Vec<&str> = trimmed.split('\n').collect();
    if width <= 0.0 || lines.iter().all(|l| measure(l) <= width) {
        return None;
    }
    let joined = lines.join(" ");
    let split_re = SPLIT_WS.get_or_init(|| FancyRegex::new(r"\s+(?![^<>]*>)").unwrap());
    let mut words = Vec::new();
    let mut last = 0;
    while let Ok(Some(m)) = split_re.find_from_pos(&joined, last) {
        let seg = &joined[last..m.start()];
        if !seg.is_empty() {
            words.push(seg);
        }
        last = m.end();
        if last >= joined.len() {
            break;
        }
    }
    if last < joined.len() {
        words.push(&joined[last..]);
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    for w in words {
        let cand = if cur.is_empty() {
            w.to_string()
        } else {
            format!("{cur} {w}")
        };
        if !cur.is_empty() && measure(&cand) > width {
            out.push(cur);
            cur = w.to_string();
        } else {
            cur = cand;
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

fn path_last_key(path_json: &str) -> String {
    serde_json::from_str::<Vec<serde_json::Value>>(path_json)
        .ok()
        .and_then(|arr| arr.last().cloned())
        .map(|v| match v {
            serde_json::Value::String(s) => s,
            other => other.to_string(),
        })
        .unwrap_or_default()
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
    let (px, width, face) = if cfg.wrap_px && measurer.is_some() && (cfg.wrap_box > 0.0 || cfg.wrap_box_face > 0.0) {
        (true, cfg.wrap_box.max(0.0), cfg.wrap_box_face.max(0.0))
    } else {
        (false, cfg.wrap_width as f64, cfg.wrap_face as f64)
    };

    let key = path_last_key(path_json);
    static MSG_KEY: OnceLock<Regex> = OnceLock::new();
    let msg_re = MSG_KEY.get_or_init(|| Regex::new(r"^message\d$").unwrap());

    let (box_w, lines, wrap, page) = if kind == "block" && category == "dialog" {
        (if has_face { face } else { width }, rows, true, true)
    } else if kind == "field" && category != "plugin" && (key == "description" || key == "profile") {
        (width, 2, true, false)
    } else if kind == "field" && category != "plugin" && msg_re.is_match(&key) {
        (width, 1, false, false)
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
        let font = cfg.wrap_font.clone();
        let fsize = cfg.wrap_font_size as f32;
        let measure_fn = |l: &str| -> f64 {
            if lim.px {
                measure_line_px(l, measurer.unwrap(), &font, fsize)
            } else {
                vis_width(l) as f64
            }
        };
        let mut lines: Vec<String> = translation
            .trim_matches('\n')
            .split('\n')
            .map(str::to_string)
            .collect();
        if lim.wrap {
            if let Some(w) = wrap_lines(translation, lim.box_w, &measure_fn) {
                lines = w;
            }
        }
        if !lim.page && lines.len() > lim.lines {
            return Some(format!("{} baris (maks {})", lines.len(), lim.lines));
        }
        let w = lines
            .iter()
            .map(|l| measure_fn(l))
            .fold(0.0_f64, f64::max);
        if w > lim.box_w {
            return if lim.px {
                Some(format!("baris {}px (maks {}px)", w.round() as i64, lim.box_w as i64))
            } else {
                Some(format!("baris {} (maks {})", w as i64, lim.box_w as i64))
            };
        }
        return None;
    }

    let max = cut_max_for(category)?;
    let tw = vis_width(translation.replace('\n', " ").trim());
    let ow = vis_width(original.replace('\n', " ").trim());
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
    let ow = vis_width(original.replace('\n', " ").trim());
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
    static PH: OnceLock<Regex> = OnceLock::new();
    static PUNCT: OnceLock<Regex> = OnceLock::new();
    static LETTER: OnceLock<Regex> = OnceLock::new();
    if !PH.get_or_init(|| Regex::new(r"#\{|\$\{|\{\{").unwrap()).is_match(s) {
        return false;
    }
    let no_esc = replace_esc(s, "");
    let rest = PUNCT
        .get_or_init(|| Regex::new(r#"[\s\[\]()<>{}|.,:;!?'"_\-~*/\\]+"#).unwrap())
        .replace_all(&no_esc, "");
    LETTER
        .get_or_init(|| Regex::new(r"\p{L}").unwrap())
        .find_iter(&rest)
        .count()
        <= 1
}

fn kanji_digit(c: char) -> Option<i64> {
    Some(match c {
        '一' => 1, '二' => 2, '两' => 2, '兩' => 2, '三' => 3, '四' => 4, '五' => 5,
        '六' => 6, '七' => 7, '八' => 8, '九' => 9,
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
        _ => match unit.to_lowercase().as_str() {
            "ribu" | "rb" | "k" | "thousand" => 1e3,
            "ratus" => 100.0,
            "juta" | "jt" | "million" => 1e6,
            "miliar" | "billion" => 1e9,
            _ => 1.0,
        },
    }
}

fn replace_kanji_with_re(input: &str, re: &FancyRegex) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last = 0;
    while let Ok(Some(cap)) = re.captures_from_pos(input, last) {
        let m = cap.get(0).unwrap();
        out.push_str(&input[last..m.start()]);
        if let Some(v) = kanji_num(m.as_str()) {
            out.push_str(&v.to_string());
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
    static TOK: OnceLock<Regex> = OnceLock::new();
    static KANJI_UNIT: OnceLock<FancyRegex> = OnceLock::new();
    static KANJI_CTR: OnceLock<FancyRegex> = OnceLock::new();
    static THOUS: OnceLock<FancyRegex> = OnceLock::new();
    static DEC_COMMA: OnceLock<FancyRegex> = OnceLock::new();
    static MAN_COMB: OnceLock<FancyRegex> = OnceLock::new();
    static NUM_RE: OnceLock<FancyRegex> = OnceLock::new();

    let mut t0 = TOK.get_or_init(|| Regex::new(r"⟦\d+⟧").unwrap()).replace_all(x, " ").into_owned();
    t0 = replace_esc(&t0, " ");
    if kanji {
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

    let fullwidth_norm: String = t0
        .chars()
        .map(|c| {
            if ('０'..='９').contains(&c) {
                char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)
            } else {
                c
            }
        })
        .collect();
    let t = safe_fancy_replace_all(
        THOUS.get_or_init(|| FancyRegex::new(r"(\d)[.,](?=\d{3}(?!\d))").unwrap()),
        &fullwidth_norm,
        "$1",
    );
    let t = safe_fancy_replace_all(
        DEC_COMMA.get_or_init(|| FancyRegex::new(r"(\d),(\d{1,2})(?!\d)").unwrap()),
        &t,
        "$1.$2",
    );
    let man_re = MAN_COMB.get_or_init(|| FancyRegex::new(r"(\d+)万(\d{1,4})(?!\d)").unwrap());
    let mut t_man = String::with_capacity(t.len());
    let mut last = 0;
    while let Ok(Some(cap)) = man_re.captures_from_pos(&t, last) {
        let m = cap.get(0).unwrap();
        t_man.push_str(&t[last..m.start()]);
        let a: i64 = cap[1].parse().unwrap_or(0);
        let b: i64 = cap[2].parse().unwrap_or(0);
        t_man.push_str(&(a * 10000 + b).to_string());
        last = m.end();
        if last >= t.len() {
            break;
        }
    }
    t_man.push_str(&t[last..]);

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
        "one" => "1", "two" => "2", "three" => "3", "four" => "4", "five" => "5",
        "six" => "6", "seven" => "7", "eight" => "8", "nine" => "9", "ten" => "10",
        "eleven" => "11", "twelve" => "12", "twenty" => "20", "thirty" => "30",
        "forty" => "40", "fifty" => "50", "hundred" => "100",
        _ => return None,
    })
}

pub fn num_diff(orig: &str, t: &str) -> bool {
    static NUM_WORD_RE: OnceLock<Regex> = OnceLock::new();
    let mut a = num_vals(orig, false);
    let mut b = num_vals(t, false);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let cnt = |arr: &[String], d: &str| arr.iter().filter(|x| x.as_str() == d).count();
    let mut soft = num_vals(orig, true);
    for d in &a {
        if let Some(i) = soft.iter().position(|x| x == d) {
            soft.remove(i);
        }
    }
    for d in &soft {
        if cnt(&b, d) > cnt(&a, d) {
            if let Some(i) = b.iter().position(|x| x == d) {
                b.remove(i);
            }
        }
    }
    let low = orig.to_lowercase();
    for m in NUM_WORD_RE
        .get_or_init(|| {
            Regex::new(r"\b(?:one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|twenty|thirty|forty|fifty|hundred)\b").unwrap()
        })
        .find_iter(&low)
    {
        if let Some(d) = num_word_value(m.as_str()) {
            if cnt(&b, d) > cnt(&a, d) {
                if let Some(i) = b.iter().position(|x| x == d) {
                    b.remove(i);
                }
            }
        }
    }
    a.sort();
    b.sort();
    a != b
}

pub fn len_off(t: &str, orig: &str) -> bool {
    static TOK: OnceLock<Regex> = OnceLock::new();
    static WS: OnceLock<Regex> = OnceLock::new();
    let tok = TOK.get_or_init(|| Regex::new(r"⟦\d+⟧").unwrap());
    let ws = WS.get_or_init(|| Regex::new(r"\s+").unwrap());
    let strip = |x: &str| {
        let s = tok.replace_all(x, "");
        let s = replace_esc(&s, " ");
        ws.replace_all(&s, " ").trim().to_string()
    };
    let a = strip(orig);
    let b = strip(t);
    let a_len = a.chars().count();
    if is_ja(&a) || a_len < 40 {
        return false;
    }
    let b_len = b.chars().count() as f64;
    let al = a_len as f64;
    b_len < al * 0.3 || b_len > al * 3.5
}
