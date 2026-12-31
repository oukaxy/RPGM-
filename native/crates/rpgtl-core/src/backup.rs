use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use chrono::Utc;
use rusqlite::{params, Transaction};
use serde::de::{DeserializeSeed, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

use crate::config::{ui_msg, ProjectConfig, BACKUP_VERSION};
use crate::error::RpgtlError;
use crate::storage::{now_ms, sha256_hex, ProjectMeta, Storage};
use crate::zip_io::{create_zip_writer, zip_file_options, ZipStreamReader};

const MAX_MANIFEST_BYTES: usize = 8 * 1024 * 1024;
const MAX_ORIG_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct RestorePreview {
    pub project_id: String,
    pub engine: String,
    pub already_exists: bool,
    pub backup_total: u64,
    pub backup_done: u64,
    pub backup_date: String,
    pub existing_total: u64,
    pub existing_done: u64,
}

#[derive(Debug, Clone)]
pub struct RestoreResult {
    pub project: ProjectMeta,
    pub done: u64,
}

#[derive(Debug, Deserialize, Serialize)]
struct OrigRef {
    file: String,
    path: String,
}

#[derive(Debug, Deserialize)]
struct BackupManifest {
    app: String,
    version: u32,
    date: Option<String>,
    project: Value,
    entries: usize,
    done: Option<usize>,
    #[serde(default)]
    settings: HashMap<String, Value>,
    #[serde(default)]
    orig: Vec<OrigRef>,
}

fn safe_id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn bad_path(p: &str) -> bool {
    if p.is_empty() || p.as_bytes().contains(&0) {
        return true;
    }
    let bytes = p.as_bytes();
    if bytes[0] == b'/' || bytes[0] == b'\\' {
        return true;
    }
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    p.split(['/', '\\']).any(|seg| seg == "..")
}

fn read_and_validate_manifest(
    zip_path: &Path,
) -> Result<(ZipStreamReader<File>, BackupManifest), RpgtlError> {
    let f = File::open(zip_path).map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
    let mut zr =
        ZipStreamReader::open(f).map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
    let mf_bytes = zr
        .read_entry_bytes_limited("manifest.json", MAX_MANIFEST_BYTES)
        .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?
        .ok_or_else(|| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
    let m: BackupManifest = serde_json::from_slice(&mf_bytes)
        .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;

    if m.app != "rpgtl-backup" || !m.project.is_object() {
        return Err(RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()));
    }
    let id = m.project.get("id").and_then(Value::as_str).unwrap_or("");
    if !safe_id_ok(id) {
        return Err(RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()));
    }
    if m.version < 1 {
        return Err(RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()));
    }
    if m.version > BACKUP_VERSION {
        return Err(RpgtlError::Backup(ui_msg::BACKUP_NEW.to_string()));
    }
    Ok((zr, m))
}

#[derive(Serialize)]
struct ExportEntryRow<'a> {
    #[serde(rename = "projectId")]
    project_id: &'a str,
    file: &'a str,
    path: &'a str,
    kind: &'a str,
    category: &'a str,
    original: &'a str,
    translation: &'a str,
    status: &'a str,
    order: i64,
    #[serde(rename = "lineCount")]
    line_count: i64,
    meta: &'a Value,
    source: &'a str,
    error: &'a str,
    reviewed: bool,
    #[serde(rename = "checkLater")]
    check_later: bool,
    hash: &'a str,
}

#[derive(Serialize)]
struct BackupSettings<'a> {
    glossary: &'a str,
    style: &'a str,
    #[serde(rename = "charNotes")]
    char_notes: &'a str,
    #[serde(rename = "pluginAllow")]
    plugin_allow: &'a str,
}

#[derive(Serialize)]
struct BackupManifestOut<'a> {
    app: &'static str,
    version: u32,
    date: String,
    project: &'a ProjectMeta,
    entries: usize,
    done: usize,
    settings: BackupSettings<'a>,
    orig: &'a [OrigRef],
}

