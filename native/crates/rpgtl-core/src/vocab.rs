use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::glossary::sim_norm;

struct VocabSets {
    id_w: HashSet<&'static str>,
    id_x: HashSet<&'static str>,
    id_ambig: HashSet<&'static str>,
    en_w: HashSet<&'static str>,
    en_skip: HashSet<&'static str>,
    foreign_w: HashSet<&'static str>,
}

fn load_set(raw: &'static str) -> HashSet<&'static str> {
    raw.lines().map(str::trim).filter(|l| !l.is_empty()).collect()
}

fn vocab() -> &'static VocabSets {
    static V: OnceLock<VocabSets> = OnceLock::new();
    V.get_or_init(|| VocabSets {
        id_w: load_set(include_str!("../assets/vocab/id_w.txt")),
        id_x: load_set(include_str!("../assets/vocab/id_x.txt")),
        id_ambig: load_set(include_str!("../assets/vocab/id_ambig.txt")),
        en_w: load_set(include_str!("../assets/vocab/en_w.txt")),
        en_skip: load_set(include_str!("../assets/vocab/en_skip.txt")),
        foreign_w: load_set(include_str!("../assets/vocab/foreign_w.txt")),
    })
}

pub const ESC_PATTERN: &str = concat!(
    r"\\[A-Za-z]{1,12}<[^>\n\u{3000}-\u{9fff}\u{ff00}-\u{ffef}]*>",
    r"|\\[Ff][RrIiBb](?![A-Za-z])",
    r"|\\(?:[A-Za-z]+\[(?:\d+|#[0-9A-Fa-f]{3,8}|[0-9A-Fa-f]{6}|auto)\]|[A-Za-z]|[{}.|!^$<>#\\])",
    r"|</?[A-Za-z][ -;=?-~]{0,40}>",
    r"|\b[A-Za-z_][A-Za-z0-9_]*\((?=[^)\n]{0,240}(?:\[\d+\]|\\[A-Za-z]+\[))(?:[^()\n]+|\([^()\n]*\))*\)",
    r"|\b[sv]\[\d+\]",
    r"|\$game[A-Za-z]+(?:\.[A-Za-z0-9_]+|\[[^\]\n]*\])*",
    r"|%\d",
    r"|#\{[^}\n]*\}",
    r"|\$\{[^}\n]*\}",
    r"|\{\{[^}\n]*\}\}",
    r"|\{\d+\}",
    r"|[¥￥]"
);

pub fn esc_regex() -> &'static FancyRegex {
    static RE: OnceLock<FancyRegex> = OnceLock::new();
    RE.get_or_init(|| FancyRegex::new(ESC_PATTERN).expect("ESC_PATTERN must compile"))
}

pub const ESC_FAST_PATTERN: &str = concat!(
    r"\\[A-Za-z]{1,12}<[^>\n\u{3000}-\u{9fff}\u{ff00}-\u{ffef}]*>",
    r"|\\(?:[A-Za-z]+\[(?:\d+|#[0-9A-Fa-f]{3,8}|[0-9A-Fa-f]{6}|auto)\]|[A-Za-z]|[{}.|!^$<>#\\])",
    r"|</?[A-Za-z][ -;=?-~]{0,40}>",
    r"|\b[sv]\[\d+\]",
    r"|\$game[A-Za-z]+(?:\.[A-Za-z0-9_]+|\[[^\]\n]*\])*",
    r"|%\d",
    r"|#\{[^}\n]*\}",
    r"|\$\{[^}\n]*\}",
    r"|\{\{[^}\n]*\}\}",
    r"|\{\d+\}",
    r"|[¥￥]"
);

fn esc_fast_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(ESC_FAST_PATTERN).expect("ESC_FAST_PATTERN must compile"))
}

#[inline]
pub fn may_have_esc(s: &str) -> bool {
    s.bytes()
        .any(|b| matches!(b, b'\\' | b'<' | b'%' | b'{' | b'$' | b'['))
        || s.contains(['¥', '￥'])
}

#[inline]
pub fn needs_fancy_esc(s: &str) -> bool {
    (s.contains('(') && (s.contains('[') || s.contains('\\')))
        || s.contains("\\f")
        || s.contains("\\F")
}

