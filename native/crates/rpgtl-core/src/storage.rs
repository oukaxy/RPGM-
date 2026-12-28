use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::config::{ui_msg, eff_cfg, GlobalConfig, ProjectConfig, PAGE_SIZE};
use crate::error::RpgtlError;
use crate::extract::{
    extract_file_with_stats, normalize_data_path, scan_gaps, scan_scripts, ExtractOptions,
    GapGroup, ScriptsDiag,
};
use crate::glossary::{parse_glossary, similarity, terms_for};
use crate::marshal::marshal_to_view;
use crate::plugins::{detect_message_plugins, norm_plugins_path, parse_allow, parse_plugins_js, PluginAllow};
use crate::rgss3a::{parse_rgss3a, read_rgss3a_entry};
use crate::text::{
    code_diff, cut_risk, has_long_line, key_only, len_off, mask_regex, mask_text, num_diff,
    TextMeasurer,
};
use crate::vocab::{english_left, foreign_words, garbled, left_untranslated, stray, LangSkipStats};
use crate::zip_io::{sanitize_zip_path, ZipStreamReader};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn sha256_hex(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    hex::encode(h.finalize())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMeta {
    pub id: String,
    pub engine: String,
    pub src: String,
    pub tgt: String,
    #[serde(default)]
    pub scripts_diag: Option<ScriptsDiag>,
    #[serde(default)]
    pub gaps: Vec<(String, GapGroup)>,
    #[serde(default)]
    pub lang_skip: LangSkipStats,
    #[serde(default)]
    pub msg_plugins: Vec<String>,
    #[serde(default)]
    pub plugins_seen: bool,
    #[serde(default)]
    pub allow: PluginAllow,
    #[serde(default)]
    pub param_note: String,
    #[serde(default)]
    pub cat_v: u32,
    #[serde(default)]
    pub files: usize,
    #[serde(default)]
    pub broken: Vec<String>,
    #[serde(default)]
    pub counts: HashMap<String, usize>,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub key_skipped: u32,
    #[serde(default)]
    pub lang_file: bool,
    #[serde(default)]
    pub bom: HashMap<String, bool>,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub id: String,
    pub engine: String,
    pub src: String,
    pub tgt: String,
    pub total: usize,
    pub done: usize,
    pub error: usize,
    pub skipped: usize,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryRecord {
    pub id: i64,
    pub project_id: String,
    pub file: String,
    pub category: String,
    pub status: String,
    pub hash: String,
    pub original: String,
    pub translation: String,
    pub speaker: String,
    pub error: String,
    pub reviewed: bool,
    pub check_later: bool,
    pub payload_json: String,
}

impl EntryRecord {
    pub fn payload(&self) -> Value {
        serde_json::from_str(&self.payload_json).unwrap_or_else(|_| json!({}))
    }
    pub fn path(&self) -> String {
        self.payload().get("path").and_then(Value::as_str).unwrap_or("[]").to_string()
    }
    pub fn kind(&self) -> String {
        self.payload().get("kind").and_then(Value::as_str).unwrap_or("field").to_string()
    }
    pub fn meta(&self) -> Value {
        self.payload().get("meta").cloned().unwrap_or_else(|| json!({}))
    }
    pub fn has_face(&self) -> bool {
        self.meta().get("face").and_then(Value::as_bool).unwrap_or(false)
    }
    pub fn source(&self) -> String {
        self.payload().get("source").and_then(Value::as_str).unwrap_or("ja").to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    Loose,
    Exact,
    Regex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewIssueFilter {
    All,
    CodeDiff,
    CutRisk,
    LongLine,
    Foreign,
    Stray,
    EnglishLeft,
    LeftUntranslated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeighborDirection {
    Prev,
    Next,
    NextError,
}

#[derive(Debug, Clone)]
pub struct EntryFilter {
    pub project_id: String,
    pub status: Option<String>,
    pub category: Option<String>,
    pub search: String,
    pub search_mode: SearchMode,
    pub issue: ReviewIssueFilter,
}

impl Default for EntryFilter {
    fn default() -> Self {
        Self {
            project_id: String::new(),
            status: None,
            category: None,
            search: String::new(),
            search_mode: SearchMode::Loose,
            issue: ReviewIssueFilter::All,
        }
    }
}

#[derive(Debug, Clone)]
pub struct EntrySummary {
    pub id: i64,
    pub file: String,
    pub category: String,
    pub status: String,
    pub original: String,
    pub translation: String,
    pub speaker: String,
    pub error: String,
    pub reviewed: bool,
    pub check_later: bool,
    pub code_diff: bool,
    pub long_line: bool,
    pub cut_risk: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EntryPage {
    pub items: Vec<EntrySummary>,
    pub total: u64,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Debug, Clone)]
pub struct SimilarRef {
    pub id: i64,
    pub original: String,
    pub translation: String,
    pub score: f64,
}

#[derive(Debug, Clone)]
pub struct EntryDetail {
    pub id: i64,
    pub file: String,
    pub path: String,
    pub kind: String,
    pub category: String,
    pub status: String,
    pub original: String,
    pub translation: String,
    pub speaker: String,
    pub error: String,
    pub reviewed: bool,
    pub check_later: bool,
    pub code_diff: bool,
    pub long_line: bool,
    pub cut_risk: Option<String>,
    pub context_before: Vec<(String, String)>,
    pub glossary_hits: Vec<(String, String)>,
    pub similar_refs: Vec<SimilarRef>,
}

#[derive(Debug, Clone)]
pub struct SameOriginalCount {
    pub count: u64,
    pub edited_count: u64,
}

#[derive(Debug, Clone)]
pub struct FilterActionPreview {
    pub total: u64,
    pub edited_count: u64,
    pub est_tokens_in: u64,
    pub est_tokens_out: u64,
}

#[derive(Debug, Clone)]
pub struct BulkReplaceResult {
    pub updated: u64,
    pub skipped_escapes: u64,
}

#[derive(Debug, Clone)]
pub struct StorageStats {
    pub db_bytes: u64,
    pub cache_count: u64,
    pub cache_bytes: u64,
    pub project_count: u64,
    pub entry_count: u64,
}

#[derive(Clone)]
pub struct Storage {
    pub(crate) conn: Arc<Mutex<Connection>>,
    pub db_path: PathBuf,
    pub cache_dir: PathBuf,
}

impl Storage {
    pub fn open(db_path: &Path, cache_dir: &Path) -> Result<Self, RpgtlError> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::create_dir_all(cache_dir)?;
        let conn = Connection::open(db_path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -16000;
             CREATE TABLE IF NOT EXISTS projects (
                 id TEXT PRIMARY KEY,
                 meta_json TEXT NOT NULL,
                 project_config_json TEXT NOT NULL,
                 updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS entries (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 project_id TEXT NOT NULL,
                 file TEXT NOT NULL,
                 category TEXT NOT NULL,
                 status TEXT NOT NULL,
                 hash TEXT NOT NULL,
                 original TEXT NOT NULL,
                 translation TEXT NOT NULL DEFAULT '',
                 speaker TEXT NOT NULL DEFAULT '',
                 error TEXT NOT NULL DEFAULT '',
                 reviewed INTEGER NOT NULL DEFAULT 0,
                 check_later INTEGER NOT NULL DEFAULT 0,
                 payload_json TEXT NOT NULL,
                 FOREIGN KEY(project_id) REFERENCES projects(id) ON DELETE CASCADE
             );
             CREATE INDEX IF NOT EXISTS idx_entries_proj_id ON entries(project_id, id);
             CREATE INDEX IF NOT EXISTS idx_entries_proj_file ON entries(project_id, file);
             CREATE INDEX IF NOT EXISTS idx_entries_proj_status ON entries(project_id, status);
             CREATE INDEX IF NOT EXISTS idx_entries_proj_cat ON entries(project_id, category);
             CREATE INDEX IF NOT EXISTS idx_entries_proj_orig_sp ON entries(project_id, original, speaker);
             CREATE INDEX IF NOT EXISTS idx_entries_hash ON entries(hash);
             CREATE TABLE IF NOT EXISTS orig_files (
                 project_id TEXT NOT NULL,
                 path TEXT NOT NULL,
                 text TEXT NOT NULL,
                 PRIMARY KEY(project_id, path),
                 FOREIGN KEY(project_id) REFERENCES projects(id) ON DELETE CASCADE
             );
             CREATE TABLE IF NOT EXISTS cache (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL,
                 updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS settings (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );",
        )?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: db_path.to_path_buf(),
            cache_dir: cache_dir.to_path_buf(),
        })
    }

    pub fn load_global_config(&self) -> Result<GlobalConfig, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let raw: Option<String> = conn
            .query_row("SELECT value FROM settings WHERE key='config_json'", [], |r| r.get(0))
            .optional()?;
        match raw {
            Some(s) => Ok(serde_json::from_str(&s)?),
            None => Ok(GlobalConfig::default()),
        }
    }

    pub fn save_global_config(&self, cfg: &GlobalConfig) -> Result<(), RpgtlError> {
        let s = serde_json::to_string(cfg)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO settings(key, value) VALUES('config_json', ?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![s],
        )?;
        Ok(())
    }

    pub fn load_project_config(&self, project_id: &str) -> Result<ProjectConfig, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let raw: String = conn.query_row(
            "SELECT project_config_json FROM projects WHERE id=?1",
            params![project_id],
            |r| r.get(0),
        )?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn save_project_config(&self, project_id: &str, cfg: &ProjectConfig) -> Result<(), RpgtlError> {
        let s = serde_json::to_string(cfg)?;
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE projects SET project_config_json=?1, updated_at=?2 WHERE id=?3",
            params![s, now_ms(), project_id],
        )?;
        if n == 0 {
            return Err(RpgtlError::InvalidInput(format!("Proyek tidak ditemukan: {project_id}")));
        }
        Ok(())
    }

    pub fn set_current_project(&self, project_id: &str) -> Result<(), RpgtlError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO settings(key, value) VALUES('current_project', ?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![project_id],
        )?;
        Ok(())
    }

    pub fn current_project_id(&self) -> Result<Option<String>, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row("SELECT value FROM settings WHERE key='current_project'", [], |r| r.get(0))
            .optional()?)
    }

    pub fn get_project(&self, id: &str) -> Result<ProjectMeta, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let raw: String = conn
            .query_row("SELECT meta_json FROM projects WHERE id=?1", params![id], |r| r.get(0))
            .optional()?
            .ok_or_else(|| RpgtlError::InvalidInput(format!("Proyek tidak ditemukan: {id}")))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn set_project_target(&self, project_id: &str, tgt: &str) -> Result<(), RpgtlError> {
        if tgt != "id" && tgt != "en" {
            return Err(RpgtlError::InvalidInput("Bahasa target harus 'id' atau 'en'".to_string()));
        }
        let mut meta = self.get_project(project_id)?;
        meta.tgt = tgt.to_string();
        meta.updated_at = now_ms();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE projects SET meta_json=?1, updated_at=?2 WHERE id=?3",
            params![serde_json::to_string(&meta)?, meta.updated_at, project_id],
        )?;
        Ok(())
    }

    pub fn list_projects(&self) -> Result<Vec<ProjectSummary>, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT p.id, p.meta_json, p.updated_at,
                SUM(CASE WHEN e.status IN ('done','edited') THEN 1 ELSE 0 END),
                SUM(CASE WHEN e.status = 'error' THEN 1 ELSE 0 END),
                SUM(CASE WHEN e.status = 'skipped' THEN 1 ELSE 0 END),
                COUNT(e.id)
             FROM projects p LEFT JOIN entries e ON e.project_id = p.id
             GROUP BY p.id ORDER BY p.updated_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let meta_s: String = r.get(1)?;
            let meta: ProjectMeta = serde_json::from_str(&meta_s).unwrap_or(ProjectMeta {
                id: r.get(0)?,
                engine: "MV".to_string(),
                src: "ja".to_string(),
                tgt: "id".to_string(),
                scripts_diag: None,
                gaps: vec![],
                lang_skip: HashMap::new(),
                msg_plugins: vec![],
                plugins_seen: false,
                allow: PluginAllow::default(),
                param_note: String::new(),
                cat_v: 2,
                files: 0,
                broken: vec![],
                counts: HashMap::new(),
                total: 0,
                key_skipped: 0,
                lang_file: false,
                bom: HashMap::new(),
                updated_at: r.get(2)?,
            });
            Ok(ProjectSummary {
                id: r.get(0)?,
                engine: meta.engine,
                src: meta.src,
                tgt: meta.tgt,
                total: r.get::<_, i64>(6)? as usize,
                done: r.get::<_, Option<i64>>(3)?.unwrap_or(0) as usize,
                error: r.get::<_, Option<i64>>(4)?.unwrap_or(0) as usize,
                skipped: r.get::<_, Option<i64>>(5)?.unwrap_or(0) as usize,
                updated_at: r.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn delete_project(&self, id: &str) -> Result<(), RpgtlError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM projects WHERE id=?1", params![id])?;
        let cur: Option<String> = conn
            .query_row("SELECT value FROM settings WHERE key='current_project'", [], |r| r.get(0))
            .optional()?;
        if cur.as_deref() == Some(id) {
            conn.execute("DELETE FROM settings WHERE key='current_project'", [])?;
        }
        Ok(())
    }

    pub fn begin_import(&self, src: &str, allow_text: &str) -> ImportSession {
        let id = format!("p{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let allow = parse_allow(allow_text);
        let default_cfg = self.load_global_config().map(|g| g.defaults).unwrap_or_default();
        let mut pcfg = default_cfg;
        if !allow_text.trim().is_empty() {
            pcfg.plugin_allow = allow_text.to_string();
        }
        ImportSession {
            storage: self.clone(),
            id,
            src: src.to_string(),
            allow,
            pcfg,
            engine_hint: None,
            sys_json: None,
            plugins_raw: None,
            plugins_path: None,
            scripts_diag: None,
            gaps: HashMap::new(),
            lang_skip: HashMap::new(),
            key_skipped: 0,
            counts: HashMap::new(),
            broken: Vec::new(),
            lang_file: false,
            bom: HashMap::new(),
            files_count: 0,
            total_entries: 0,
            initialized: false,
        }
    }

    pub fn begin_import_lang(&self, src: &str) -> ImportSession {
        let mut sess = self.begin_import(src, "");
        sess.lang_file = true;
        sess.engine_hint = Some("File bahasa".to_string());
        sess
    }

    pub fn entries_for_project(&self, project_id: &str) -> Result<Vec<EntryRecord>, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json
             FROM entries WHERE project_id=?1 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![project_id], row_to_entry)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn todo_entries_for_project(
        &self,
        project_id: &str,
        cats: Option<&[String]>,
    ) -> Result<Vec<EntryRecord>, RpgtlError> {
        if let Some(c) = cats {
            if c.is_empty() {
                return Ok(Vec::new());
            }
        }
        let mut args = vec![SqlValue::Text(project_id.to_string())];
        let mut sql = String::from(
            "SELECT id, project_id, file, category, status, '', original, '', '', '', 0, 0, payload_json
             FROM entries
             WHERE project_id = ? AND status IN ('pending','error','translating')",
        );
        if let Some(c) = cats {
            let placeholders = vec!["?"; c.len()].join(",");
            sql.push_str(&format!(" AND category IN ({placeholders})"));
            for cat in c {
                args.push(SqlValue::Text(cat.clone()));
            }
        }
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(args.iter()), row_to_entry)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn has_index(&self, name: &str) -> Result<bool, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let hit: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type='index' AND name=?1 LIMIT 1",
                params![name],
                |r| r.get(0),
            )
            .optional()?;
        Ok(hit.is_some())
    }

    pub fn count_project_entries(&self, project_id: &str) -> Result<(u64, u64), RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let (total, done): (i64, Option<i64>) = conn.query_row(
            "SELECT COUNT(*), SUM(CASE WHEN status IN ('done','edited') THEN 1 ELSE 0 END)
             FROM entries WHERE project_id=?1",
            params![project_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((total as u64, done.unwrap_or(0) as u64))
    }

    pub fn get_entry_by_id(&self, project_id: &str, entry_id: i64) -> Result<Option<EntryRecord>, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT id, project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json
                 FROM entries WHERE project_id=?1 AND id=?2",
                params![project_id, entry_id],
                row_to_entry,
            )
            .optional()?)
    }

    pub fn entries_by_ids(&self, project_id: &str, ids: &[i64]) -> Result<Vec<EntryRecord>, RpgtlError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json
             FROM entries WHERE project_id=?1 AND id=?2",
        )?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(e) = stmt.query_row(params![project_id, id], row_to_entry).optional()? {
                out.push(e);
            }
        }
        Ok(out)
    }

    pub fn orig_files_for_project(&self, project_id: &str) -> Result<Vec<(String, String)>, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT path, text FROM orig_files WHERE project_id=?1 ORDER BY path ASC")?;
        let rows = stmt.query_map(params![project_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn category_stats(&self, project_id: &str) -> Result<Vec<(String, usize, usize)>, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT category,
                    SUM(CASE WHEN status != 'skipped' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN status IN ('done','edited') THEN 1 ELSE 0 END)
             FROM entries WHERE project_id=?1 GROUP BY category ORDER BY category ASC",
        )?;
        let rows = stmt.query_map(params![project_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)? as usize,
                r.get::<_, i64>(2)? as usize,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    fn build_search_matcher(filter: &EntryFilter) -> Result<Option<SearchMatcher>, RpgtlError> {
        let q = filter.search.trim();
        if q.is_empty() {
            return Ok(None);
        }
        Ok(Some(match filter.search_mode {
            SearchMode::Loose => SearchMatcher::Loose(q.to_lowercase()),
            SearchMode::Exact => SearchMatcher::Exact(q.to_string()),
            SearchMode::Regex => {
                let re = Regex::new(q).map_err(|e| RpgtlError::InvalidRegex(e.to_string()))?;
                SearchMatcher::Regex(re)
            }
        }))
    }

    fn entry_matches(
        e: &EntryRecord,
        filter: &EntryFilter,
        matcher: Option<&SearchMatcher>,
        tgt: &str,
        ecfg: &ProjectConfig,
        measurer: Option<&dyn TextMeasurer>,
    ) -> bool {
        if let Some(st) = filter.status.as_deref() {
            match st {
                "all" | "" => {}
                "unchecked" => {
                    if !((e.status == "done" || e.status == "edited") && !e.reviewed) {
                        return false;
                    }
                }
                "check_later" => {
                    if !e.check_later {
                        return false;
                    }
                }
                other => {
                    if e.status != other {
                        return false;
                    }
                }
            }
        }
        if let Some(cat) = filter.category.as_deref() {
            if !cat.is_empty() && cat != "all" && e.category != cat {
                return false;
            }
        }
        if let Some(m) = matcher {
            let hit = match m {
                SearchMatcher::Loose(q) => {
                    e.original.to_lowercase().contains(q)
                        || e.translation.to_lowercase().contains(q)
                        || e.speaker.to_lowercase().contains(q)
                        || e.file.to_lowercase().contains(q)
                }
                SearchMatcher::Exact(q) => {
                    e.original.contains(q) || e.translation.contains(q) || e.speaker.contains(q)
                }
                SearchMatcher::Regex(re) => {
                    re.is_match(&e.original) || re.is_match(&e.translation) || re.is_match(&e.speaker)
                }
            };
            if !hit {
                return false;
            }
        }
        match filter.issue {
            ReviewIssueFilter::All => true,
            ReviewIssueFilter::CodeDiff => code_diff(&e.original, &e.translation, &e.status),
            ReviewIssueFilter::CutRisk => cut_risk(
                &e.kind(),
                &e.category,
                &e.path(),
                e.has_face(),
                &e.original,
                &e.translation,
                &e.status,
                ecfg,
                measurer,
            )
            .is_some(),
            ReviewIssueFilter::LongLine => !e.translation.is_empty() && has_long_line(&e.translation),
            ReviewIssueFilter::Foreign => !e.translation.is_empty() && !foreign_words(&e.translation, &e.original).is_empty(),
            ReviewIssueFilter::Stray => !e.translation.is_empty() && stray(&e.translation),
            ReviewIssueFilter::EnglishLeft => !e.translation.is_empty() && !english_left(&e.translation, tgt, &e.original).is_empty(),
            ReviewIssueFilter::LeftUntranslated => left_untranslated(&e.original, &e.translation, tgt),
        }
    }

    fn build_entry_where(filter: &EntryFilter) -> (String, Vec<SqlValue>) {
        let mut clauses = vec!["project_id = ?"];
        let mut args = vec![SqlValue::Text(filter.project_id.clone())];
        if let Some(st) = filter.status.as_deref() {
            match st {
                "all" | "" => {}
                "unchecked" => {
                    clauses.push("status IN ('done','edited') AND reviewed = 0");
                }
                "check_later" => {
                    clauses.push("check_later = 1");
                }
                other => {
                    clauses.push("status = ?");
                    args.push(SqlValue::Text(other.to_string()));
                }
            }
        }
        if let Some(cat) = filter.category.as_deref() {
            if !cat.is_empty() && cat != "all" {
                clauses.push("category = ?");
                args.push(SqlValue::Text(cat.to_string()));
            }
        }
        (clauses.join(" AND "), args)
    }

    pub fn query_entries_page(
        &self,
        filter: &EntryFilter,
        page: u32,
        measurer: Option<&dyn TextMeasurer>,
    ) -> Result<EntryPage, RpgtlError> {
        let matcher = Self::build_search_matcher(filter)?;
        let meta = self.get_project(&filter.project_id)?;
        let pcfg = self.load_project_config(&filter.project_id)?;
        let ecfg = eff_cfg(&meta.msg_plugins, &pcfg);
        let skip = (page as u64) * (PAGE_SIZE as u64);
        let (where_sql, args) = Self::build_entry_where(filter);
        let simple_sql = matcher.is_none() && matches!(filter.issue, ReviewIssueFilter::All);

        let conn = self.conn.lock().unwrap();
        if simple_sql {
            let count_sql = format!("SELECT COUNT(*) FROM entries WHERE {where_sql}");
            let total = conn.query_row(&count_sql, params_from_iter(args.iter()), |r| {
                r.get::<_, i64>(0)
            })? as u64;
            let page_sql = format!(
                "SELECT id, project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json
                 FROM entries WHERE {where_sql} ORDER BY id ASC LIMIT ? OFFSET ?"
            );
            let mut page_args = args;
            page_args.push(SqlValue::Integer(PAGE_SIZE as i64));
            page_args.push(SqlValue::Integer(skip as i64));
            let mut stmt = conn.prepare(&page_sql)?;
            let mut rows = stmt.query(params_from_iter(page_args.iter()))?;
            let mut items = Vec::with_capacity(PAGE_SIZE as usize);
            while let Some(row) = rows.next()? {
                let e = row_to_entry(row)?;
                let cr = cut_risk(
                    &e.kind(),
                    &e.category,
                    &e.path(),
                    e.has_face(),
                    &e.original,
                    &e.translation,
                    &e.status,
                    &ecfg,
                    measurer,
                );
                items.push(EntrySummary {
                    id: e.id,
                    file: e.file.clone(),
                    category: e.category.clone(),
                    status: e.status.clone(),
                    code_diff: code_diff(&e.original, &e.translation, &e.status),
                    long_line: !e.translation.is_empty() && has_long_line(&e.translation),
                    cut_risk: cr,
                    original: e.original,
                    translation: e.translation,
                    speaker: e.speaker,
                    error: e.error,
                    reviewed: e.reviewed,
                    check_later: e.check_later,
                });
            }
            return Ok(EntryPage {
                items,
                total,
                page,
                page_size: PAGE_SIZE,
            });
        }

        let sql = format!(
            "SELECT id, project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json
             FROM entries WHERE {where_sql} ORDER BY id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(args.iter()))?;
        let mut total = 0u64;
        let mut items = Vec::with_capacity(PAGE_SIZE as usize);
        while let Some(row) = rows.next()? {
            let e = row_to_entry(row)?;
            if Self::entry_matches(&e, filter, matcher.as_ref(), &meta.tgt, &ecfg, measurer) {
                if total >= skip && items.len() < PAGE_SIZE as usize {
                    let cr = cut_risk(
                        &e.kind(),
                        &e.category,
                        &e.path(),
                        e.has_face(),
                        &e.original,
                        &e.translation,
                        &e.status,
                        &ecfg,
                        measurer,
                    );
                    items.push(EntrySummary {
                        id: e.id,
                        file: e.file.clone(),
                        category: e.category.clone(),
                        status: e.status.clone(),
                        code_diff: code_diff(&e.original, &e.translation, &e.status),
                        long_line: !e.translation.is_empty() && has_long_line(&e.translation),
                        cut_risk: cr,
                        original: e.original,
                        translation: e.translation,
                        speaker: e.speaker,
                        error: e.error,
                        reviewed: e.reviewed,
                        check_later: e.check_later,
                    });
                }
                total += 1;
            }
        }
        Ok(EntryPage {
            items,
            total,
            page,
            page_size: PAGE_SIZE,
        })
    }

    pub fn collect_filtered_ids(
        &self,
        filter: &EntryFilter,
        measurer: Option<&dyn TextMeasurer>,
    ) -> Result<Vec<i64>, RpgtlError> {
        let matcher = Self::build_search_matcher(filter)?;
        let (where_sql, args) = Self::build_entry_where(filter);
        let simple_sql = matcher.is_none() && matches!(filter.issue, ReviewIssueFilter::All);
        if simple_sql {
            let conn = self.conn.lock().unwrap();
            let sql = format!("SELECT id FROM entries WHERE {where_sql} ORDER BY id ASC");
            let mut stmt = conn.prepare(&sql)?;
            let mut rows = stmt.query(params_from_iter(args.iter()))?;
            let mut ids = Vec::new();
            while let Some(row) = rows.next()? {
                ids.push(row.get(0)?);
            }
            return Ok(ids);
        }

        let meta = self.get_project(&filter.project_id)?;
        let pcfg = self.load_project_config(&filter.project_id)?;
        let ecfg = eff_cfg(&meta.msg_plugins, &pcfg);
        let conn = self.conn.lock().unwrap();
        let sql = format!(
            "SELECT id, project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json
             FROM entries WHERE {where_sql} ORDER BY id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(args.iter()))?;
        let mut ids = Vec::new();
        while let Some(row) = rows.next()? {
            let e = row_to_entry(row)?;
            if Self::entry_matches(&e, filter, matcher.as_ref(), &meta.tgt, &ecfg, measurer) {
                ids.push(e.id);
            }
        }
        Ok(ids)
    }

    pub fn get_neighbor_entry_id(
        &self,
        filter: &EntryFilter,
        current_entry_id: i64,
        dir: NeighborDirection,
        measurer: Option<&dyn TextMeasurer>,
    ) -> Result<Option<i64>, RpgtlError> {
        let matcher = Self::build_search_matcher(filter)?;
        let (where_sql, args) = Self::build_entry_where(filter);
        let simple_sql = matcher.is_none() && matches!(filter.issue, ReviewIssueFilter::All);
        if simple_sql {
            let conn = self.conn.lock().unwrap();
            let exists_sql = format!("SELECT 1 FROM entries WHERE {where_sql} AND id = ? LIMIT 1");
            let mut exists_args = args.clone();
            exists_args.push(SqlValue::Integer(current_entry_id));
            let exists: Option<i64> = conn
                .query_row(&exists_sql, params_from_iter(exists_args.iter()), |r| r.get(0))
                .optional()?;
            if exists.is_none() {
                return Ok(None);
            }
            let neighbor_sql = match dir {
                NeighborDirection::Prev => {
                    format!("SELECT id FROM entries WHERE {where_sql} AND id < ? ORDER BY id DESC LIMIT 1")
                }
                NeighborDirection::Next => {
                    format!("SELECT id FROM entries WHERE {where_sql} AND id > ? ORDER BY id ASC LIMIT 1")
                }
                NeighborDirection::NextError => {
                    format!("SELECT id FROM entries WHERE {where_sql} AND id > ? AND status = 'error' ORDER BY id ASC LIMIT 1")
                }
            };
            let mut q_args = args;
            q_args.push(SqlValue::Integer(current_entry_id));
            let hit = conn
                .query_row(&neighbor_sql, params_from_iter(q_args.iter()), |r| r.get(0))
                .optional()?;
            return Ok(hit);
        }

        let meta = self.get_project(&filter.project_id)?;
        let pcfg = self.load_project_config(&filter.project_id)?;
        let ecfg = eff_cfg(&meta.msg_plugins, &pcfg);
        let conn = self.conn.lock().unwrap();
        let sql = format!(
            "SELECT id, project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json
             FROM entries WHERE {where_sql} ORDER BY id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(args.iter()))?;
        let mut prev_id = None;
        let mut seen_current = false;
        while let Some(row) = rows.next()? {
            let e = row_to_entry(row)?;
            if !Self::entry_matches(&e, filter, matcher.as_ref(), &meta.tgt, &ecfg, measurer) {
                continue;
            }
            match dir {
                NeighborDirection::Prev => {
                    if e.id == current_entry_id {
                        return Ok(prev_id);
                    }
                    prev_id = Some(e.id);
                }
                NeighborDirection::Next => {
                    if seen_current {
                        return Ok(Some(e.id));
                    }
                    if e.id == current_entry_id {
                        seen_current = true;
                    }
                }
                NeighborDirection::NextError => {
                    if seen_current && e.status == "error" {
                        return Ok(Some(e.id));
                    }
                    if e.id == current_entry_id {
                        seen_current = true;
                    }
                }
            }
        }
        Ok(None)
    }

    pub fn preview_filtered_action(
        &self,
        filter: &EntryFilter,
        measurer: Option<&dyn TextMeasurer>,
    ) -> Result<FilterActionPreview, RpgtlError> {
        let matcher = Self::build_search_matcher(filter)?;
        let meta = self.get_project(&filter.project_id)?;
        let pcfg = self.load_project_config(&filter.project_id)?;
        let gcfg = self.load_global_config().unwrap_or_default();
        let ecfg = eff_cfg(&meta.msg_plugins, &pcfg);
        let (where_sql, args) = Self::build_entry_where(filter);
        let sql = format!(
            "SELECT id, project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json
             FROM entries WHERE {where_sql} ORDER BY id ASC"
        );
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(args.iter()))?;
        let mut seen: HashSet<String> = HashSet::new();
        let mut total = 0u64;
        let mut edited = 0u64;
        let mut chars = 0usize;
        let mut ja = 0usize;
        while let Some(row) = rows.next()? {
            let e = row_to_entry(row)?;
            if Self::entry_matches(&e, filter, matcher.as_ref(), &meta.tgt, &ecfg, measurer) {
                total += 1;
                if e.status == "edited" {
                    edited += 1;
                }
                if seen.insert(e.original.clone()) {
                    let n = mask_text(&e.original).text.chars().count();
                    chars += n;
                    if meta.src == "ja"
                        || meta.src == "zh"
                        || ((meta.src == "auto" || meta.src == "all") && e.source() == "ja")
                    {
                        ja += n;
                    }
                }
            }
        }
        let items = seen.len();
        let (est_tokens_in, est_tokens_out) = if items == 0 {
            (0, 0)
        } else {
            let batch_size = if gcfg.auto {
                15usize
            } else {
                gcfg.batch_size.max(1) as usize
            };
            let max_chars = if gcfg.auto {
                2500usize
            } else {
                gcfg.max_chars.max(200) as usize
            };
            let batches = ((items + batch_size - 1) / batch_size)
                .max((chars + max_chars - 1) / max_chars);
            let body = ja as f64 + (chars - ja) as f64 * 0.3;
            let in_tok = (body
                + items as f64 * 15.0
                + batches as f64 * (400.0 + (pcfg.style.chars().count() as f64 / 3.5).ceil()))
            .round() as u64;
            let out_tok = (ja as f64 + (chars - ja) as f64 * 0.36 + items as f64 * 5.0).round() as u64;
            (in_tok, out_tok)
        };
        Ok(FilterActionPreview {
            total,
            edited_count: edited,
            est_tokens_in,
            est_tokens_out,
        })
    }

    pub fn get_entry_detail(&self, project_id: &str, entry_id: i64) -> Result<EntryDetail, RpgtlError> {
        let meta = self.get_project(project_id)?;
        let pcfg = self.load_project_config(project_id)?;
        let ecfg = eff_cfg(&meta.msg_plugins, &pcfg);
        let gl = parse_glossary(&pcfg.glossary);

        let conn = self.conn.lock().unwrap();
        let e: EntryRecord = conn.query_row(
            "SELECT id, project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json
             FROM entries WHERE project_id=?1 AND id=?2",
            params![project_id, entry_id],
            row_to_entry,
        )?;

        let mut ctx_stmt = conn.prepare(
            "SELECT original, translation FROM entries WHERE project_id=?1 AND file=?2 AND id<?3 ORDER BY id DESC LIMIT 3",
        )?;
        let mut ctx: Vec<(String, String)> = ctx_stmt
            .query_map(params![project_id, e.file, e.id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        ctx.reverse();

        let glossary_hits = terms_for(&gl, &format!("{}\n{}", e.original, e.speaker));

        // Top similar translated entries: prioritize same file first, filter length in SQLite
        let mut sims = Vec::new();
        let mut push_sims = |sql: &str, p_file: &str| -> Result<(), RpgtlError> {
            let mut sim_stmt = conn.prepare(sql)?;
            let mut sim_rows = sim_stmt.query(params![project_id, e.id, p_file])?;
            while let Some(r) = sim_rows.next()? {
                let sid: i64 = r.get(0)?;
                let orig: String = r.get(1)?;
                let tr: String = r.get(2)?;
                if orig != e.original {
                    let sc = similarity(&e.original, &orig);
                    if sc >= 0.55 {
                        sims.push(SimilarRef {
                            id: sid,
                            original: orig,
                            translation: tr,
                            score: sc,
                        });
                    }
                }
            }
            Ok(())
        };
        push_sims(
            "SELECT id, original, translation FROM entries
             WHERE project_id=?1 AND id!=?2 AND file=?3
               AND status IN ('done','edited') AND translation!=''
               AND LENGTH(original)<=160
             LIMIT 1000",
            &e.file,
        )?;
        push_sims(
            "SELECT id, original, translation FROM entries
             WHERE project_id=?1 AND id!=?2 AND file!=?3
               AND status IN ('done','edited') AND translation!=''
               AND LENGTH(original)<=160
             LIMIT 2000",
            &e.file,
        )?;
        sims.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        sims.truncate(3);

        let cr = cut_risk(
            &e.kind(),
            &e.category,
            &e.path(),
            e.has_face(),
            &e.original,
            &e.translation,
            &e.status,
            &ecfg,
            None,
        );
        Ok(EntryDetail {
            id: e.id,
            file: e.file.clone(),
            path: e.path(),
            kind: e.kind(),
            category: e.category.clone(),
            status: e.status.clone(),
            code_diff: code_diff(&e.original, &e.translation, &e.status),
            long_line: !e.translation.is_empty() && has_long_line(&e.translation),
            cut_risk: cr,
            original: e.original,
            translation: e.translation,
            speaker: e.speaker,
            error: e.error,
            reviewed: e.reviewed,
            check_later: e.check_later,
            context_before: ctx,
            glossary_hits,
            similar_refs: sims,
        })
    }

    pub fn update_entry_manual(
        &self,
        project_id: &str,
        entry_id: i64,
        translation: &str,
        reviewed: bool,
    ) -> Result<(), RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let trimmed = translation.trim();
        let (status, rev) = if trimmed.is_empty() {
            ("pending", 0i64)
        } else {
            ("edited", if reviewed { 1i64 } else { 0i64 })
        };
        conn.execute(
            "UPDATE entries SET translation=?1, status=?2, error='', reviewed=?3 WHERE project_id=?4 AND id=?5",
            params![translation, status, rev, project_id, entry_id],
        )?;
        Ok(())
    }

    pub fn set_entry_translation_status(
        &self,
        entry_id: i64,
        translation: &str,
        status: &str,
        error: &str,
        reviewed: bool,
    ) -> Result<(), RpgtlError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE entries SET translation=?1, status=?2, error=?3, reviewed=?4 WHERE id=?5",
            params![translation, status, error, if reviewed { 1 } else { 0 }, entry_id],
        )?;
        Ok(())
    }

    pub fn update_entries_batch(
        &self,
        updates: &[(i64, String, String, String, bool)],
    ) -> Result<(), RpgtlError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "UPDATE entries SET translation=?1, status=?2, error=?3, reviewed=?4 WHERE id=?5",
            )?;
            for (id, tr, status, err, rev) in updates {
                stmt.execute(params![tr, status, err, if *rev { 1 } else { 0 }, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_entry_flags(
        &self,
        project_id: &str,
        entry_id: i64,
        reviewed: Option<bool>,
        check_later: Option<bool>,
        skipped: Option<bool>,
    ) -> Result<(), RpgtlError> {
        let conn = self.conn.lock().unwrap();
        if let Some(r) = reviewed {
            conn.execute(
                "UPDATE entries SET reviewed=?1 WHERE project_id=?2 AND id=?3",
                params![if r { 1 } else { 0 }, project_id, entry_id],
            )?;
        }
        if let Some(cl) = check_later {
            conn.execute(
                "UPDATE entries SET check_later=?1 WHERE project_id=?2 AND id=?3",
                params![if cl { 1 } else { 0 }, project_id, entry_id],
            )?;
        }
        if let Some(sk) = skipped {
            let cur_tr: String = conn.query_row(
                "SELECT translation FROM entries WHERE project_id=?1 AND id=?2",
                params![project_id, entry_id],
                |r| r.get(0),
            )?;
            let new_status = if sk {
                "skipped"
            } else if !cur_tr.trim().is_empty() {
                "edited"
            } else {
                "pending"
            };
            conn.execute(
                "UPDATE entries SET status=?1 WHERE project_id=?2 AND id=?3",
                params![new_status, project_id, entry_id],
            )?;
        }
        Ok(())
    }

    pub fn count_same_original(
        &self,
        project_id: &str,
        entry_id: i64,
        draft_translation: &str,
    ) -> Result<SameOriginalCount, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let (orig, sp): (String, String) = conn.query_row(
            "SELECT original, speaker FROM entries WHERE project_id=?1 AND id=?2",
            params![project_id, entry_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let (cnt, ed): (i64, i64) = conn.query_row(
            "SELECT COUNT(*), SUM(CASE WHEN status='edited' THEN 1 ELSE 0 END)
             FROM entries
             WHERE project_id=?1 AND id!=?2 AND original=?3 AND speaker=?4
               AND status NOT IN ('skipped','translating') AND translation!=?5",
            params![project_id, entry_id, orig, sp, draft_translation],
            |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0))),
        )?;
        Ok(SameOriginalCount {
            count: cnt as u64,
            edited_count: ed as u64,
        })
    }

    pub fn apply_to_same_original(
        &self,
        project_id: &str,
        entry_id: i64,
        translation: &str,
        reviewed: bool,
    ) -> Result<u64, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let (orig, sp): (String, String) = conn.query_row(
            "SELECT original, speaker FROM entries WHERE project_id=?1 AND id=?2",
            params![project_id, entry_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let n = conn.execute(
            "UPDATE entries SET translation=?1, status='edited', error='', reviewed=?2
             WHERE project_id=?3 AND id!=?4 AND original=?5 AND speaker=?6
               AND status NOT IN ('skipped','translating')",
            params![translation, if reviewed { 1 } else { 0 }, project_id, entry_id, orig, sp],
        )?;
        Ok(n as u64)
    }

    pub fn bulk_replace_respecting_escapes(
        &self,
        filter: &EntryFilter,
        find: &str,
        replace: &str,
        case_sensitive: bool,
        measurer: Option<&dyn TextMeasurer>,
    ) -> Result<BulkReplaceResult, RpgtlError> {
        if find.is_empty() {
            return Err(RpgtlError::InvalidInput("Teks yang dicari tidak boleh kosong".to_string()));
        }
        let re = if case_sensitive {
            Regex::new(&regex::escape(find)).unwrap()
        } else {
            Regex::new(&format!("(?i){}", regex::escape(find))).unwrap()
        };
        let mask_re = mask_regex();
        let mut updated = 0u64;
        let mut skipped_escapes = 0u64;

        let mut apply_replace = |tr: &str| -> Option<String> {
            let mut next = String::with_capacity(tr.len());
            let mut last = 0usize;
            let mut changed = false;
            while let Ok(Some(m)) = mask_re.find_from_pos(tr, last) {
                let seg = &tr[last..m.start()];
                let rseg = re.replace_all(seg, regex::NoExpand(replace));
                if rseg != seg {
                    changed = true;
                }
                next.push_str(&rseg);
                let esc = m.as_str();
                if re.is_match(esc) {
                    skipped_escapes += 1;
                }
                next.push_str(esc);
                last = m.end();
                if last >= tr.len() {
                    break;
                }
            }
            let tail = &tr[last..];
            let rtail = re.replace_all(tail, regex::NoExpand(replace));
            if rtail != tail {
                changed = true;
            }
            next.push_str(&rtail);
            if changed { Some(next) } else { None }
        };

        let matcher = Self::build_search_matcher(filter)?;
        let simple_sql = matcher.is_none() && matches!(filter.issue, ReviewIssueFilter::All);

        if simple_sql {
            let (where_sql, args) = Self::build_entry_where(filter);
            let mut changes: Vec<(i64, String)> = Vec::new();
            let mut conn = self.conn.lock().unwrap();
            {
                let sql = format!(
                    "SELECT id, translation FROM entries WHERE {where_sql} AND translation != '' ORDER BY id ASC"
                );
                let mut stmt = conn.prepare(&sql)?;
                let mut rows = stmt.query(params_from_iter(args.iter()))?;
                while let Some(r) = rows.next()? {
                    let id: i64 = r.get(0)?;
                    let tr: String = r.get(1)?;
                    if let Some(next) = apply_replace(&tr) {
                        changes.push((id, next));
                    }
                }
            }
            if !changes.is_empty() {
                let tx = conn.transaction()?;
                {
                    let mut upd = tx.prepare("UPDATE entries SET translation=?1 WHERE id=?2")?;
                    for (id, next) in changes {
                        upd.execute(params![next, id])?;
                        updated += 1;
                    }
                }
                tx.commit()?;
            }
            return Ok(BulkReplaceResult {
                updated,
                skipped_escapes,
            });
        }

        let ids = self.collect_filtered_ids(filter, measurer)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        {
            let mut sel = tx.prepare("SELECT translation FROM entries WHERE id=?1")?;
            let mut upd = tx.prepare("UPDATE entries SET translation=?1 WHERE id=?2")?;
            for id in ids {
                let tr: String = sel.query_row(params![id], |r| r.get(0))?;
                if tr.is_empty() {
                    continue;
                }
                if let Some(next) = apply_replace(&tr) {
                    upd.execute(params![next, id])?;
                    updated += 1;
                }
            }
        }
        tx.commit()?;
        Ok(BulkReplaceResult {
            updated,
            skipped_escapes,
        })
    }

    pub fn scan_done_entries(&self, project_id: &str) -> Result<u64, RpgtlError> {
        let meta = self.get_project(project_id)?;
        let mut updates = Vec::new();
        {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn.prepare(
                "SELECT id, original, translation FROM entries WHERE project_id=?1 AND status='done'",
            )?;
            let mut rows = stmt.query(params![project_id])?;
            while let Some(r) = rows.next()? {
                let id: i64 = r.get(0)?;
                let orig: String = r.get(1)?;
                let tr: String = r.get(2)?;
                let reason = if stray(&tr) {
                    Some(ui_msg::STRAY.to_string())
                } else {
                    let fw = foreign_words(&tr, &orig);
                    if !fw.is_empty() {
                        let sample = fw.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                        Some(format!("Ada kata bahasa asing (Prancis/Spanyol/Portugis/dll) yang muncul: {sample}"))
                    } else if !english_left(&tr, &meta.tgt, &orig).is_empty() || !garbled(&tr, &orig).is_empty() {
                        Some(ui_msg::ENG.to_string())
                    } else if len_off(&tr, &orig) {
                        Some(ui_msg::LEN.to_string())
                    } else if num_diff(&orig, &tr) {
                        Some(ui_msg::NUM.to_string())
                    } else {
                        None
                    }
                };
                if let Some(msg) = reason {
                    updates.push((id, tr, "error".to_string(), msg, false));
                }
            }
        }
        let n = updates.len() as u64;
        if !updates.is_empty() {
            self.update_entries_batch(&updates)?;
        }
        Ok(n)
    }

    pub fn reset_categories(&self, project_id: &str, cats: &[String]) -> Result<u64, RpgtlError> {
        if cats.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut total = 0u64;
        {
            let mut stmt = tx.prepare(
                "UPDATE entries SET translation='', status='pending', error='', reviewed=0
                 WHERE project_id=?1 AND category=?2 AND status!='pending'",
            )?;
            for c in cats {
                total += stmt.execute(params![project_id, c])? as u64;
            }
        }
        tx.commit()?;
        Ok(total)
    }

    pub fn cache_get_many(&self, keys: &[String]) -> Result<Vec<Option<String>>, RpgtlError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT value FROM cache WHERE key=?1")?;
        let mut out = Vec::with_capacity(keys.len());
        for k in keys {
            let v: Option<String> = stmt.query_row(params![k], |r| r.get(0)).optional()?;
            out.push(v);
        }
        Ok(out)
    }

    pub fn cache_put_many(&self, items: &[(String, String)]) -> Result<(), RpgtlError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let t = now_ms();
        {
            let mut stmt = tx.prepare(
                "INSERT INTO cache(key, value, updated_at) VALUES(?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
            )?;
            for (k, v) in items {
                stmt.execute(params![k, v, t])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn cache_delete_many(&self, keys: &[String]) -> Result<(), RpgtlError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare("DELETE FROM cache WHERE key=?1")?;
            for k in keys {
                stmt.execute(params![k])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn clear_cache(&self) -> Result<(), RpgtlError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM cache", [])?;
        conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    pub fn reset_all(&self) -> Result<(), RpgtlError> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch("DELETE FROM projects; DELETE FROM cache; DELETE FROM settings; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    pub fn storage_stats(&self) -> Result<StorageStats, RpgtlError> {
        let db_bytes = std::fs::metadata(&self.db_path).map(|m| m.len()).unwrap_or(0);
        let conn = self.conn.lock().unwrap();
        let cache_count: i64 = conn.query_row("SELECT COUNT(*) FROM cache", [], |r| r.get(0))?;
        let cache_bytes: i64 = conn.query_row(
            "SELECT COALESCE(SUM(LENGTH(key) + LENGTH(value)), 0) FROM cache",
            [],
            |r| r.get(0),
        )?;
        let project_count: i64 = conn.query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))?;
        let entry_count: i64 = conn.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0))?;
        Ok(StorageStats {
            db_bytes,
            cache_count: cache_count as u64,
            cache_bytes: cache_bytes as u64,
            project_count: project_count as u64,
            entry_count: entry_count as u64,
        })
    }

    pub(crate) fn insert_project_meta_stub(&self, id: &str, pcfg: &ProjectConfig) -> Result<(), RpgtlError> {
        let meta = ProjectMeta {
            id: id.to_string(),
            engine: "MV".to_string(),
            src: "ja".to_string(),
            tgt: "id".to_string(),
            scripts_diag: None,
            gaps: vec![],
            lang_skip: HashMap::new(),
            msg_plugins: vec![],
            plugins_seen: false,
            allow: PluginAllow::default(),
            param_note: String::new(),
            cat_v: 2,
            files: 0,
            broken: vec![],
            counts: HashMap::new(),
            total: 0,
            key_skipped: 0,
            lang_file: false,
            bom: HashMap::new(),
            updated_at: now_ms(),
        };
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO projects(id, meta_json, project_config_json, updated_at) VALUES(?1, ?2, ?3, ?4)",
            params![id, serde_json::to_string(&meta)?, serde_json::to_string(pcfg)?, meta.updated_at],
        )?;
        Ok(())
    }

    pub(crate) fn skip_key_only_for_project(&self, project_id: &str) -> Result<u64, RpgtlError> {
        let mut ids = Vec::new();
        {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn.prepare(
                "SELECT id, original FROM entries WHERE project_id=?1 AND status IN ('pending','error','translating')",
            )?;
            let mut rows = stmt.query(params![project_id])?;
            while let Some(r) = rows.next()? {
                let id: i64 = r.get(0)?;
                let orig: String = r.get(1)?;
                if key_only(&orig) {
                    ids.push(id);
                }
            }
        }
        if ids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare("UPDATE entries SET status='skipped', translation='', error='' WHERE id=?1")?;
            for id in &ids {
                stmt.execute(params![id])?;
            }
        }
        tx.commit()?;
        Ok(ids.len() as u64)
    }
}

