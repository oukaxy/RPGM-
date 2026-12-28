pub mod backup;
pub mod config;
pub mod diff_guard;
pub mod error;
pub mod extract;
pub mod glossary;
pub mod llm;
pub mod marshal;
pub mod patch;
pub mod plugins;
pub mod rgss3a;
pub mod storage;
pub mod text;
pub mod translate;
pub mod vocab;
pub mod zip_io;

uniffi::setup_scaffolding!();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VocabCounts {
    pub id_w: usize,
    pub id_x: usize,
    pub id_ambig: usize,
    pub en_w: usize,
    pub en_skip: usize,
    pub foreign_w: usize,
}

pub fn vocab_asset_counts() -> VocabCounts {
    let count = |raw: &str| raw.lines().filter(|l| !l.trim().is_empty()).count();
    VocabCounts {
        id_w: count(include_str!("../assets/vocab/id_w.txt")),
        id_x: count(include_str!("../assets/vocab/id_x.txt")),
        id_ambig: count(include_str!("../assets/vocab/id_ambig.txt")),
        en_w: count(include_str!("../assets/vocab/en_w.txt")),
        en_skip: count(include_str!("../assets/vocab/en_skip.txt")),
        foreign_w: count(include_str!("../assets/vocab/foreign_w.txt")),
    }
}