pub fn safe_fancy_replace_all(re: &FancyRegex, s: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last = 0usize;
    let has_cap_ref = replacement.contains('$');
    while last <= s.len() {
        let matched = if has_cap_ref {
            re.captures_from_pos(s, last).ok().flatten().map(|caps| {
                let m = caps.get(0).unwrap();
                let mut rep = String::with_capacity(replacement.len());
                let mut chars = replacement.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '$' {
                        if let Some(&d) = chars.peek() {
                            if d.is_ascii_digit() {
                                chars.next();
                                let idx = (d as u8 - b'0') as usize;
                                if let Some(g) = caps.get(idx) {
                                    rep.push_str(g.as_str());
                                }
                                continue;
                            }
                        }
                    }
                    rep.push(c);
                }
                (m.start(), m.end(), rep)
            })
        } else {
            re.find_from_pos(s, last)
                .ok()
                .flatten()
                .map(|m| (m.start(), m.end(), replacement.to_string()))
        };
        let Some((start, end, rep)) = matched else {
            break;
        };
        out.push_str(&s[last..start]);
        out.push_str(&rep);
        if end == start {
            if let Some(ch) = s[end..].chars().next() {
                let next = end + ch.len_utf8();
                out.push_str(&s[end..next]);
                last = next;
            } else {
                last = s.len();
                break;
            }
        } else {
            last = end;
        }
        if last >= s.len() {
            break;
        }
    }
    out.push_str(&s[last..]);
    out
}

pub fn replace_esc(s: &str, replacement: &str) -> String {
    if !may_have_esc(s) {
        return s.to_string();
    }
    if !needs_fancy_esc(s) {
        return esc_fast_regex().replace_all(s, replacement).into_owned();
    }
    safe_fancy_replace_all(esc_regex(), s, replacement)
}

