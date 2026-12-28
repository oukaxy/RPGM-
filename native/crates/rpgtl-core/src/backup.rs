use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::sync::OnceLock;

use chrono::Utc;
use regex::Regex;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::{ui_msg, ProjectConfig, BACKUP_VERSION};
use crate::error::RpgtlError;
use crate::storage::{now_ms, sha256_hex, ProjectMeta, Storage};
use crate::zip_io::{write_zip_to_file, ZipStreamReader};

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

#[derive(Debug, Deserialize)]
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
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9_-]{1,40}$").unwrap())
        .is_match(id)
}

fn bad_path(p: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|[\\/])\.\.([\\/]|$)|^[\\/]|^[A-Za-z]:|\x00").unwrap())
        .is_match(p)
}

fn read_and_validate_manifest(zip_path: &Path) -> Result<(ZipStreamReader<File>, BackupManifest), RpgtlError> {
    let f = File::open(zip_path).map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
    let mut zr = ZipStreamReader::open(f).map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
    let mf_bytes = zr
        .read_entry_bytes("manifest.json")
        .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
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
    if m.project.get("langFile").and_then(Value::as_bool) == Some(true) {
        return Err(RpgtlError::UnsupportedBackup(
            "Cadangan berjenis File bahasa JSON belum didukung di Fase 1".to_string(),
        ));
    }
    Ok((zr, m))
}

pub fn build_backup_v1(storage: &Storage, project_id: &str, out_zip: &Path) -> Result<(), RpgtlError> {
    let meta = storage.get_project(project_id)?;
    let pcfg = storage.load_project_config(project_id)?;
    let entries = storage.entries_for_project(project_id)?;
    let orig = storage.orig_files_for_project(project_id)?;

    let done = entries
        .iter()
        .filter(|e| e.status == "done" || e.status == "edited")
        .count();

    let mut orig_refs = Vec::with_capacity(orig.len());
    let mut zip_files = Vec::with_capacity(orig.len() + 2);
    let entries_json: Vec<Value> = entries
        .iter()
        .map(|e| {
            let payload = e.payload();
            json!({
                "projectId": e.project_id,
                "file": e.file,
                "path": e.path(),
                "kind": e.kind(),
                "category": e.category,
                "original": e.original,
                "translation": e.translation,
                "status": e.status,
                "order": payload.get("order").cloned().unwrap_or(json!(0)),
                "lineCount": payload.get("lineCount").cloned().unwrap_or(json!(1)),
                "meta": e.meta(),
                "source": e.source(),
                "error": e.error,
                "reviewed": e.reviewed,
                "checkLater": e.check_later,
                "hash": e.hash,
            })
        })
        .collect();

    for (i, (path, text)) in orig.into_iter().enumerate() {
        let fname = format!("orig/{i}.txt");
        orig_refs.push(json!({ "file": fname, "path": path }));
        zip_files.push((fname, text.into_bytes()));
    }

    let settings = json!({
        "glossary": pcfg.glossary,
        "style": pcfg.style,
        "charNotes": pcfg.char_notes,
        "pluginAllow": pcfg.plugin_allow,
    });

    let manifest = json!({
        "app": "rpgtl-backup",
        "version": BACKUP_VERSION,
        "date": Utc::now().to_rfc3339(),
        "project": meta,
        "entries": entries_json.len(),
        "done": done,
        "settings": settings,
        "orig": orig_refs,
    });

    let mut all_files = vec![
        ("manifest.json".to_string(), serde_json::to_vec(&manifest)?),
        ("entries.json".to_string(), serde_json::to_vec(&entries_json)?),
    ];
    all_files.extend(zip_files);
    write_zip_to_file(out_zip, &all_files, true)
}

