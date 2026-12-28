use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;

pub fn parse_glossary(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let Some(i) = t.find('=') else {
            continue;
        };
        if i < 1 {
            continue;
        }
        let a = t[..i].trim();
        let b = t[i + 1..].trim();
        if !a.is_empty() && !b.is_empty() {
            out.push((a.to_string(), b.to_string()));
        }
    }
    out.sort_by(|x, y| y.0.chars().count().cmp(&x.0.chars().count()));
    out
}

pub fn terms_for(gl: &[(String, String)], text: &str) -> Vec<(String, String)> {
    let low = text.to_lowercase();
    gl.iter()
        .filter(|(a, _)| low.contains(&a.to_lowercase()))
        .cloned()
        .collect()
}

pub fn sim_norm(s: &str) -> String {
    static DIGITS: OnceLock<Regex> = OnceLock::new();
    static WS: OnceLock<Regex> = OnceLock::new();
    let low = s.to_lowercase();
    let d = DIGITS.get_or_init(|| Regex::new(r"\d+").unwrap()).replace_all(&low, "#");
    WS.get_or_init(|| Regex::new(r"\s+").unwrap())
        .replace_all(&d, " ")
        .trim()
        .to_string()
}

pub fn gloss_missing(
    gl: &[(String, String)],
    original: &str,
    translation: &str,
) -> Vec<(String, String)> {
    let t = translation.to_lowercase();
    terms_for(gl, original)
        .into_iter()
        .filter(|(_, b)| !t.contains(&b.to_lowercase()))
        .collect()
}

pub fn parse_notes(text: &str) -> Vec<(String, String)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^([^:=#][^:=]*)[:=]\s*(\S.*)$").unwrap());
    let mut out = Vec::new();
    for line in text.split('\n') {
        if let Some(cap) = re.captures(line.trim()) {
            out.push((cap[1].trim().to_string(), cap[2].trim().to_string()));
        }
    }
    out
}

pub fn notes_for(notes: &[(String, String)], speaker: &str) -> Vec<(String, String)> {
    if speaker.is_empty() {
        return Vec::new();
    }
    notes
        .iter()
        .filter(|(n, _)| speaker.contains(n.as_str()))
        .cloned()
        .collect()
}

fn norm_txt(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn bigrams(s: &str) -> HashMap<(char, char), usize> {
    let chars: Vec<char> = s.chars().collect();
    let mut map = HashMap::new();
    for w in chars.windows(2) {
        *map.entry((w[0], w[1])).or_insert(0) += 1;
    }
    map
}

pub fn similarity(a: &str, b: &str) -> f64 {
    let na = norm_txt(a);
    let nb = norm_txt(b);
    if na == nb {
        return 1.0;
    }
    let la = na.chars().count();
    let lb = nb.chars().count();
    if la < 2 || lb < 2 {
        return 0.0;
    }
    let ba = bigrams(&na);
    let bb = bigrams(&nb);
    let (small, large) = if ba.len() <= bb.len() {
        (&ba, &bb)
    } else {
        (&bb, &ba)
    };
    let mut hit = 0usize;
    for (g, n) in small {
        if let Some(m) = large.get(g) {
            hit += (*n).min(*m);
        }
    }
    (2 * hit) as f64 / (la + lb - 2) as f64
}