/// Stream backup directly into a compressed ZIP without materializing entries JSON or orig buffers.
pub fn build_backup_v1(
    storage: &Storage,
    project_id: &str,
    out_zip: &Path,
) -> Result<(), RpgtlError> {
    let meta = storage.get_project(project_id)?;
    let pcfg = storage.load_project_config(project_id)?;
    let (total_entries, done_entries) = storage.count_project_entries(project_id)?;

    let mut writer = create_zip_writer(out_zip)?;
    let opts = zip_file_options(true);

    // Stream orig/{i}.txt one file at a time.
    let mut orig_refs = Vec::new();
    let orig_paths = storage.orig_file_paths_for_project(project_id)?;
    for (i, path) in orig_paths.into_iter().enumerate() {
        let text = storage.orig_file_text(project_id, &path)?;
        let fname = format!("orig/{i}.txt");
        writer
            .start_file(&fname, opts)
            .map_err(|e| RpgtlError::Zip(e.to_string()))?;
        std::io::Write::write_all(&mut writer, text.as_bytes())?;
        orig_refs.push(OrigRef { file: fname, path });
    }

    let manifest = BackupManifestOut {
        app: "rpgtl-backup",
        version: BACKUP_VERSION,
        date: Utc::now().to_rfc3339(),
        project: &meta,
        entries: total_entries as usize,
        done: done_entries as usize,
        settings: BackupSettings {
            glossary: &pcfg.glossary,
            style: &pcfg.style,
            char_notes: &pcfg.char_notes,
            plugin_allow: &pcfg.plugin_allow,
        },
        orig: &orig_refs,
    };
    writer
        .start_file("manifest.json", opts)
        .map_err(|e| RpgtlError::Zip(e.to_string()))?;
    serde_json::to_writer(&mut writer, &manifest)?;

    // Stream entries.json directly row-by-row from SQLite using a single payload parse per row.
    writer
        .start_file("entries.json", opts)
        .map_err(|e| RpgtlError::Zip(e.to_string()))?;
    std::io::Write::write_all(&mut writer, b"[")?;
    let empty_meta = Value::Object(serde_json::Map::new());
    let mut first = true;
    {
        let conn = storage.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT project_id, file, category, status, hash, original, translation, error, reviewed, check_later, payload_json
             FROM entries WHERE project_id=?1 ORDER BY id ASC",
        )?;
        let mut rows = stmt.query(params![project_id])?;
        while let Some(row) = rows.next()? {
            let pid: String = row.get(0)?;
            let file: String = row.get(1)?;
            let category: String = row.get(2)?;
            let status: String = row.get(3)?;
            let hash: String = row.get(4)?;
            let original: String = row.get(5)?;
            let translation: String = row.get(6)?;
            let error: String = row.get(7)?;
            let reviewed: i64 = row.get(8)?;
            let check_later: i64 = row.get(9)?;
            let payload_json: String = row.get(10)?;
            let payload: Value =
                serde_json::from_str(&payload_json).unwrap_or_else(|_| Value::Object(Default::default()));
            let out_row = ExportEntryRow {
                project_id: &pid,
                file: &file,
                path: payload.get("path").and_then(Value::as_str).unwrap_or("[]"),
                kind: payload.get("kind").and_then(Value::as_str).unwrap_or("field"),
                category: &category,
                original: &original,
                translation: &translation,
                status: &status,
                order: payload.get("order").and_then(Value::as_i64).unwrap_or(0),
                line_count: payload.get("lineCount").and_then(Value::as_i64).unwrap_or(1),
                meta: payload.get("meta").unwrap_or(&empty_meta),
                source: payload.get("source").and_then(Value::as_str).unwrap_or("ja"),
                error: &error,
                reviewed: reviewed != 0,
                check_later: check_later != 0,
                hash: &hash,
            };
            if !first {
                std::io::Write::write_all(&mut writer, b",")?;
            }
            first = false;
            serde_json::to_writer(&mut writer, &out_row)?;
        }
    }
    std::io::Write::write_all(&mut writer, b"]")?;
    writer.finish().map_err(|e| RpgtlError::Zip(e.to_string()))?;
    Ok(())
}