enum SearchMatcher {
    Loose(String),
    Exact(String),
    Regex(Regex),
}

fn row_to_entry(r: &rusqlite::Row<'_>) -> rusqlite::Result<EntryRecord> {
    Ok(EntryRecord {
        id: r.get(0)?,
        project_id: r.get(1)?,
        file: r.get(2)?,
        category: r.get(3)?,
        status: r.get(4)?,
        hash: r.get(5)?,
        original: r.get(6)?,
        translation: r.get(7)?,
        speaker: r.get(8)?,
        error: r.get(9)?,
        reviewed: r.get::<_, i64>(10)? != 0,
        check_later: r.get::<_, i64>(11)? != 0,
        payload_json: r.get(12)?,
    })
}

pub struct ImportSession {
    storage: Storage,
    id: String,
    src: String,
    allow: PluginAllow,
    pcfg: ProjectConfig,
    engine_hint: Option<String>,
    sys_json: Option<Value>,
    plugins_raw: Option<String>,
    plugins_path: Option<String>,
    scripts_diag: Option<ScriptsDiag>,
    gaps: HashMap<String, GapGroup>,
    lang_skip: LangSkipStats,
    key_skipped: u32,
    counts: HashMap<String, usize>,
    broken: Vec<String>,
    lang_file: bool,
    bom: HashMap<String, bool>,
    files_count: usize,
    total_entries: usize,
    initialized: bool,
}