pub fn is_ja(s: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[\u{3040}-\u{30ff}\u{3400}-\u{9fff}]").unwrap())
        .is_match(s)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LangInfo {
    pub lang: Option<String>,
    pub mixed: bool,
    pub sure: bool,
    pub id: f64,
    pub en: f64,
}

pub fn lang_info(t: &str) -> LangInfo {
    static JA_RE: OnceLock<Regex> = OnceLock::new();
    static WORD_RE: OnceLock<Regex> = OnceLock::new();
    static ID_SUF: OnceLock<Regex> = OnceLock::new();
    static EN_SUF: OnceLock<Regex> = OnceLock::new();

    let ja_count = JA_RE
        .get_or_init(|| Regex::new(r"[\u{3040}-\u{30ff}\u{3400}-\u{9fff}]").unwrap())
        .find_iter(t)
        .count();
    let raw: Vec<&str> = WORD_RE
        .get_or_init(|| Regex::new(r"[A-Za-z']+").unwrap())
        .find_iter(t)
        .map(|m| m.as_str())
        .collect();
    let lat = raw.len();
    if ja_count > 0 {
        return LangInfo {
            lang: Some("ja".to_string()),
            mixed: lat > 0,
            sure: true,
            id: 0.0,
            en: 0.0,
        };
    }
    if raw.is_empty() {
        return LangInfo {
            lang: None,
            mixed: false,
            sure: false,
            id: 0.0,
            en: 0.0,
        };
    }

    let v = vocab();
    let id_suf = ID_SUF.get_or_init(|| {
        Regex::new(r"^(?:ber|ter|meng|peng|mem|pem)[a-z]{4,}$|^(?:ke|per|pen|peng)[a-z]{3,}an$|^[a-z]{3,}(?:kan|nya|lah|kah)$").unwrap()
    });
    let en_suf = EN_SUF.get_or_init(|| {
        Regex::new(r"^[a-z]{3,}(?:tion|ment|ness|ous|ful|ly|ed)$").unwrap()
    });

    let mut id_score = 0.0_f64;
    let mut en_score = 0.0_f64;
    for r in raw {
        let x = r.to_lowercase();
        let xs = x.as_str();
        if (v.id_w.contains(xs) || v.id_x.contains(xs))
            && !(v.id_ambig.contains(xs) && r != xs)
        {
            id_score += 1.0;
        } else if id_suf.is_match(xs) {
            id_score += 0.5;
        }
        if v.en_w.contains(xs) {
            en_score += 1.0;
        } else if en_suf.is_match(xs) {
            en_score += 0.4;
        }
    }

    let lang = if id_score > en_score { "id" } else { "en" };
    let sure = (id_score - en_score).abs() >= 1.5 || (lat >= 4 && id_score != en_score);
    LangInfo {
        lang: Some(lang.to_string()),
        mixed: false,
        sure,
        id: id_score,
        en: en_score,
    }
}

pub fn detect_lang(t: &str) -> Option<&'static str> {
    match lang_info(t).lang.as_deref() {
        Some("ja") => Some("ja"),
        Some("en") => Some("en"),
        Some("id") => Some("id"),
        _ => None,
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LangSkipGroup {
    pub n: u32,
    pub samples: Vec<String>,
}

pub type LangSkipStats = HashMap<String, LangSkipGroup>;

pub fn lang_allowed(original: &str, src: &str, stats: Option<&mut LangSkipStats>) -> bool {
    if src != "en" {
        return true;
    }
    let stripped = replace_esc(original, "");
    let t = stripped.trim();
    let r = lang_info(t);
    let why = match r.lang.as_deref() {
        Some("ja") => {
            if r.mixed {
                Some("mix")
            } else {
                Some("ja")
            }
        }
        Some("id") => Some("id"),
        _ => None,
    };
    let Some(why) = why else {
        return true;
    };
    if let Some(st) = stats {
        let g = st.entry(why.to_string()).or_default();
        g.n += 1;
        if g.samples.len() < 3 {
            let norm = t.split_whitespace().collect::<Vec<_>>().join(" ");
            g.samples.push(norm.chars().take(40).collect());
        }
    }
    false
}

pub fn en_has(word: &str) -> bool {
    let k = word;
    let en = &vocab().en_w;
    if en.contains(k) {
        return true;
    }
    if k.len() < 5 {
        return false;
    }
    let ok = |r: &str| r.len() >= 3 && en.contains(r);
    let un = |r: &str| {
        if ok(r) {
            return true;
        }
        let bs = r.as_bytes();
        r.len() > 3 && bs[bs.len() - 1] == bs[bs.len() - 2] && ok(&r[..r.len() - 1])
    };
    if let Some(s) = k.strip_suffix("'s") {
        return en_has(s);
    }
    if let Some(s) = k.strip_suffix("ies") {
        let mut cand = s.to_string();
        cand.push('y');
        if ok(&cand) {
            return true;
        }
    }
    if let Some(s) = k.strip_suffix("ing") {
        let mut cand = s.to_string();
        cand.push('e');
        if un(s) || ok(&cand) {
            return true;
        }
    }
    if let Some(s) = k.strip_suffix("ed") {
        let e_stem = &k[..k.len() - 1];
        if un(s) || ok(e_stem) {
            return true;
        }
    }
    if let Some(s) = k.strip_suffix("es") {
        let e_stem = &k[..k.len() - 1];
        if un(s) || ok(e_stem) {
            return true;
        }
    }
    if let Some(s) = k.strip_suffix('s') {
        if un(s) {
            return true;
        }
    }
    if let Some(s) = k.strip_suffix("ly") {
        if ok(s) {
            return true;
        }
    }
    if let Some(s) = k.strip_suffix("est") {
        let e_stem = &k[..k.len() - 2];
        if un(s) || ok(e_stem) {
            return true;
        }
    }
    if let Some(s) = k.strip_suffix("er") {
        let e_stem = &k[..k.len() - 1];
        if un(s) || ok(e_stem) {
            return true;
        }
    }
    false
}

pub fn english_words(t: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let v = vocab();
    let cleaned = replace_esc(t, " ");
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for m in RE.get_or_init(|| Regex::new(r"[A-Za-z']+").unwrap()).find_iter(&cleaned) {
        let k = m.as_str().to_lowercase();
        let k = k.trim_matches('\'');
        if k.len() >= 3
            && !v.id_w.contains(k)
            && !v.id_x.contains(k)
            && !v.en_skip.contains(k)
            && en_has(k)
            && seen.insert(k.to_string())
        {
            out.push(k.to_string());
        }
    }
    out
}

pub fn english_left(t: &str, tgt: &str, orig: &str) -> Vec<String> {
    if tgt == "en" {
        return Vec::new();
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let mut names = HashSet::new();
    for cap in RE
        .get_or_init(|| Regex::new(r"([.!?…“”(\u{201c}\u{201d}]\s*|^\s*)?([A-Z][A-Za-z']+)").unwrap())
        .captures_iter(orig)
    {
        if cap.get(1).is_none() {
            names.insert(cap[2].to_lowercase());
        }
    }
    let ws: Vec<String> = english_words(t)
        .into_iter()
        .filter(|k| !names.contains(k))
        .collect();
    if ws.len() >= 2 || (ws.len() == 1 && ws[0].len() >= 4) {
        ws
    } else {
        Vec::new()
    }
}

pub fn garbled(t: &str, orig: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:^|\s)_[A-Za-z]{2,}|\b[A-Z]{5,}\b").unwrap())
        .find_iter(t)
        .map(|m| m.as_str().trim().to_string())
        .filter(|x| !orig.contains(x.as_str()))
        .collect()
}

pub fn stray(t: &str) -> bool {
    static STRIP: OnceLock<Regex> = OnceLock::new();
    static OTHER: OnceLock<Regex> = OnceLock::new();
    let cleaned = STRIP
        .get_or_init(|| Regex::new(r"[\u{30fb}\u{30fc}\u{30a0}\u{309b}\u{309c}]").unwrap())
        .replace_all(t, "");
    is_ja(&cleaned)
        || OTHER
            .get_or_init(|| Regex::new(r"[\u{0400}-\u{04FF}\u{0600}-\u{06FF}\u{AC00}-\u{D7AF}]").unwrap())
            .is_match(t)
}

fn kana_base(c: char) -> Option<&'static str> {
    Some(match c {
        'あ' => "a", 'い' => "i", 'う' => "u", 'え' => "e", 'お' => "o",
        'か' => "ka", 'き' => "ki", 'く' => "ku", 'け' => "ke", 'こ' => "ko",
        'さ' => "sa", 'し' => "shi", 'す' => "su", 'せ' => "se", 'そ' => "so",
        'た' => "ta", 'ち' => "chi", 'つ' => "tsu", 'て' => "te", 'と' => "to",
        'な' => "na", 'に' => "ni", 'ぬ' => "nu", 'ね' => "ne", 'の' => "no",
        'は' => "ha", 'ひ' => "hi", 'ふ' => "fu", 'へ' => "he", 'ほ' => "ho",
        'ま' => "ma", 'み' => "mi", 'む' => "mu", 'め' => "me", 'も' => "mo",
        'や' => "ya", 'ゆ' => "yu", 'よ' => "yo",
        'ら' => "ra", 'り' => "ri", 'る' => "ru", 'れ' => "re", 'ろ' => "ro",
        'わ' => "wa", 'を' => "o", 'ん' => "n",
        'が' => "ga", 'ぎ' => "gi", 'ぐ' => "gu", 'げ' => "ge", 'ご' => "go",
        'ざ' => "za", 'じ' => "ji", 'ず' => "zu", 'ぜ' => "ze", 'ぞ' => "zo",
        'だ' => "da", 'ぢ' => "ji", 'づ' => "zu", 'で' => "de", 'ど' => "do",
        'ば' => "ba", 'び' => "bi", 'ぶ' => "bu", 'べ' => "be", 'ぼ' => "bo",
        'ぱ' => "pa", 'ぴ' => "pi", 'ぷ' => "pu", 'ぺ' => "pe", 'ぽ' => "po",
        'ゔ' => "vu", 'ゎ' => "wa", 'ゕ' => "ka", 'ゖ' => "ke",
        'ぁ' => "a", 'ぃ' => "i", 'ぅ' => "u", 'ぇ' => "e", 'ぉ' => "o",
        _ => return None,
    })
}

fn ksv(c: char) -> Option<&'static str> {
    Some(match c {
        'ぁ' => "a", 'ぃ' => "i", 'ぅ' => "u", 'ぇ' => "e", 'ぉ' => "o",
        _ => return None,
    })
}