pub fn preview_restore_v1(
    storage: &Storage,
    zip_path: &Path,
) -> Result<RestorePreview, RpgtlError> {
    let (_zr, m) = read_and_validate_manifest(zip_path)?;
    let id = m.project["id"].as_str().unwrap().to_string();
    let engine = m
        .project
        .get("engine")
        .and_then(Value::as_str)
        .unwrap_or("MV")
        .to_string();

    let existing = storage.get_project(&id).ok();
    let (existing_total, existing_done) = if existing.is_some() {
        storage.count_project_entries(&id)?
    } else {
        (0, 0)
    };

    Ok(RestorePreview {
        project_id: id,
        engine,
        already_exists: existing.is_some(),
        backup_total: m.entries as u64,
        backup_done: m.done.unwrap_or(0) as u64,
        backup_date: m.date.unwrap_or_default(),
        existing_total,
        existing_done,
    })
}

#[derive(Deserialize)]
struct RestoreEntryRow {
    #[serde(default)]
    file: String,
    #[serde(default = "default_path")]
    path: String,
    #[serde(default = "default_kind")]
    kind: String,
    #[serde(default = "default_category")]
    category: String,
    original: String,
    #[serde(default)]
    translation: String,
    status: String,
    #[serde(default)]
    order: i64,
    #[serde(default = "default_line_count", rename = "lineCount")]
    line_count: i64,
    #[serde(default)]
    meta: Value,
    #[serde(default = "default_source")]
    source: String,
    #[serde(default)]
    speaker: Option<String>,
    #[serde(default)]
    error: String,
    #[serde(default)]
    reviewed: bool,
    #[serde(default, rename = "checkLater")]
    check_later: bool,
    #[serde(default)]
    hash: Option<String>,
}

fn default_path() -> String {
    "[]".to_string()
}
fn default_kind() -> String {
    "field".to_string()
}
fn default_category() -> String {
    "dialog".to_string()
}
fn default_line_count() -> i64 {
    1
}
fn default_source() -> String {
    "ja".to_string()
}

#[derive(Serialize)]
struct RestorePayloadOut<'a> {
    path: &'a str,
    kind: &'a str,
    order: i64,
    #[serde(rename = "lineCount")]
    line_count: i64,
    meta: &'a Value,
    source: &'a str,
}

struct EntryStreamSeed<'a> {
    tx: &'a Transaction<'a>,
    project_id: &'a str,
}

impl<'de, 'a> DeserializeSeed<'de> for EntryStreamSeed<'a> {
    type Value = (usize, u64);

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct EntrySeqVisitor<'a> {
            tx: &'a Transaction<'a>,
            project_id: &'a str,
        }

        impl<'de, 'a> Visitor<'de> for EntrySeqVisitor<'a> {
            type Value = (usize, u64);

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON array of backup entries")
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut estmt = self
                    .tx
                    .prepare(
                        "INSERT INTO entries(project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json)
                         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    )
                    .map_err(serde::de::Error::custom)?;
                let empty_meta = Value::Object(serde_json::Map::new());
                let mut count = 0usize;
                let mut done_cnt = 0u64;
                while let Some(r) = seq.next_element::<RestoreEntryRow>()? {
                    count += 1;
                    if r.status == "done" || r.status == "edited" {
                        done_cnt += 1;
                    }
                    let meta_ref = if r.meta.is_null() { &empty_meta } else { &r.meta };
                    let speaker = meta_ref
                        .get("speaker")
                        .and_then(Value::as_str)
                        .or(r.speaker.as_deref())
                        .unwrap_or("");
                    let hash = r.hash.unwrap_or_else(|| sha256_hex(&r.original));
                    let payload_out = RestorePayloadOut {
                        path: &r.path,
                        kind: &r.kind,
                        order: r.order,
                        line_count: r.line_count,
                        meta: meta_ref,
                        source: &r.source,
                    };
                    let payload_json =
                        serde_json::to_string(&payload_out).map_err(serde::de::Error::custom)?;
                    estmt
                        .execute(params![
                            self.project_id,
                            r.file,
                            r.category,
                            r.status,
                            hash,
                            r.original,
                            r.translation,
                            speaker,
                            r.error,
                            if r.reviewed { 1i64 } else { 0i64 },
                            if r.check_later { 1i64 } else { 0i64 },
                            payload_json,
                        ])
                        .map_err(serde::de::Error::custom)?;
                }
                Ok((count, done_cnt))
            }
        }

        deserializer.deserialize_seq(EntrySeqVisitor {
            tx: self.tx,
            project_id: self.project_id,
        })
    }
}

