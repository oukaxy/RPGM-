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

use std::fs::File;
use std::path::Path;
use std::sync::{Arc, Mutex};

use tokio::runtime::{Builder as RtBuilder, Runtime};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::backup::{build_backup_v1, preview_restore_v1, restore_backup_v1};
use crate::config::{GlobalConfig, ProjectConfig};
use crate::error::RpgtlError;
use crate::llm::{test_connection as llm_test_connection, LlmClient};
use crate::patch::{build_patch, export_patch_zip as patch_export_zip, export_rgss3a_patch, PatchBuildResult, PatchEntry, PatchFile, PatchWrapOpts};
use crate::plugins::is_ww_plugin;
use crate::storage::{
    EntryFilter, EntryPage, ImportSession, NeighborDirection, ProjectMeta, ReviewIssueFilter,
    SearchMode, Storage,
};
use crate::translate::{
    estimate_cost as calc_estimate_cost, mark_retranslate, retranslate_entry as run_retranslate_entry,
    run_translation, RunOptions, TranslationProgress, TranslationSummary,
};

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

// ---------- UniFFI Enums & Records ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiSearchMode {
    Loose,
    Exact,
    Regex,
}

impl From<FfiSearchMode> for SearchMode {
    fn from(v: FfiSearchMode) -> Self {
        match v {
            FfiSearchMode::Loose => Self::Loose,
            FfiSearchMode::Exact => Self::Exact,
            FfiSearchMode::Regex => Self::Regex,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiReviewIssueFilter {
    All,
    CodeDiff,
    CutRisk,
    LongLine,
    Foreign,
    Stray,
    EnglishLeft,
    LeftUntranslated,
}

impl From<FfiReviewIssueFilter> for ReviewIssueFilter {
    fn from(v: FfiReviewIssueFilter) -> Self {
        match v {
            FfiReviewIssueFilter::All => Self::All,
            FfiReviewIssueFilter::CodeDiff => Self::CodeDiff,
            FfiReviewIssueFilter::CutRisk => Self::CutRisk,
            FfiReviewIssueFilter::LongLine => Self::LongLine,
            FfiReviewIssueFilter::Foreign => Self::Foreign,
            FfiReviewIssueFilter::Stray => Self::Stray,
            FfiReviewIssueFilter::EnglishLeft => Self::EnglishLeft,
            FfiReviewIssueFilter::LeftUntranslated => Self::LeftUntranslated,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiNeighborDirection {
    Prev,
    Next,
    NextError,
}

impl From<FfiNeighborDirection> for NeighborDirection {
    fn from(v: FfiNeighborDirection) -> Self {
        match v {
            FfiNeighborDirection::Prev => Self::Prev,
            FfiNeighborDirection::Next => Self::Next,
            FfiNeighborDirection::NextError => Self::NextError,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiProjectConfig {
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

impl From<ProjectConfig> for FfiProjectConfig {
    fn from(c: ProjectConfig) -> Self {
        Self {
            glossary: c.glossary,
            char_notes: c.char_notes,
            style: c.style,
            plugin_allow: c.plugin_allow,
            wrap_width: c.wrap_width,
            wrap_face: c.wrap_face,
            wrap_rows: c.wrap_rows,
            wrap_px: c.wrap_px,
            wrap_font: c.wrap_font,
            wrap_font_size: c.wrap_font_size,
            wrap_box: c.wrap_box,
            wrap_box_face: c.wrap_box_face,
            msg_wrap: c.msg_wrap,
            label_max: c.label_max,
        }
    }
}

impl From<FfiProjectConfig> for ProjectConfig {
    fn from(c: FfiProjectConfig) -> Self {
        Self {
            glossary: c.glossary,
            char_notes: c.char_notes,
            style: c.style,
            plugin_allow: c.plugin_allow,
            wrap_width: c.wrap_width,
            wrap_face: c.wrap_face,
            wrap_rows: c.wrap_rows,
            wrap_px: c.wrap_px,
            wrap_font: c.wrap_font,
            wrap_font_size: c.wrap_font_size,
            wrap_box: c.wrap_box,
            wrap_box_face: c.wrap_box_face,
            msg_wrap: c.msg_wrap,
            label_max: c.label_max,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiGlobalConfig {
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
    pub defaults: FfiProjectConfig,
}

impl From<GlobalConfig> for FfiGlobalConfig {
    fn from(g: GlobalConfig) -> Self {
        Self {
            base_url: g.base_url,
            model: g.model,
            temperature: g.temperature,
            max_tokens: g.max_tokens,
            batch_size: g.batch_size,
            max_chars: g.max_chars,
            concurrency: g.concurrency,
            delay: g.delay,
            price_in: g.price_in,
            price_out: g.price_out,
            fast: g.fast,
            timeout: g.timeout,
            extra_body: g.extra_body,
            auto: g.auto,
            fix_rounds: g.fix_rounds,
            defaults: g.defaults.into(),
        }
    }
}

impl From<FfiGlobalConfig> for GlobalConfig {
    fn from(g: FfiGlobalConfig) -> Self {
        Self {
            base_url: g.base_url,
            model: g.model,
            temperature: g.temperature,
            max_tokens: g.max_tokens,
            batch_size: g.batch_size,
            max_chars: g.max_chars,
            concurrency: g.concurrency,
            delay: g.delay,
            price_in: g.price_in,
            price_out: g.price_out,
            fast: g.fast,
            timeout: g.timeout,
            extra_body: g.extra_body,
            auto: g.auto,
            fix_rounds: g.fix_rounds,
            defaults: g.defaults.into(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiProjectSummary {
    pub id: String,
    pub engine: String,
    pub src: String,
    pub tgt: String,
    pub total: u64,
    pub done: u64,
    pub error: u64,
    pub skipped: u64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCategoryStat {
    pub category: String,
    pub active: u64,
    pub done: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiGapGroup {
    pub kind: String,
    pub count: u32,
    pub samples: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiScriptHit {
    pub name: String,
    pub count: u32,
    pub samples: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiScriptsDiag {
    pub total: u64,
    pub hits: u32,
    pub found: Vec<FfiScriptHit>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLangSkipEntry {
    pub bucket: String,
    pub count: u32,
    pub samples: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiProjectDetail {
    pub id: String,
    pub engine: String,
    pub src: String,
    pub tgt: String,
    pub files: u64,
    pub total: u64,
    pub key_skipped: u32,
    pub counts: Vec<FfiCategoryStat>,
    pub msg_plugins: Vec<String>,
    pub plugins_seen: bool,
    pub param_note: String,
    pub broken: Vec<String>,
    pub gaps: Vec<FfiGapGroup>,
    pub scripts_diag: Option<FfiScriptsDiag>,
    pub lang_skip: Vec<FfiLangSkipEntry>,
    pub updated_at: i64,
}

fn meta_to_detail_with_counts(m: ProjectMeta, counts: Vec<FfiCategoryStat>) -> FfiProjectDetail {
    let gaps = m
        .gaps
        .into_iter()
        .map(|(kind, g)| FfiGapGroup {
            kind,
            count: g.n,
            samples: g.samples,
        })
        .collect();
    let scripts_diag = m.scripts_diag.map(|sd| FfiScriptsDiag {
        total: sd.total as u64,
        hits: sd.hits,
        found: sd
            .found
            .into_iter()
            .map(|h| FfiScriptHit {
                name: h.name,
                count: h.count,
                samples: h.samples,
            })
            .collect(),
    });
    let mut lang_skip: Vec<FfiLangSkipEntry> = m
        .lang_skip
        .into_iter()
        .map(|(bucket, g)| FfiLangSkipEntry {
            bucket,
            count: g.n,
            samples: g.samples,
        })
        .collect();
    lang_skip.sort_by(|a, b| a.bucket.cmp(&b.bucket));

    FfiProjectDetail {
        id: m.id,
        engine: m.engine,
        src: m.src,
        tgt: m.tgt,
        files: m.files as u64,
        total: m.total as u64,
        key_skipped: m.key_skipped,
        counts,
        msg_plugins: m.msg_plugins,
        plugins_seen: m.plugins_seen,
        param_note: m.param_note,
        broken: m.broken,
        gaps,
        scripts_diag,
        lang_skip,
        updated_at: m.updated_at,
    }
}

fn meta_to_detail(storage: &Storage, m: ProjectMeta) -> FfiProjectDetail {
    let counts = storage
        .category_stats(&m.id)
        .unwrap_or_default()
        .into_iter()
        .map(|(category, active, done)| FfiCategoryStat {
            category,
            active: active as u64,
            done: done as u64,
        })
        .collect();
    meta_to_detail_with_counts(m, counts)
}

fn meta_to_detail_fresh(m: ProjectMeta) -> FfiProjectDetail {
    let mut counts: Vec<FfiCategoryStat> = m
        .counts
        .iter()
        .map(|(category, &active)| FfiCategoryStat {
            category: category.clone(),
            active: active as u64,
            done: 0,
        })
        .collect();
    counts.sort_by(|a, b| a.category.cmp(&b.category));
    meta_to_detail_with_counts(m, counts)
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiEntryFilter {
    pub status: Option<String>,
    pub category: Option<String>,
    pub search: String,
    pub search_mode: FfiSearchMode,
    pub issue: FfiReviewIssueFilter,
}

impl FfiEntryFilter {
    fn into_core(self, project_id: &str) -> EntryFilter {
        EntryFilter {
            project_id: project_id.to_string(),
            status: self.status,
            category: self.category,
            search: self.search,
            search_mode: self.search_mode.into(),
            issue: self.issue.into(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiEntrySummary {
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

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiEntryPage {
    pub items: Vec<FfiEntrySummary>,
    pub total: u64,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiEntryPageWithPreview {
    pub page: FfiEntryPage,
    pub preview: FfiFilterActionPreview,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiContextPair {
    pub original: String,
    pub translation: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiGlossaryHit {
    pub src: String,
    pub dst: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSimilarRef {
    pub id: i64,
    pub original: String,
    pub translation: String,
    pub score: f64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiEntryDetail {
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
    pub context_before: Vec<FfiContextPair>,
    pub glossary_hits: Vec<FfiGlossaryHit>,
    pub similar_refs: Vec<FfiSimilarRef>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSameOriginalCount {
    pub count: u64,
    pub edited_count: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiFilterActionPreview {
    pub total: u64,
    pub edited_count: u64,
    pub est_tokens_in: u64,
    pub est_tokens_out: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiBulkReplaceResult {
    pub updated: u64,
    pub skipped_escapes: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCostEstimate {
    pub items: u64,
    pub batches: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cost: Option<f64>,
    pub batch_size: u32,
    pub auto: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiBatchProgress {
    pub batch_no: u64,
    pub count: u32,
    pub phase: String,
    pub elapsed_sec: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTranslationProgress {
    pub done: u64,
    pub total: u64,
    pub elapsed_sec: u64,
    pub eta_sec: Option<u64>,
    pub active_batches: u32,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub phase: String,
    pub wait_msg: String,
    pub thinking_warn: bool,
    pub batches: Vec<FfiBatchProgress>,
}

impl From<TranslationProgress> for FfiTranslationProgress {
    fn from(p: TranslationProgress) -> Self {
        Self {
            done: p.done,
            total: p.total,
            elapsed_sec: p.elapsed_sec,
            eta_sec: p.eta_sec,
            active_batches: p.active_batches,
            tokens_in: p.tokens_in,
            tokens_out: p.tokens_out,
            phase: p.phase,
            wait_msg: p.wait_msg,
            thinking_warn: p.thinking_warn,
            batches: p
                .batches
                .into_iter()
                .map(|b| FfiBatchProgress {
                    batch_no: b.batch_no,
                    count: b.count,
                    phase: b.phase,
                    elapsed_sec: b.elapsed_sec,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTranslationSummary {
    pub done: u64,
    pub error: u64,
    pub cached: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub stopped: bool,
}

impl From<TranslationSummary> for FfiTranslationSummary {
    fn from(s: TranslationSummary) -> Self {
        Self {
            done: s.done,
            error: s.error,
            cached: s.cached,
            tokens_in: s.tokens_in,
            tokens_out: s.tokens_out,
            stopped: s.stopped,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTestConnResult {
    pub reply: String,
    pub tokens_in: u64,
    pub tokens_out: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExportResult {
    pub ok: bool,
    pub empty: bool,
    pub problems: Vec<String>,
    pub warnings: Vec<String>,
    pub files_changed: u64,
    pub applied: u64,
    pub pending: u64,
    pub error: u64,
    pub skipped: u64,
    pub wrapped: u64,
    pub paged: u64,
    pub tagged: u64,
    pub long: u64,
    pub mismatch: u64,
    pub report: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRgssExportResult {
    pub ok: bool,
    pub empty: bool,
    pub problems: Vec<String>,
    pub warnings: Vec<String>,
    pub replaced: u64,
    pub missing: Vec<String>,
    pub applied: u64,
    pub report: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRestorePreview {
    pub project_id: String,
    pub engine: String,
    pub already_exists: bool,
    pub backup_total: u64,
    pub backup_done: u64,
    pub backup_date: String,
    pub existing_total: u64,
    pub existing_done: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRestoreResult {
    pub project_id: String,
    pub engine: String,
    pub done: u64,
    pub detail: FfiProjectDetail,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMarkResult {
    pub entries: u64,
    pub cache_cleared: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiStorageStats {
    pub db_bytes: u64,
    pub cache_count: u64,
    pub cache_bytes: u64,
    pub project_count: u64,
    pub entry_count: u64,
}

// ---------- Callback Interfaces ----------

#[uniffi::export(callback_interface)]
pub trait ProgressListener: Send + Sync {
    fn on_progress(&self, p: FfiTranslationProgress);
    fn on_complete(&self, summary: FfiTranslationSummary);
    fn on_error(&self, message: String, fatal: bool);
}

#[uniffi::export(callback_interface)]
pub trait ImportProgressListener: Send + Sync {
    fn on_step(&self, message: String, current: u32, total: u32);
}

#[uniffi::export(callback_interface)]
pub trait TextMeasurer: Send + Sync {
    fn measure_px(&self, text: String, font: String, size: f32) -> f32;
}

struct MeasurerAdapter(Box<dyn TextMeasurer>);

impl text::TextMeasurer for MeasurerAdapter {
    fn measure_px(&self, text: String, font: String, size: f32) -> f32 {
        self.0.measure_px(text, font, size)
    }
}

fn wrap_measurer(m: Option<Box<dyn TextMeasurer>>) -> Option<MeasurerAdapter> {
    m.map(MeasurerAdapter)
}

fn entry_page_to_ffi(p: EntryPage) -> FfiEntryPage {
    FfiEntryPage {
        items: p
            .items
            .into_iter()
            .map(|e| FfiEntrySummary {
                id: e.id,
                file: e.file,
                category: e.category,
                status: e.status,
                original: e.original,
                translation: e.translation,
                speaker: e.speaker,
                error: e.error,
                reviewed: e.reviewed,
                check_later: e.check_later,
                code_diff: e.code_diff,
                long_line: e.long_line,
                cut_risk: e.cut_risk,
            })
            .collect(),
        total: p.total,
        page: p.page,
        page_size: p.page_size,
    }
}

#[cfg(unix)]
fn file_from_raw_fd(fd: i32) -> Result<File, RpgtlError> {
    use std::os::unix::io::FromRawFd;
    if fd < 0 {
        return Err(RpgtlError::InvalidInput("File descriptor tidak valid".to_string()));
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

#[cfg(not(unix))]
fn file_from_raw_fd(_fd: i32) -> Result<File, RpgtlError> {
    Err(RpgtlError::Io("File descriptor hanya didukung di Unix/Android".to_string()))
}

fn build_project_patch<'a>(
    storage: &Storage,
    project_id: &str,
    model: String,
    measurer: Option<&'a dyn text::TextMeasurer>,
) -> Result<PatchBuildResult, RpgtlError> {
    let meta = storage.get_project(project_id)?;
    let pcfg = storage.load_project_config(project_id)?;
    let raw_files = storage.orig_files_for_project(project_id)?;
    let files: Vec<PatchFile> = raw_files
        .into_iter()
        .map(|(path, text)| PatchFile { path, text })
        .collect();
    let entries: Vec<PatchEntry> = storage
        .entries_for_project(project_id)?
        .into_iter()
        .map(|e| {
            let pp = e.parsed_payload();
            PatchEntry {
                file: e.file,
                path: pp.path,
                kind: pp.kind,
                category: e.category,
                original: e.original,
                translation: e.translation,
                status: e.status,
                meta: pp.meta,
            }
        })
        .collect();

    let cached_m = measurer.map(text::CachedTextMeasurer::new);
    let eff_measurer: Option<&dyn text::TextMeasurer> =
        cached_m.as_ref().map(|x| x as &dyn text::TextMeasurer);
    let plug_list = &meta.msg_plugins;
    let has_plug = !plug_list.is_empty();
    let tag_ok = has_plug && pcfg.msg_wrap != "off" && plug_list.iter().any(|n| is_ww_plugin(n));
    let wrap = if has_plug {
        if tag_ok {
            Some(PatchWrapOpts {
                width: 0.0,
                face: 0.0,
                rows: pcfg.wrap_rows as usize,
                tag: true,
                px: false,
                font: pcfg.wrap_font.clone(),
                font_size: pcfg.wrap_font_size,
                measurer: eff_measurer,
            })
        } else {
            None
        }
    } else if pcfg.wrap_px && pcfg.wrap_box > 0.0 {
        Some(PatchWrapOpts {
            width: pcfg.wrap_box,
            face: pcfg.wrap_box_face,
            rows: pcfg.wrap_rows as usize,
            tag: false,
            px: true,
            font: pcfg.wrap_font.clone(),
            font_size: pcfg.wrap_font_size,
            measurer: eff_measurer,
        })
    } else if !pcfg.wrap_px && pcfg.wrap_width > 0 {
        Some(PatchWrapOpts {
            width: pcfg.wrap_width as f64,
            face: pcfg.wrap_face as f64,
            rows: pcfg.wrap_rows as usize,
            tag: false,
            px: false,
            font: pcfg.wrap_font.clone(),
            font_size: pcfg.wrap_font_size,
            measurer: eff_measurer,
        })
    } else {
        None
    };

    let notes = if has_plug {
        let joined = plug_list.join(", ");
        if tag_ok {
            vec![format!(
                "Plugin message terdeteksi ({joined}): dialog digabung jadi satu baris dan diberi <WordWrap> agar plugin yang memecah baris. Cek hasil di game."
            )]
        } else {
            vec![format!(
                "Plugin message terdeteksi ({joined}): pemecahan baris otomatis dimatikan. Cek hasil di game."
            )]
        }
    } else {
        vec![]
    };

    let opts = patch::PatchBuildOptions {
        model,
        wrap,
        notes,
        allow: Some(meta.allow),
        src: if meta.src.is_empty() {
            "all".to_string()
        } else {
            meta.src
        },
        bom: meta.bom,
    };
    Ok(build_patch(&files, &entries, &opts))
}

// ---------- Handles & Engine ----------

#[derive(uniffi::Object)]
pub struct ImportSessionHandle {
    session: Mutex<Option<ImportSession>>,
}

#[uniffi::export]
impl ImportSessionHandle {
    pub fn add_file_bytes(&self, rel_path: String, data: Vec<u8>) -> Result<(), RpgtlError> {
        let mut guard = self.session.lock().unwrap();
        let sess = guard
            .as_mut()
            .ok_or_else(|| RpgtlError::InvalidInput("Sesi impor sudah selesai".to_string()))?;
        sess.add_file_bytes(&rel_path, &data)
    }

    pub fn add_file_fd(&self, rel_path: String, fd: i32) -> Result<(), RpgtlError> {
        let file = file_from_raw_fd(fd)?;
        let mut guard = self.session.lock().unwrap();
        let sess = guard
            .as_mut()
            .ok_or_else(|| RpgtlError::InvalidInput("Sesi impor sudah selesai".to_string()))?;
        sess.add_file_reader(&rel_path, file)
    }

    pub fn finish(&self, listener: Box<dyn ImportProgressListener>) -> Result<FfiProjectDetail, RpgtlError> {
        let sess = self
            .session
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| RpgtlError::InvalidInput("Sesi impor sudah selesai".to_string()))?;
        let count = sess.files_count() as u32;
        listener.on_step("Menyimpan metadata proyek...".to_string(), count, count);
        let meta = sess.finish()?;
        Ok(meta_to_detail_fresh(meta))
    }
}

#[derive(uniffi::Object)]
pub struct TranslationHandle {
    rt: Arc<Runtime>,
    cancel: CancellationToken,
    join: Mutex<Option<JoinHandle<Result<FfiTranslationSummary, RpgtlError>>>>,
    cached: Mutex<Option<Result<FfiTranslationSummary, RpgtlError>>>,
}

#[uniffi::export]
impl TranslationHandle {
    pub fn pause(&self) {
        self.cancel.cancel();
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn await_finish(&self) -> Result<FfiTranslationSummary, RpgtlError> {
        let jh = self.join.lock().unwrap().take();
        if let Some(handle) = jh {
            let res = self
                .rt
                .block_on(handle)
                .map_err(|e| RpgtlError::LlmTransient(format!("Tugas terjemahan terputus: {e}")))?;
            *self.cached.lock().unwrap() = Some(res.clone());
            return res;
        }
        self.cached
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| Err(RpgtlError::InvalidInput("Tugas terjemahan tidak tersedia".to_string())))
    }
}

#[derive(uniffi::Object)]
pub struct RpgtlEngine {
    storage: Storage,
    client: Arc<LlmClient>,
    rt: Arc<Runtime>,
}

#[uniffi::export]
impl RpgtlEngine {
    #[uniffi::constructor]
    pub fn new(db_path: String, cache_dir: String) -> Result<Arc<Self>, RpgtlError> {
        let storage = Storage::open(Path::new(&db_path), Path::new(&cache_dir))?;
        let rt = RtBuilder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("rpgtl-rt")
            .build()
            .map_err(|e| RpgtlError::Io(format!("Gagal memulai runtime async: {e}")))?;
        Ok(Arc::new(Self {
            storage,
            client: Arc::new(LlmClient::new()),
            rt: Arc::new(rt),
        }))
    }

    // --- Projects & Import ---

    pub fn list_projects(&self) -> Result<Vec<FfiProjectSummary>, RpgtlError> {
        Ok(self
            .storage
            .list_projects()?
            .into_iter()
            .map(|p| FfiProjectSummary {
                id: p.id,
                engine: p.engine,
                src: p.src,
                tgt: p.tgt,
                total: p.total as u64,
                done: p.done as u64,
                error: p.error as u64,
                skipped: p.skipped as u64,
                updated_at: p.updated_at,
            })
            .collect())
    }

    pub fn current_project_id(&self) -> Result<Option<String>, RpgtlError> {
        self.storage.current_project_id()
    }

    pub fn get_project(&self, id: String) -> Result<FfiProjectDetail, RpgtlError> {
        let m = self.storage.get_project(&id)?;
        Ok(meta_to_detail(&self.storage, m))
    }

    pub fn set_current_project(&self, id: String) -> Result<(), RpgtlError> {
        self.storage.set_current_project(&id)
    }

    pub fn set_project_target(&self, project_id: String, tgt: String) -> Result<(), RpgtlError> {
        self.storage.set_project_target(&project_id, &tgt)
    }

    pub fn delete_project(&self, id: String) -> Result<(), RpgtlError> {
        self.storage.delete_project(&id)
    }

    pub fn begin_import(&self, src: String, allow_text: String) -> Result<Arc<ImportSessionHandle>, RpgtlError> {
        let sess = self.storage.begin_import(&src, &allow_text);
        Ok(Arc::new(ImportSessionHandle {
            session: Mutex::new(Some(sess)),
        }))
    }

    pub fn begin_import_lang(&self, src: String) -> Result<Arc<ImportSessionHandle>, RpgtlError> {
        let sess = self.storage.begin_import_lang(&src);
        Ok(Arc::new(ImportSessionHandle {
            session: Mutex::new(Some(sess)),
        }))
    }

    pub fn import_zip_path(
        &self,
        path: String,
        src: String,
        allow_text: String,
        listener: Box<dyn ImportProgressListener>,
    ) -> Result<FfiProjectDetail, RpgtlError> {
        let f = File::open(&path)?;
        self.import_zip_file_impl(f, &src, &allow_text, listener)
    }

    pub fn import_zip_fd(
        &self,
        fd: i32,
        src: String,
        allow_text: String,
        listener: Box<dyn ImportProgressListener>,
    ) -> Result<FfiProjectDetail, RpgtlError> {
        let f = file_from_raw_fd(fd)?;
        self.import_zip_file_impl(f, &src, &allow_text, listener)
    }

    pub fn import_rgss3a_path(
        &self,
        path: String,
        src: String,
        allow_text: String,
        listener: Box<dyn ImportProgressListener>,
    ) -> Result<FfiProjectDetail, RpgtlError> {
        let f = File::open(&path)?;
        self.import_rgss3a_file_impl(f, &src, &allow_text, listener)
    }

    pub fn import_rgss3a_fd(
        &self,
        fd: i32,
        src: String,
        allow_text: String,
        listener: Box<dyn ImportProgressListener>,
    ) -> Result<FfiProjectDetail, RpgtlError> {
        let f = file_from_raw_fd(fd)?;
        self.import_rgss3a_file_impl(f, &src, &allow_text, listener)
    }

    // --- Config ---

    pub fn load_global_config(&self) -> Result<FfiGlobalConfig, RpgtlError> {
        Ok(self.storage.load_global_config()?.into())
    }

    pub fn save_global_config(&self, cfg: FfiGlobalConfig) -> Result<(), RpgtlError> {
        self.storage.save_global_config(&cfg.into())
    }

    pub fn load_project_config(&self, project_id: String) -> Result<FfiProjectConfig, RpgtlError> {
        Ok(self.storage.load_project_config(&project_id)?.into())
    }

    pub fn save_project_config(&self, project_id: String, cfg: FfiProjectConfig) -> Result<(), RpgtlError> {
        self.storage.save_project_config(&project_id, &cfg.into())
    }

    pub fn test_connection(&self, cfg: FfiGlobalConfig, api_key: String) -> Result<FfiTestConnResult, RpgtlError> {
        let gcfg: GlobalConfig = cfg.into();
        let client = self.client.clone();
        let res = self.rt.block_on(async move {
            llm_test_connection(&client, &gcfg, &api_key).await
        })?;
        Ok(FfiTestConnResult {
            reply: res.reply,
            tokens_in: res.tokens_in,
            tokens_out: res.tokens_out,
        })
    }

    // --- Translation ---

    pub fn category_stats(&self, project_id: String) -> Result<Vec<FfiCategoryStat>, RpgtlError> {
        Ok(self
            .storage
            .category_stats(&project_id)?
            .into_iter()
            .map(|(category, active, done)| FfiCategoryStat {
                category,
                active: active as u64,
                done: done as u64,
            })
            .collect())
    }

    pub fn estimate_cost(
        &self,
        project_id: String,
        cats: Option<Vec<String>>,
    ) -> Result<FfiCostEstimate, RpgtlError> {
        let meta = self.storage.get_project(&project_id)?;
        let gcfg = self.storage.load_global_config()?;
        let pcfg = self.storage.load_project_config(&project_id)?;
        let filtered = self
            .storage
            .todo_entries_for_project(&project_id, cats.as_deref())?;
        let est = calc_estimate_cost(&filtered, &gcfg, &pcfg, &meta.src);
        Ok(FfiCostEstimate {
            items: est.items,
            batches: est.batches,
            tokens_in: est.tokens_in,
            tokens_out: est.tokens_out,
            cost: est.cost,
            batch_size: est.batch_size,
            auto: est.auto,
        })
    }

    pub fn start_translation(
        &self,
        project_id: String,
        api_key: String,
        cats: Option<Vec<String>>,
        listener: Box<dyn ProgressListener>,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<Arc<TranslationHandle>, RpgtlError> {
        Ok(self.spawn_translation(
            project_id,
            api_key,
            RunOptions {
                cats,
                only_ids: None,
            },
            listener,
            measurer,
        ))
    }

    pub fn start_translation_filtered(
        &self,
        project_id: String,
        api_key: String,
        filter: FfiEntryFilter,
        listener: Box<dyn ProgressListener>,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<Arc<TranslationHandle>, RpgtlError> {
        let core_filter = filter.into_core(&project_id);
        let m_adapter = wrap_measurer(measurer);
        let ids = self
            .storage
            .collect_filtered_ids(&core_filter, m_adapter.as_ref().map(|x| x as &dyn text::TextMeasurer))?;
        let re_measurer = m_adapter.map(|a| a.0);
        Ok(self.spawn_translation(
            project_id,
            api_key,
            RunOptions {
                cats: None,
                only_ids: Some(ids),
            },
            listener,
            re_measurer,
        ))
    }

    pub fn retranslate_entry(
        &self,
        project_id: String,
        entry_id: i64,
        api_key: String,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<String, RpgtlError> {
        let storage = self.storage.clone();
        let client = self.client.clone();
        let m_adapter = wrap_measurer(measurer);
        self.rt.block_on(async move {
            run_retranslate_entry(
                &storage,
                &client,
                &project_id,
                entry_id,
                &api_key,
                m_adapter.as_ref().map(|x| x as &dyn text::TextMeasurer),
            )
            .await
        })
    }

    pub fn mark_retranslate_filtered(
        &self,
        project_id: String,
        filter: FfiEntryFilter,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<FfiMarkResult, RpgtlError> {
        let core_filter = filter.into_core(&project_id);
        let m_adapter = wrap_measurer(measurer);
        let ids = self
            .storage
            .collect_filtered_ids(&core_filter, m_adapter.as_ref().map(|x| x as &dyn text::TextMeasurer))?;
        let (entries, cache_cleared) = mark_retranslate(&self.storage, &project_id, &ids)?;
        Ok(FfiMarkResult {
            entries,
            cache_cleared,
        })
    }

    pub fn scan_done_entries(&self, project_id: String) -> Result<u64, RpgtlError> {
        self.storage.scan_done_entries(&project_id)
    }

    pub fn reset_categories(&self, project_id: String, cats: Vec<String>) -> Result<u64, RpgtlError> {
        self.storage.reset_categories(&project_id, &cats)
    }

    // --- Review ---

    pub fn query_entries(
        &self,
        project_id: String,
        filter: FfiEntryFilter,
        page: u32,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<FfiEntryPage, RpgtlError> {
        let core_filter = filter.into_core(&project_id);
        let m_adapter = wrap_measurer(measurer);
        let p = self.storage.query_entries_page(
            &core_filter,
            page,
            m_adapter.as_ref().map(|x| x as &dyn text::TextMeasurer),
        )?;
        Ok(entry_page_to_ffi(p))
    }

    pub fn query_entries_with_preview(
        &self,
        project_id: String,
        filter: FfiEntryFilter,
        page: u32,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<FfiEntryPageWithPreview, RpgtlError> {
        let core_filter = filter.into_core(&project_id);
        let m_adapter = wrap_measurer(measurer);
        let (p, prev) = self.storage.query_entries_with_preview(
            &core_filter,
            page,
            m_adapter.as_ref().map(|x| x as &dyn text::TextMeasurer),
        )?;
        Ok(FfiEntryPageWithPreview {
            page: entry_page_to_ffi(p),
            preview: FfiFilterActionPreview {
                total: prev.total,
                edited_count: prev.edited_count,
                est_tokens_in: prev.est_tokens_in,
                est_tokens_out: prev.est_tokens_out,
            },
        })
    }

    pub fn get_neighbor_entry_id(
        &self,
        project_id: String,
        filter: FfiEntryFilter,
        current_entry_id: i64,
        dir: FfiNeighborDirection,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<Option<i64>, RpgtlError> {
        let core_filter = filter.into_core(&project_id);
        let m_adapter = wrap_measurer(measurer);
        self.storage.get_neighbor_entry_id(
            &core_filter,
            current_entry_id,
            dir.into(),
            m_adapter.as_ref().map(|x| x as &dyn text::TextMeasurer),
        )
    }

    pub fn preview_filtered_action(
        &self,
        project_id: String,
        filter: FfiEntryFilter,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<FfiFilterActionPreview, RpgtlError> {
        let core_filter = filter.into_core(&project_id);
        let m_adapter = wrap_measurer(measurer);
        let p = self
            .storage
            .preview_filtered_action(&core_filter, m_adapter.as_ref().map(|x| x as &dyn text::TextMeasurer))?;
        Ok(FfiFilterActionPreview {
            total: p.total,
            edited_count: p.edited_count,
            est_tokens_in: p.est_tokens_in,
            est_tokens_out: p.est_tokens_out,
        })
    }

    pub fn get_entry_detail(&self, project_id: String, entry_id: i64) -> Result<FfiEntryDetail, RpgtlError> {
        let d = self.storage.get_entry_detail(&project_id, entry_id)?;
        Ok(FfiEntryDetail {
            id: d.id,
            file: d.file,
            path: d.path,
            kind: d.kind,
            category: d.category,
            status: d.status,
            original: d.original,
            translation: d.translation,
            speaker: d.speaker,
            error: d.error,
            reviewed: d.reviewed,
            check_later: d.check_later,
            code_diff: d.code_diff,
            long_line: d.long_line,
            cut_risk: d.cut_risk,
            context_before: d
                .context_before
                .into_iter()
                .map(|(original, translation)| FfiContextPair {
                    original,
                    translation,
                })
                .collect(),
            glossary_hits: d
                .glossary_hits
                .into_iter()
                .map(|(src, dst)| FfiGlossaryHit { src, dst })
                .collect(),
            similar_refs: d
                .similar_refs
                .into_iter()
                .map(|s| FfiSimilarRef {
                    id: s.id,
                    original: s.original,
                    translation: s.translation,
                    score: s.score,
                })
                .collect(),
        })
    }

    pub fn save_entry_edit(
        &self,
        project_id: String,
        entry_id: i64,
        translation: String,
        reviewed: bool,
    ) -> Result<(), RpgtlError> {
        self.storage
            .update_entry_manual(&project_id, entry_id, &translation, reviewed)
    }

    pub fn set_entry_flags(
        &self,
        project_id: String,
        entry_id: i64,
        reviewed: Option<bool>,
        check_later: Option<bool>,
        skipped: Option<bool>,
    ) -> Result<(), RpgtlError> {
        self.storage
            .set_entry_flags(&project_id, entry_id, reviewed, check_later, skipped)
    }

    pub fn count_same_original(
        &self,
        project_id: String,
        entry_id: i64,
        draft_translation: String,
    ) -> Result<FfiSameOriginalCount, RpgtlError> {
        let c = self
            .storage
            .count_same_original(&project_id, entry_id, &draft_translation)?;
        Ok(FfiSameOriginalCount {
            count: c.count,
            edited_count: c.edited_count,
        })
    }

    pub fn apply_to_same_original(
        &self,
        project_id: String,
        entry_id: i64,
        translation: String,
        reviewed: bool,
    ) -> Result<u64, RpgtlError> {
        self.storage
            .apply_to_same_original(&project_id, entry_id, &translation, reviewed)
    }

    pub fn bulk_replace(
        &self,
        project_id: String,
        filter: FfiEntryFilter,
        find: String,
        replace: String,
        case_sensitive: bool,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<FfiBulkReplaceResult, RpgtlError> {
        let core_filter = filter.into_core(&project_id);
        let m_adapter = wrap_measurer(measurer);
        let r = self.storage.bulk_replace_respecting_escapes(
            &core_filter,
            &find,
            &replace,
            case_sensitive,
            m_adapter.as_ref().map(|x| x as &dyn text::TextMeasurer),
        )?;
        Ok(FfiBulkReplaceResult {
            updated: r.updated,
            skipped_escapes: r.skipped_escapes,
        })
    }

    // --- Export & Backup ---

    pub fn export_patch_zip(
        &self,
        project_id: String,
        model: String,
        out_zip_path: String,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<FfiExportResult, RpgtlError> {
        let m_adapter = wrap_measurer(measurer);
        let res = build_project_patch(
            &self.storage,
            &project_id,
            model,
            m_adapter.as_ref().map(|x| x as &dyn text::TextMeasurer),
        )?;
        if res.ok {
            patch_export_zip(Path::new(&out_zip_path), &res)?;
        }
        Ok(FfiExportResult {
            ok: res.ok,
            empty: res.empty,
            problems: res.problems,
            warnings: res.warnings,
            files_changed: res.stat.files as u64,
            applied: res.stat.applied as u64,
            pending: res.stat.pending as u64,
            error: res.stat.error as u64,
            skipped: res.stat.skipped as u64,
            wrapped: res.stat.wrapped as u64,
            paged: res.stat.paged as u64,
            tagged: res.stat.tagged as u64,
            long: res.stat.long as u64,
            mismatch: res.stat.mismatch as u64,
            report: res.report,
        })
    }

    pub fn export_rgss3a_rebuild_path(
        &self,
        project_id: String,
        model: String,
        orig_rgss3a_path: String,
        out_rgss3a_path: String,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<FfiRgssExportResult, RpgtlError> {
        let orig = File::open(&orig_rgss3a_path)?;
        self.export_rgss3a_impl(project_id, model, orig, &out_rgss3a_path, measurer)
    }

    pub fn export_rgss3a_rebuild_fd(
        &self,
        project_id: String,
        model: String,
        orig_rgss3a_fd: i32,
        out_rgss3a_path: String,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<FfiRgssExportResult, RpgtlError> {
        let orig = file_from_raw_fd(orig_rgss3a_fd)?;
        self.export_rgss3a_impl(project_id, model, orig, &out_rgss3a_path, measurer)
    }

    pub fn build_backup(&self, project_id: String, out_zip_path: String) -> Result<(), RpgtlError> {
        build_backup_v1(&self.storage, &project_id, Path::new(&out_zip_path))
    }

    pub fn preview_restore(&self, zip_path: String) -> Result<FfiRestorePreview, RpgtlError> {
        let p = preview_restore_v1(&self.storage, Path::new(&zip_path))?;
        Ok(FfiRestorePreview {
            project_id: p.project_id,
            engine: p.engine,
            already_exists: p.already_exists,
            backup_total: p.backup_total,
            backup_done: p.backup_done,
            backup_date: p.backup_date,
            existing_total: p.existing_total,
            existing_done: p.existing_done,
        })
    }

    pub fn restore_backup(&self, zip_path: String, overwrite: bool) -> Result<FfiRestoreResult, RpgtlError> {
        let r = restore_backup_v1(&self.storage, Path::new(&zip_path), overwrite)?;
        let detail = meta_to_detail(&self.storage, r.project.clone());
        Ok(FfiRestoreResult {
            project_id: r.project.id,
            engine: r.project.engine,
            done: r.done,
            detail,
        })
    }

    // --- Storage ---

    pub fn storage_stats(&self) -> Result<FfiStorageStats, RpgtlError> {
        let s = self.storage.storage_stats()?;
        Ok(FfiStorageStats {
            db_bytes: s.db_bytes,
            cache_count: s.cache_count,
            cache_bytes: s.cache_bytes,
            project_count: s.project_count,
            entry_count: s.entry_count,
        })
    }

    pub fn clear_cache(&self) -> Result<(), RpgtlError> {
        self.storage.clear_cache()
    }

    pub fn reset_all(&self) -> Result<(), RpgtlError> {
        self.storage.reset_all()
    }
}

impl RpgtlEngine {
    fn import_zip_file_impl(
        &self,
        file: File,
        src: &str,
        allow_text: &str,
        listener: Box<dyn ImportProgressListener>,
    ) -> Result<FfiProjectDetail, RpgtlError> {
        listener.on_step("Membuka arsip ZIP...".to_string(), 0, 1);
        let mut sess = self.storage.begin_import(src, allow_text);
        sess.add_zip_file(file)?;
        let count = sess.files_count() as u32;
        listener.on_step("Menyimpan metadata proyek...".to_string(), count, count.max(1));
        let meta = sess.finish()?;
        Ok(meta_to_detail_fresh(meta))
    }

    fn import_rgss3a_file_impl(
        &self,
        file: File,
        src: &str,
        allow_text: &str,
        listener: Box<dyn ImportProgressListener>,
    ) -> Result<FfiProjectDetail, RpgtlError> {
        listener.on_step("Membaca arsip Game.rgss3a...".to_string(), 0, 1);
        let mut sess = self.storage.begin_import(src, allow_text);
        sess.add_rgss3a_file(file)?;
        let count = sess.files_count() as u32;
        listener.on_step("Menyimpan metadata proyek...".to_string(), count, count.max(1));
        let meta = sess.finish()?;
        Ok(meta_to_detail_fresh(meta))
    }

    fn export_rgss3a_impl(
        &self,
        project_id: String,
        model: String,
        mut orig_file: File,
        out_rgss3a_path: &str,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Result<FfiRgssExportResult, RpgtlError> {
        let m_adapter = wrap_measurer(measurer);
        let res = build_project_patch(
            &self.storage,
            &project_id,
            model,
            m_adapter.as_ref().map(|x| x as &dyn text::TextMeasurer),
        )?;
        if !res.ok {
            return Ok(FfiRgssExportResult {
                ok: false,
                empty: res.empty,
                problems: res.problems,
                warnings: res.warnings,
                replaced: 0,
                missing: vec![],
                applied: res.stat.applied as u64,
                report: res.report,
            });
        }
        let out_file = File::create(out_rgss3a_path)?;
        let mut out_writer = std::io::BufWriter::with_capacity(256 * 1024, out_file);
        let rep = export_rgss3a_patch(&mut orig_file, &mut out_writer, &res)?;
        Ok(FfiRgssExportResult {
            ok: true,
            empty: false,
            problems: res.problems,
            warnings: res.warnings,
            replaced: rep.replaced as u64,
            missing: rep.missing,
            applied: res.stat.applied as u64,
            report: res.report,
        })
    }

    fn spawn_translation(
        &self,
        project_id: String,
        api_key: String,
        opts: RunOptions,
        listener: Box<dyn ProgressListener>,
        measurer: Option<Box<dyn TextMeasurer>>,
    ) -> Arc<TranslationHandle> {
        let storage = self.storage.clone();
        let client = self.client.clone();
        let cancel = CancellationToken::new();
        let cancel_task = cancel.clone();
        let listener_arc: Arc<dyn ProgressListener> = Arc::from(listener);
        let cb_listener = listener_arc.clone();
        let m_adapter = wrap_measurer(measurer);

        let jh = self.rt.spawn(async move {
            let progress_cb: Arc<dyn Fn(TranslationProgress) + Send + Sync> =
                Arc::new(move |p| cb_listener.on_progress(p.into()));
            let res = run_translation(
                &storage,
                &client,
                &project_id,
                &api_key,
                opts,
                cancel_task,
                Some(progress_cb),
                m_adapter.as_ref().map(|x| x as &dyn text::TextMeasurer),
            )
            .await;

            match res {
                Ok(summary) => {
                    let ffi_sum: FfiTranslationSummary = summary.into();
                    listener_arc.on_complete(ffi_sum.clone());
                    Ok(ffi_sum)
                }
                Err(e) => {
                    let fatal = matches!(e, RpgtlError::LlmFatal(_) | RpgtlError::InvalidInput(_));
                    listener_arc.on_error(e.to_string(), fatal);
                    Err(e)
                }
            }
        });

        Arc::new(TranslationHandle {
            rt: self.rt.clone(),
            cancel,
            join: Mutex::new(Some(jh)),
            cached: Mutex::new(None),
        })
    }
}