impl ImportSession {
    pub fn files_count(&self) -> usize {
        self.files_count
    }

    pub fn total_entries(&self) -> usize {
        self.total_entries
    }

    fn ensure_project_row(&mut self) -> Result<(), RpgtlError> {
        if !self.initialized {
            self.storage.insert_project_meta_stub(&self.id, &self.pcfg)?;
            self.initialized = true;
        }
        Ok(())
    }

    fn ingest_json(&mut self, norm_path: &str, json_val: &Value, raw_text: &str) -> Result<(), RpgtlError> {
        self.ingest_json_ex(norm_path, json_val, raw_text, true)
    }

    fn ingest_json_ex(
        &mut self,
        norm_path: &str,
        json_val: &Value,
        raw_text: &str,
        run_gaps: bool,
    ) -> Result<(), RpgtlError> {
        self.ensure_project_row()?;
        let opts = ExtractOptions {
            src: self.src.clone(),
            allow: Some(self.allow.clone()),
            strict: true,
            skip_keys: true,
        };
        let extracted = extract_file_with_stats(
            norm_path,
            json_val,
            &opts,
            Some(&mut self.lang_skip),
            Some(&mut self.key_skipped),
        );
        let mut covered = HashSet::new();
        for e in &extracted {
            *self.counts.entry(e.category.clone()).or_insert(0) += 1;
            if run_gaps {
                for line in e.original.split('\n') {
                    covered.insert(line.trim().to_string());
                }
                if let Some(sp) = e.meta.get("speaker").and_then(Value::as_str) {
                    covered.insert(sp.trim().to_string());
                }
            }
        }
        if run_gaps && (json_val.is_object() || json_val.is_array()) {
            for (k, g) in scan_gaps(norm_path, json_val, &covered) {
                let entry = self.gaps.entry(k).or_default();
                entry.n += g.n;
                if entry.samples.len() < 2 {
                    let take = 2 - entry.samples.len();
                    entry.samples.extend(g.samples.into_iter().take(take));
                }
            }
        }

        let mut conn = self.storage.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO orig_files(project_id, path, text) VALUES(?1, ?2, ?3)
             ON CONFLICT(project_id, path) DO UPDATE SET text=excluded.text",
            params![self.id, norm_path, raw_text],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO entries(project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json)
                 VALUES(?1, ?2, ?3, 'pending', ?4, ?5, '', ?6, '', 0, 0, ?7)",
            )?;
            for e in &extracted {
                let speaker = e.meta.get("speaker").and_then(Value::as_str).unwrap_or("");
                let payload = json!({
                    "path": e.path,
                    "kind": e.kind,
                    "order": e.order,
                    "lineCount": e.line_count,
                    "meta": e.meta,
                    "source": e.source,
                });
                stmt.execute(params![
                    self.id,
                    e.file,
                    e.category,
                    sha256_hex(&e.original),
                    e.original,
                    speaker,
                    serde_json::to_string(&payload)?,
                ])?;
            }
        }
        tx.commit()?;
        self.files_count += 1;
        self.total_entries += extracted.len();
        Ok(())
    }

    pub fn add_lang_file_bytes(&mut self, file_name: &str, data: &[u8]) -> Result<(), RpgtlError> {
        let base = file_name
            .rsplit(['/', '\\'])
            .find(|s| !s.is_empty())
            .unwrap_or("bahasa.json");
        let safe = base.replace(['/', '\\'], "_");
        let path = format!("languages/{safe}");
        let has_bom = data.starts_with(&[0xEF, 0xBB, 0xBF]);
        let txt = match std::str::from_utf8(data) {
            Ok(s) => s,
            Err(_) => {
                self.broken.push(safe);
                return Ok(());
            }
        };
        let clean = txt.strip_prefix('\u{feff}').unwrap_or(txt);
        match serde_json::from_str::<Value>(clean) {
            Ok(v) if v.is_object() || v.is_array() => {
                if has_bom {
                    self.bom.insert(path.clone(), true);
                }
                self.ingest_json_ex(&path, &v, clean, false)?;
            }
            _ => self.broken.push(safe),
        }
        Ok(())
    }

    pub fn add_file_bytes(&mut self, rel_path: &str, data: &[u8]) -> Result<(), RpgtlError> {
        if self.lang_file {
            return self.add_lang_file_bytes(rel_path, data);
        }
        let fixed = rel_path.replace('\\', "/");
        let low = fixed.to_lowercase();
        if low.ends_with("js/rmmz_core.js") {
            self.engine_hint = Some("MZ".to_string());
            return Ok(());
        }
        if low.ends_with("js/rpg_core.js") {
            self.engine_hint = Some("MV".to_string());
            return Ok(());
        }
        if low.ends_with("js/plugins.js") {
            self.plugins_raw = Some(String::from_utf8_lossy(data).into_owned());
            self.plugins_path = Some(norm_plugins_path(&fixed));
            return Ok(());
        }
        if low.ends_with("data/scripts.rvdata2") {
            self.engine_hint.get_or_insert_with(|| "VX Ace".to_string());
            self.scripts_diag = scan_scripts(data).ok();
            return Ok(());
        }
        let Some(norm) = normalize_data_path(&fixed) else {
            return Ok(());
        };
        if norm.to_lowercase().ends_with(".rvdata2") {
            self.engine_hint = Some("VX Ace".to_string());
            match marshal_to_view(data) {
                Ok(v) => {
                    let txt = serde_json::to_string(&v)?;
                    self.ingest_json(&norm, &v, &txt)?;
                }
                Err(_) => self.broken.push(norm),
            }
        } else {
            let txt = match std::str::from_utf8(data) {
                Ok(s) => s.to_string(),
                Err(_) => {
                    self.broken.push(norm);
                    return Ok(());
                }
            };
            let clean = txt.strip_prefix('\u{feff}').unwrap_or(&txt);
            match serde_json::from_str::<Value>(clean) {
                Ok(v) => {
                    if norm.ends_with("System.json") {
                        self.sys_json = Some(v.clone());
                    }
                    self.ingest_json(&norm, &v, clean)?;
                }
                Err(_) => self.broken.push(norm),
            }
        }
        Ok(())
    }

    pub fn add_rgss3a_file(&mut self, mut file: File) -> Result<(), RpgtlError> {
        let hdr = parse_rgss3a(&mut file)?;
        self.engine_hint = Some("VX Ace".to_string());
        for e in hdr.entries {
            let low = e.name.to_lowercase();
            if low.ends_with("data/scripts.rvdata2") {
                if let Ok(bin) = read_rgss3a_entry(&mut file, &e) {
                    self.scripts_diag = scan_scripts(&bin).ok();
                }
                continue;
            }
            if low.starts_with("data/") && low.ends_with(".rvdata2") && !e.name[5..].contains('/') {
                if let Ok(bin) = read_rgss3a_entry(&mut file, &e) {
                    self.add_file_bytes(&e.name, &bin)?;
                } else {
                    self.broken.push(e.name);
                }
            }
        }
        Ok(())
    }

    pub fn add_zip_file(&mut self, file: File) -> Result<(), RpgtlError> {
        const MAX_JSON_BYTES: usize = 64 * 1024 * 1024;
        let mut zr = ZipStreamReader::open(file)?;
        let names: Vec<String> = zr.entries().iter().map(|e| e.name.clone()).collect();
        for name in names {
            sanitize_zip_path(&name)?;
            let low = name.to_lowercase();
            if low.ends_with(".rgss3a") {
                let tmp = self
                    .storage
                    .cache_dir
                    .join(format!("import-{}.rgss3a", uuid::Uuid::new_v4().simple()));
                let res = (|| -> Result<(), RpgtlError> {
                    zr.extract_entry_to_file(&name, &tmp)?;
                    let f = File::open(&tmp)?;
                    self.add_rgss3a_file(f)
                })();
                let _ = std::fs::remove_file(&tmp);
                res?;
                continue;
            }
            if low.ends_with(".json")
                || low.ends_with(".rvdata2")
                || low.ends_with("js/plugins.js")
                || low.ends_with("js/rmmz_core.js")
                || low.ends_with("js/rpg_core.js")
            {
                let Some(data) = zr.read_entry_bytes_limited(&name, MAX_JSON_BYTES)? else {
                    self.broken.push(name);
                    continue;
                };
                self.add_file_bytes(&name, &data)?;
            }
        }
        Ok(())
    }

    pub fn add_file_reader(&mut self, rel_path: &str, mut reader: impl Read) -> Result<(), RpgtlError> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf)?;
        self.add_file_bytes(rel_path, &buf)
    }

    pub fn finish(mut self) -> Result<ProjectMeta, RpgtlError> {
        if self.files_count == 0 {
            if self.initialized {
                let _ = self.storage.delete_project(&self.id);
            }
            let msg = if self.lang_file {
                "Tidak ada file bahasa JSON yang valid".to_string()
            } else {
                ui_msg::NO_DATA.to_string()
            };
            return Err(RpgtlError::InvalidInput(msg));
        }

        let mut msg_plugins = Vec::new();
        let mut plugins_seen = false;
        let mut param_note = String::new();
        if !self.lang_file {
            if let Some(ref raw) = self.plugins_raw.clone() {
                msg_plugins = detect_message_plugins(raw);
                plugins_seen = true;
                if !self.allow.param.is_empty() || self.allow.auto {
                    if let Some(pj) = parse_plugins_js(raw) {
                        let ppath = self.plugins_path.clone().unwrap_or_else(|| "js/plugins.js".to_string());
                        self.ingest_json(&ppath, &pj.arr, raw)?;
                    } else {
                        param_note = "js/plugins.js tidak bisa dibaca (bukan array JSON murni), parameter plugin dilewati".to_string();
                    }
                }
            } else if !self.allow.param.is_empty() || self.allow.auto {
                param_note = "js/plugins.js tidak ikut dipilih, parameter plugin dilewati".to_string();
            }
        }

        let engine = if self.lang_file {
            "File bahasa".to_string()
        } else {
            self.engine_hint.unwrap_or_else(|| {
                if let Some(ref s) = self.sys_json {
                    if s.get("advanced").is_some() || s.get("itemCategories").is_some() {
                        return "MZ".to_string();
                    }
                }
                "MV".to_string()
            })
        };

        let mut gaps_sorted: Vec<(String, GapGroup)> = self.gaps.into_iter().collect();
        gaps_sorted.sort_by(|a, b| b.1.n.cmp(&a.1.n));
        gaps_sorted.truncate(10);

        let meta = ProjectMeta {
            id: self.id.clone(),
            engine,
            src: self.src,
            tgt: "id".to_string(),
            scripts_diag: self.scripts_diag,
            gaps: gaps_sorted,
            lang_skip: self.lang_skip,
            msg_plugins,
            plugins_seen,
            allow: self.allow,
            param_note,
            cat_v: 2,
            files: self.files_count,
            broken: self.broken,
            counts: self.counts,
            total: self.total_entries,
            key_skipped: self.key_skipped,
            lang_file: self.lang_file,
            bom: self.bom,
            updated_at: now_ms(),
        };

        {
            let conn = self.storage.conn.lock().unwrap();
            conn.execute(
                "UPDATE projects SET meta_json=?1, updated_at=?2 WHERE id=?3",
                params![serde_json::to_string(&meta)?, meta.updated_at, self.id],
            )?;
            conn.execute(
                "INSERT INTO settings(key, value) VALUES('current_project', ?1)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![self.id],
            )?;
        }
        Ok(meta)
    }
}