pub fn restore_backup_v1(
    storage: &Storage,
    zip_path: &Path,
    overwrite: bool,
) -> Result<RestoreResult, RpgtlError> {
    let (mut zr, mut m) = read_and_validate_manifest(zip_path)?;
    let id = m.project["id"].as_str().unwrap().to_string();
    let exists = storage.get_project(&id).is_ok();
    if exists && !overwrite {
        return Err(RpgtlError::Backup(
            "Proyek dengan ID sama sudah ada; konfirmasi timpa terlebih dahulu".to_string(),
        ));
    }

    for o in &m.orig {
        if bad_path(&o.path) || bad_path(&o.file) {
            return Err(RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()));
        }
    }

    // Build per-project config strictly isolated to this project.
    let mut pcfg = storage
        .load_global_config()
        .map(|g| g.defaults)
        .unwrap_or_else(|_| ProjectConfig::default());
    if let Some(v) = m.settings.get("glossary").and_then(Value::as_str) {
        pcfg.glossary = v.to_string();
    }
    if let Some(v) = m.settings.get("style").and_then(Value::as_str) {
        pcfg.style = v.to_string();
    }
    if let Some(v) = m.settings.get("charNotes").and_then(Value::as_str) {
        pcfg.char_notes = v.to_string();
    }
    if let Some(v) = m.settings.get("pluginAllow").and_then(Value::as_str) {
        pcfg.plugin_allow = v.to_string();
    }

    let updated_at = now_ms();
    if let Some(obj) = m.project.as_object_mut() {
        obj.insert("updatedAt".to_string(), json!(updated_at));
    }
    let meta: ProjectMeta = serde_json::from_value(m.project)
        .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;

    let mut conn = storage.conn.lock().unwrap();
    let tx = conn.transaction()?;
    if exists {
        tx.execute("DELETE FROM projects WHERE id=?1", params![id])?;
    }
    tx.execute(
        "INSERT INTO projects(id, meta_json, project_config_json, updated_at) VALUES(?1, ?2, ?3, ?4)",
        params![
            id,
            serde_json::to_string(&meta)?,
            serde_json::to_string(&pcfg)?,
            updated_at
        ],
    )?;

    // Stream orig files one at a time directly into SQLite (transaction rolls back on error).
    {
        let mut ostmt = tx.prepare(
            "INSERT INTO orig_files(project_id, path, text) VALUES(?1, ?2, ?3)",
        )?;
        for o in &m.orig {
            let bytes = zr
                .read_entry_bytes_limited(&o.file, MAX_ORIG_BYTES)
                .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?
                .ok_or_else(|| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
            let text = String::from_utf8(bytes)
                .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
            ostmt.execute(params![id, o.path, text])?;
        }
    }

    // Stream entries.json directly through serde Visitor into SQLite.
    let (count, done_cnt) = {
        let ent_reader = zr
            .open_entry_limited("entries.json", MAX_ENTRIES_BYTES)
            .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?
            .ok_or_else(|| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
        let br = BufReader::with_capacity(64 * 1024, ent_reader);
        let mut de = serde_json::Deserializer::from_reader(br);
        EntryStreamSeed {
            tx: &tx,
            project_id: &id,
        }
        .deserialize(&mut de)
        .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?
    };
    if count != m.entries {
        return Err(RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()));
    }

    tx.execute(
        "INSERT INTO settings(key, value) VALUES('current_project', ?1)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![id],
    )?;
    tx.commit()?;

    Ok(RestoreResult {
        project: meta,
        done: done_cnt,
    })
}
