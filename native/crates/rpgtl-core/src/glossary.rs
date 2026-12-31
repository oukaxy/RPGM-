use std::borrow::Cow;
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
    out.sort_by_cached_key(|(a, _)| std::cmp::Reverse(a.chars().count()));
    out
}

#[inline]
fn to_lower_cow(s: &str) -> Cow<'_, str> {
    if s.bytes().all(|b| !b.is_ascii_uppercase() && b.is_ascii()) {
        Cow::Borrowed(s)
    } else {
        Cow::Owned(s.to_lowercase())
    }
}

/// Pre-lowercased glossary matcher avoiding O(G) lowercase allocations per lookup.
#[derive(Debug, Clone, Default)]
pub struct GlossaryMatcher {
    entries: Vec<(String, String, String, String)>, // (orig_a, orig_b, low_a, low_b)
    exact_map: HashMap<String, usize>,
}

impl GlossaryMatcher {
    pub fn new(gl: &[(String, String)]) -> Self {
        let mut entries = Vec::with_capacity(gl.len());
        let mut exact_map = HashMap::with_capacity(gl.len());
        for (a, b) in gl {
            let low_a = a.to_lowercase();
            let low_b = b.to_lowercase();
            let idx = entries.len();
            exact_map.entry(low_a.clone()).or_insert(idx);
            entries.push((a.clone(), b.clone(), low_a, low_b));
        }
        Self { entries, exact_map }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn exact_match(&self, text: &str) -> Option<&str> {
        let trimmed = text.trim();
        if trimmed.is_empty() || self.exact_map.is_empty() {
            return None;
        }
        let low = to_lower_cow(trimmed);
        self.exact_map
            .get(low.as_ref())
            .map(|&idx| self.entries[idx].1.as_str())
    }

    pub fn terms_for(&self, text: &str) -> Vec<(String, String)> {
        if self.entries.is_empty() {
            return Vec::new();
        }
        let low = to_lower_cow(text);
        let ls = low.as_ref();
        let mut out = Vec::new();
        for (a, b, low_a, _) in &self.entries {
            if ls.contains(low_a.as_str()) {
                out.push((a.clone(), b.clone()));
            }
        }
        out
    }

    pub fn gloss_missing_count(&self, original: &str, translation: &str) -> usize {
        if self.entries.is_empty() {
            return 0;
        }
        let orig_low = to_lower_cow(original);
        let tr_low = to_lower_cow(translation);
        let os = orig_low.as_ref();
        let ts = tr_low.as_ref();
        let mut missing = 0usize;
        for (_, _, low_a, low_b) in &self.entries {
            if os.contains(low_a.as_str()) && !ts.contains(low_b.as_str()) {
                missing += 1;
            }
        }
        missing
    }

    pub fn gloss_missing(&self, original: &str, translation: &str) -> Vec<(String, String)> {
        if self.entries.is_empty() {
            return Vec::new();
        }
        let orig_low = to_lower_cow(original);
        let tr_low = to_lower_cow(translation);
        let os = orig_low.as_ref();
        let ts = tr_low.as_ref();
        let mut out = Vec::new();
        for (a, b, low_a, low_b) in &self.entries {
            if os.contains(low_a.as_str()) && !ts.contains(low_b.as_str()) {
                out.push((a.clone(), b.clone()));
            }
        }
        out
    }
}

pub fn terms_for(gl: &[(String, String)], text: &str) -> Vec<(String, String)> {
    if gl.is_empty() {
        return Vec::new();
    }
    let low = to_lower_cow(text);
    let ls = low.as_ref();
    gl.iter()
        .filter(|(a, _)| {
            let al = to_lower_cow(a);
            ls.contains(al.as_ref())
        })
        .cloned()
        .collect()
}

pub fn sim_norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = true;
    let mut prev_digit = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            prev_digit = false;
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else if ch.is_ascii_digit() {
            prev_ws = false;
            if !prev_digit {
                out.push('#');
                prev_digit = true;
            }
        } else {
            prev_ws = false;
            prev_digit = false;
            if ch.is_ascii() {
                out.push(ch.to_ascii_lowercase());
            } else {
                for lc in ch.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

pub fn gloss_missing(
    gl: &[(String, String)],
    original: &str,
    translation: &str,
) -> Vec<(String, String)> {
    if gl.is_empty() {
        return Vec::new();
    }
    let orig_low = to_lower_cow(original);
    let tr_low = to_lower_cow(translation);
    let os = orig_low.as_ref();
    let ts = tr_low.as_ref();
    gl.iter()
        .filter(|(a, b)| {
            let al = to_lower_cow(a);
            if !os.contains(al.as_ref()) {
                return false;
            }
            let bl = to_lower_cow(b);
            !ts.contains(bl.as_ref())
        })
        .cloned()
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
    if speaker.is_empty() || notes.is_empty() {
        return Vec::new();
    }
    notes
        .iter()
        .filter(|(n, _)| speaker.contains(n.as_str()))
        .cloned()
        .collect()
}

pub struct BigramProfile {
    norm: String,
    len: usize,
    counts: HashMap<(char, char), usize>,
}

fn fill_bigrams(s: &str, out: &mut HashMap<(char, char), usize>) -> usize {
    out.clear();
    let mut chars = s.chars();
    let Some(mut prev) = chars.next() else {
        return 0;
    };
    let mut len = 1usize;
    for ch in chars {
        *out.entry((prev, ch)).or_insert(0) += 1;
        prev = ch;
        len += 1;
    }
    len
}

fn norm_into(s: &str, out: &mut String) {
    out.clear();
    let mut first = true;
    for part in s.split_whitespace() {
        if !first {
            out.push(' ');
        }
        out.push_str(part);
        first = false;
    }
}

impl BigramProfile {
    pub fn new(s: &str) -> Self {
        let mut norm = String::with_capacity(s.len());
        norm_into(s, &mut norm);
        let mut counts = HashMap::new();
        let len = fill_bigrams(&norm, &mut counts);
        Self { norm, len, counts }
    }

    pub fn similarity_to(
        &self,
        other: &str,
        scratch_norm: &mut String,
        scratch_map: &mut HashMap<(char, char), usize>,
    ) -> f64 {
        norm_into(other, scratch_norm);
        if self.norm == *scratch_norm {
            return 1.0;
        }
        let lb = fill_bigrams(scratch_norm, scratch_map);
        if self.len < 2 || lb < 2 {
            return 0.0;
        }
        let (small, large) = if self.counts.len() <= scratch_map.len() {
            (&self.counts, &*scratch_map)
        } else {
            (&*scratch_map, &self.counts)
        };
        let mut hit = 0usize;
        for (g, n) in small {
            if let Some(m) = large.get(g) {
                hit += (*n).min(*m);
            }
        }
        (2 * hit) as f64 / (self.len + lb - 2) as f64
    }
}

pub fn similarity(a: &str, b: &str) -> f64 {
    let mut na = String::with_capacity(a.len());
    let mut nb = String::with_capacity(b.len());
    norm_into(a, &mut na);
    norm_into(b, &mut nb);
    if na == nb {
        return 1.0;
    }
    let mut ba = HashMap::new();
    let mut bb = HashMap::new();
    let la = fill_bigrams(&na, &mut ba);
    let lb = fill_bigrams(&nb, &mut bb);
    if la < 2 || lb < 2 {
        return 0.0;
    }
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
