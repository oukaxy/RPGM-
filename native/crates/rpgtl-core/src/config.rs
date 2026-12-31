use serde::{Deserialize, Serialize};

pub const PAGE_SIZE: u32 = 50;
pub const LINE_WARN: usize = 48;
pub const BACKUP_VERSION: u32 = 1;
pub const CUT_RATIO: f64 = 1.5;

pub const DEFAULT_STYLE: &str = "Indonesia santai ala dialog game atau subtitle anime (aku/kamu, nggak). Karakter formal (bangsawan, pelayan, narator, sistem) boleh baku. Ikuti register sumber: bila kasar, vulgar, atau mesum, terjemahkan setara; jangan dihaluskan, disensor, atau dikomentari. Teks UI ringkas dan netral.";

pub const BACKUP_KEYS: &[&str] = &["glossary", "style", "charNotes", "pluginAllow"];

pub fn cut_max_for(category: &str) -> Option<usize> {
    let key = if category == "label" || category.ends_with("-label") {
        "label"
    } else {
        category
    };
    match key {
        "label" => Some(20),
        "system" => Some(20),
        "actorname" => Some(16),
        "speaker" => Some(20),
        "choice" => Some(36),
        "map" => Some(30),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectConfig {
    pub glossary: String,
    pub char_notes: String,
    pub style: String,
    pub plugin_allow: String,
    pub wrap_width: u32,
    pub wrap_face: u32,
    pub wrap_rows: u32,
    pub wrap_px: bool,
    pub wrap_font: String,
    pub wrap_font_size: f64,
    pub wrap_box: f64,
    pub wrap_box_face: f64,
    pub msg_wrap: String,
    pub label_max: bool,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            glossary: String::new(),
            char_notes: String::new(),
            style: DEFAULT_STYLE.to_string(),
            plugin_allow: String::new(),
            wrap_width: 48,
            wrap_face: 38,
            wrap_rows: 4,
            wrap_px: false,
            wrap_font: "Arial".to_string(),
            wrap_font_size: 28.0,
            wrap_box: 780.0,
            wrap_box_face: 612.0,
            msg_wrap: "tag".to_string(),
            label_max: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct GlobalConfig {
    pub base_url: String,
    pub model: String,
    pub temperature: f64,
    pub max_tokens: u32,
    pub batch_size: u32,
    pub max_chars: u32,
    pub concurrency: u32,
    pub delay: u64,
    pub price_in: f64,
    pub price_out: f64,
    pub fast: bool,
    pub timeout: u64,
    pub extra_body: String,
    pub auto: bool,
    pub fix_rounds: u32,
    pub defaults: ProjectConfig,
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            base_url: "https://openrouter.ai/api/v1".to_string(),
            model: "google/gemini-2.5-flash".to_string(),
            temperature: 0.3,
            max_tokens: 0,
            batch_size: 30,
            max_chars: 4000,
            concurrency: 4,
            delay: 100,
            price_in: 0.0,
            price_out: 0.0,
            fast: false,
            timeout: 120,
            extra_body: String::new(),
            auto: true,
            fix_rounds: 1,
            defaults: ProjectConfig::default(),
        }
    }
}

/// Effective wrapping config: disables manual line wrap when message plugins are active.
pub fn eff_cfg(msg_plugins: &[String], project_cfg: &ProjectConfig) -> ProjectConfig {
    let mut cfg = project_cfg.clone();
    if !msg_plugins.is_empty() {
        cfg.wrap_width = 0;
        cfg.wrap_face = 0;
        cfg.wrap_box = 0.0;
        cfg.wrap_box_face = 0.0;
    }
    cfg
}

/// Borrow `project_cfg` directly when no message plugins override wrapping, avoiding full clones.
pub fn eff_cfg_cow<'a>(
    msg_plugins: &[String],
    project_cfg: &'a ProjectConfig,
) -> std::borrow::Cow<'a, ProjectConfig> {
    if msg_plugins.is_empty() {
        std::borrow::Cow::Borrowed(project_cfg)
    } else {
        let mut cfg = project_cfg.clone();
        cfg.wrap_width = 0;
        cfg.wrap_face = 0;
        cfg.wrap_box = 0.0;
        cfg.wrap_box_face = 0.0;
        std::borrow::Cow::Owned(cfg)
    }
}

pub mod ui_msg {
    pub const CODE_ADDED: &str = "Model menulis kode game sendiri yang tidak ada di sumber";
    pub const CODE_WORD: &str = "Kata kunci kode hilang atau ikut diterjemahkan";
    pub const EMPTY_TR: &str = "Terjemahan kosong";
    pub const TOKEN_BAD: &str = "Token kode ⟦n⟧ hilang, berubah, atau berlebih";
    pub const STRAY: &str = "Hasil masih bercampur huruf Jepang/asing, bukan bahasa target";
    pub const ENG: &str = "Hasil masih bercampur kata Inggris atau serpihan aneh, bukan bahasa target penuh";
    pub const NUM: &str = "Angka di hasil tidak sama dengan teks asli";
    pub const LEN: &str = "Panjang hasil tidak wajar dibanding teks asli (mungkin terjemahan baris lain)";
    pub const BAD_JSON: &str = "Balasan model bukan JSON yang valid atau tidak lengkap";
    pub const NO_KEY: &str = "API key belum diisi di Pengaturan";
    pub const URL_BAD: &str = "Base URL harus memakai https:// (kecuali localhost/127.0.0.1)";
    pub const KEY_BAD: &str = "API key ditolak oleh provider";
    pub const CREDIT: &str = "Kredit/saldo provider habis";
    pub const TIMEOUT: &str = "Permintaan melebihi batas waktu";
    pub const NET: &str = "Gagal terhubung ke provider";
    pub const TOO_LONG: &str = "Jawaban model terpotong karena batas token";
    pub const BAD_RESP: &str = "Format respons provider tidak sesuai";
    pub const TOO_MANY: &str = "Terlalu banyak batch gagal berturut-turut; proses dihentikan";
    pub const MARK: &str = "Ditandai untuk diterjemah ulang";
    pub const ZIP_BAD: &str = "File ZIP tidak valid atau rusak";
    pub const ZIP_METHOD: &str = "Metode kompresi ZIP tidak didukung";
    pub const RGSS_BAD: &str = "Arsip Game.rgss3a tidak valid atau rusak";
    pub const NO_DATA: &str = "Tidak ditemukan file data RPG Maker (MV/MZ/VX Ace)";
    pub const BACKUP_BAD: &str = "File cadangan tidak valid atau rusak";
    pub const BACKUP_NEW: &str = "Versi file cadangan lebih baru dari versi aplikasi ini";
}