pub fn preview_restore_v1(storage: &Storage, zip_path: &Path) -> Result<RestorePreview, RpgtlError> {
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
        let rows = storage.entries_for_project(&id)?;
        let done = rows
            .iter()
            .filter(|e| e.status == "done" || e.status == "edited")
            .count() as u64;
        (rows.len() as u64, done)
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

pub fn restore_backup_v1(
    storage: &Storage,
    zip_path: &Path,
    overwrite: bool,
) -> Result<RestoreResult, RpgtlError> {
    let (mut zr, m) = read_and_validate_manifest(zip_path)?;
    let id = m.project["id"].as_str().unwrap().to_string();
    let exists = storage.get_project(&id).is_ok();
    if exists && !overwrite {
        return Err(RpgtlError::Backup(
            "Proyek dengan ID sama sudah ada; konfirmasi timpa terlebih dahulu".to_string(),
        ));
    }

    let ent_bytes = zr
        .read_entry_bytes("entries.json")
        .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
    let rows: Vec<Value> = serde_json::from_slice(&ent_bytes)
        .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
    if rows.len() != m.entries
        || !rows
            .iter()
            .all(|r| r.get("original").is_some_and(Value::is_string) && r.get("status").is_some_and(Value::is_string))
    {
        return Err(RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()));
    }

    let mut orig = Vec::with_capacity(m.orig.len());
    for o in &m.orig {
        if bad_path(&o.path) {
            return Err(RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()));
        }
        let bytes = zr
            .read_entry_bytes(&o.file)
            .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
        let text = String::from_utf8(bytes)
            .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;
        orig.push((o.path.clone(), text));
    }

    // Build per-project config strictly isolated to this project (never overwriting global or other projects).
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

    let mut proj_val = m.project.clone();
    let updated_at = now_ms();
    if let Some(obj) = proj_val.as_object_mut() {
        obj.insert("updatedAt".to_string(), json!(updated_at));
    }
    let meta: ProjectMeta = serde_json::from_value(proj_val)
        .map_err(|_| RpgtlError::Backup(ui_msg::BACKUP_BAD.to_string()))?;

    let mut done_cnt = 0u64;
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
    {
        let mut ostmt = tx.prepare(
            "INSERT INTO orig_files(project_id, path, text) VALUES(?1, ?2, ?3)",
        )?;
        for (path, text) in &orig {
            ostmt.execute(params![id, path, text])?;
        }
    }
    {
        let mut estmt = tx.prepare(
            "INSERT INTO entries(project_id, file, category, status, hash, original, translation, speaker, error, reviewed, check_later, payload_json)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?;
        for r in &rows {
            let original = r.get("original").and_then(Value::as_str).unwrap_or("");
            let translation = r.get("translation").and_then(Value::as_str).unwrap_or("");
            let status = r.get("status").and_then(Value::as_str).unwrap_or("pending");
            if status == "done" || status == "edited" {
                done_cnt += 1;
            }
            let file = r.get("file").and_then(Value::as_str).unwrap_or("");
            let category = r.get("category").and_then(Value::as_str).unwrap_or("dialog");
            let hash = r
                .get("hash")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| sha256_hex(original));
            let meta_v = r.get("meta").cloned().unwrap_or_else(|| json!({}));
            let speaker = meta_v
                .get("speaker")
                .and_then(Value::as_str)
                .or_else(|| r.get("speaker").and_then(Value::as_str))
                .unwrap_or("");
            let error = r.get("error").and_then(Value::as_str).unwrap_or("");
            let reviewed = if r.get("reviewed").and_then(Value::as_bool).unwrap_or(false) {
                1
            } else {
                0
            };
            let check_later = if r.get("checkLater").and_then(Value::as_bool).unwrap_or(false) {
                1
            } else {
                0
            };
            let payload = json!({
                "path": r.get("path").and_then(Value::as_str).unwrap_or("[]"),
                "kind": r.get("kind").and_then(Value::as_str).unwrap_or("field"),
                "order": r.get("order").cloned().unwrap_or(json!(0)),
                "lineCount": r.get("lineCount").cloned().unwrap_or(json!(1)),
                "meta": meta_v,
                "source": r.get("source").and_then(Value::as_str).unwrap_or("ja"),
            });
            estmt.execute(params![
                id,
                file,
                category,
                status,
                hash,
                original,
                translation,
                speaker,
                error,
                reviewed,
                check_later,
                serde_json::to_string(&payload)?,
            ])?;
        }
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

#[allow(dead_code)]
fn _unused_serialize_check<T: Serialize>() {}