fn ksy(c: char) -> Option<&'static str> {
    Some(match c {
        'ゃ' => "a", 'ゅ' => "u", 'ょ' => "o",
        _ => return None,
    })
}

fn kana_run(run: &str) -> String {
    let h: Vec<char> = run
        .chars()
        .map(|c| {
            if ('\u{30a1}'..='\u{30f6}').contains(&c) {
                char::from_u32(c as u32 - 0x60).unwrap_or(c)
            } else {
                c
            }
        })
        .collect();
    let mut out = String::new();
    let mut i = 0;
    while i < h.len() {
        let c = h[i];
        if c == 'っ' {
            let next_r = h.get(i + 1).copied().and_then(|n| {
                if "あいうえおん".contains(n) || ksv(n).is_some() {
                    None
                } else {
                    kana_base(n)
                }
            });
            if let Some(r) = next_r {
                let first = r.chars().next().unwrap();
                out.push(if first == 'c' { 't' } else { first });
            } else if !out.is_empty() {
                out.push(if out.ends_with('n') { 'n' } else { 'h' });
            }
        } else if c == 'ー' {
            if let Some(v) = out.chars().rev().find(|ch| "aiueo".contains(*ch)) {
                out.push(v);
            }
        } else if let Some(base) = kana_base(c) {
            let mut r = base.to_string();
            if let Some(&d) = h.get(i + 1) {
                if let Some(y) = ksy(d).filter(|_| r.ends_with('i')) {
                    let st = &r[..r.len() - 1];
                    r = if matches!(st, "sh" | "ch" | "j") {
                        format!("{st}{y}")
                    } else {
                        format!("{st}y{y}")
                    };
                    i += 1;
                } else if let Some(sv) = ksv(d).filter(|_| ksv(c).is_none() && r.len() > 1) {
                    let st = &r[..r.len() - 1];
                    r = format!("{st}{sv}");
                    i += 1;
                } else if let Some(sv) = ksv(d).filter(|_| r == "u") {
                    r = format!("w{sv}");
                    i += 1;
                }
            }
            out.push_str(&r);
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

pub fn fix_kana(t: &str) -> String {
    static KANJI: OnceLock<Regex> = OnceLock::new();
    static KRUN: OnceLock<Regex> = OnceLock::new();
    if KANJI.get_or_init(|| Regex::new(r"[\u{3400}-\u{9fff}]").unwrap()).is_match(t) {
        return t.to_string();
    }
    let krun = KRUN.get_or_init(|| Regex::new(r"[\u{3041}-\u{3096}\u{30a1}-\u{30f6}\u{30fc}]+").unwrap());
    if !krun.is_match(t) {
        return t.to_string();
    }
    let mut sentence = false;
    let r = krun.replace_all(t, |caps: &regex::Captures| {
        let run = &caps[0];
        let char_len = run.chars().count();
        let uniq = run.chars().collect::<HashSet<_>>().len();
        if char_len >= 8 && uniq >= 5 {
            sentence = true;
            run.to_string()
        } else {
            kana_run(run)
        }
    });
    if sentence {
        t.to_string()
    } else {
        r.into_owned()
    }
}

fn name_in_orig(orig: &str, w: &str) -> bool {
    let first = match w.chars().next() {
        Some(c) => c,
        None => return false,
    };
    if first.to_lowercase().to_string() == first.to_string() {
        return false;
    }
    let src = replace_esc(orig, " ");
    let pat = format!(r"(?<!\p{{L}}){}(?!\p{{L}})", regex::escape(w));
    let Ok(re) = FancyRegex::new(&pat) else {
        return false;
    };
    static SUF_RE: OnceLock<Regex> = OnceLock::new();
    let suf_re = SUF_RE.get_or_init(|| Regex::new(r"^[-\u{2019}']\p{L}").unwrap());
    let mut start = 0;
    while let Ok(Some(m)) = re.find_from_pos(&src, start) {
        let before = &src[..m.start()];
        let after = &src[m.end()..];
        let line_start = before.rsplit('\n').next().unwrap_or(before).trim().is_empty();
        let line_end = after.split('\n').next().unwrap_or(after).trim().is_empty();
        if suf_re.is_match(after) {
            return true;
        }
        if line_start && line_end {
            return true;
        }
        let prev = before.trim_end();
        let ends_nl = before.ends_with('\n') || prev.len() < before.len() && before[prev.len()..].contains('\n');
        if !prev.is_empty()
            && !prev.ends_with(['.', '!', '?', '…', '。', '」', '"', '”', ':'])
            && !ends_nl
        {
            return true;
        }
        start = m.end();
        if start >= src.len() {
            break;
        }
    }
    false
}

pub fn foreign_words(t: &str, orig: &str) -> Vec<String> {
    static WORD_RE: OnceLock<Regex> = OnceLock::new();
    static ACCENT_RE: OnceLock<Regex> = OnceLock::new();
    let word_re = WORD_RE.get_or_init(|| Regex::new(r"\p{L}+").unwrap());
    let accent_re = ACCENT_RE.get_or_init(|| Regex::new(r"[àâäçèéêëîïôöùûüÿœæãõñß]").unwrap());
    let v = vocab();

    let t_clean = replace_esc(t, " ");
    let o_clean = replace_esc(orig, " ").to_lowercase();
    let ow: HashSet<&str> = word_re.find_iter(&o_clean).map(|m| m.as_str()).collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for m in word_re.find_iter(&t_clean) {
        let w = m.as_str();
        let k = w.to_lowercase();
        if v.foreign_w.contains(k.as_str()) {
            if !name_in_orig(orig, w) && seen.insert(k.clone()) {
                out.push(k);
            }
        } else if accent_re.is_match(&k) && !ow.contains(k.as_str()) && seen.insert(k.clone()) {
            out.push(k);
        }
    }
    out
}

pub fn left_untranslated(original: &str, translation: &str, tgt: &str) -> bool {
    if translation.trim().is_empty() {
        return false;
    }
    if sim_norm_preserve_case(translation) == sim_norm_preserve_case(original) {
        let stripped = replace_esc(translation, "");
        let li = lang_info(stripped.trim());
        return li.lang.as_deref() == Some("ja")
            || (li.sure && li.lang.as_deref().is_some_and(|l| l != tgt));
    }
    let _ = sim_norm;
    false
}

fn sim_norm_preserve_case(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
