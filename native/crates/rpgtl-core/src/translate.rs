use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rand::Rng;
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::config::{eff_cfg_cow, ui_msg, GlobalConfig, ProjectConfig};
use crate::error::{LlmErrDetail, RpgtlError};
use crate::glossary::{notes_for, parse_glossary, parse_notes, sim_norm, GlossaryMatcher};
use crate::llm::{
    build_messages_with_system, lang_prompt_label, parse_json_loose, sleep_cancel,
    to_id_text_list, with_retry, LlmClient, PreparedRequestCtx, PromptUnit,
};
use crate::storage::{EntryRecord, Storage};
use crate::text::{
    code_problem, label_limit, len_off, limit_for, mask_text, num_diff, unmask_full,
    CachedTextMeasurer, MaskedText, TextMeasurer,
};
use crate::vocab::{english_left, fix_kana, foreign_words, garbled, stray};

pub fn cache_key(
    src: &str,
    tgt: &str,
    model: &str,
    original: &str,
    terms: &[(String, String)],
    notes: &[(String, String)],
) -> String {
    let mut h = Sha256::new();
    h.update(src.as_bytes());
    h.update(b"|");
    h.update(tgt.as_bytes());
    h.update(b"|");
    h.update(model.as_bytes());
    h.update(b"|");
    h.update(original.as_bytes());
    if !terms.is_empty() {
        h.update(b"|g:");
        for (i, (a, b)) in terms.iter().enumerate() {
            if i > 0 {
                h.update(b";");
            }
            h.update(a.as_bytes());
            h.update(b"=");
            h.update(b.as_bytes());
        }
    }
    if !notes.is_empty() {
        h.update(b"|n:");
        for (i, (a, b)) in notes.iter().enumerate() {
            if i > 0 {
                h.update(b";");
            }
            h.update(a.as_bytes());
            h.update(b"=");
            h.update(b.as_bytes());
        }
    }
    hex::encode(h.finalize())
}

pub fn cache_ok(text: &str, original: &str, tgt: &str) -> bool {
    !text.trim().is_empty()
        && !stray(text)
        && foreign_words(text, original).is_empty()
        && !len_off(text, original)
        && !num_diff(original, text)
        && english_left(text, tgt, original).is_empty()
}

fn gloss_miss(must: &[(String, String)], t: &str) -> Vec<(String, String)> {
    if must.is_empty() {
        return Vec::new();
    }
    let low = t.to_lowercase();
    must.iter()
        .filter(|(_, b)| !low.contains(&b.to_lowercase()))
        .cloned()
        .collect()
}

fn gloss_miss_count(must: &[(String, String)], t: &str) -> usize {
    if must.is_empty() {
        return 0;
    }
    let low = t.to_lowercase();
    must.iter()
        .filter(|(_, b)| !low.contains(&b.to_lowercase()))
        .count()
}

fn lang_issues(t: &str, orig: &str, tgt: &str) -> (usize, Vec<String>) {
    let eng = english_left(t, tgt, orig);
    let grb = garbled(t, orig);
    let score = eng.len() + grb.len() * 3;
    if score == 0 {
        return (0, Vec::new());
    }
    let mut left = eng;
    left.extend(grb);
    left.truncate(6);
    (score, left)
}

fn lang_score(t: &str, orig: &str, tgt: &str) -> usize {
    english_left(t, tgt, orig).len() + garbled(t, orig).len() * 3
}

fn check_translation(masked_orig: &str, masked: &MaskedText, txt: &str) -> Option<String> {
    if txt.trim().is_empty() {
        return Some(ui_msg::EMPTY_TR.to_string());
    }
    if !unmask_full(txt, masked).0 {
        return Some(ui_msg::TOKEN_BAD.to_string());
    }
    if stray(txt) {
        return Some(ui_msg::STRAY.to_string());
    }
    let fw = foreign_words(txt, masked_orig);
    if !fw.is_empty() {
        let sample = fw.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        return Some(format!(
            "Ada kata bahasa asing (Prancis/Spanyol/Portugis/dll) yang muncul: {sample}"
        ));
    }
    if let Some(cp) = code_problem(masked_orig, txt) {
        return Some(cp.to_string());
    }
    if len_off(txt, masked_orig) {
        return Some(ui_msg::LEN.to_string());
    }
    if num_diff(masked_orig, txt) {
        return Some(ui_msg::NUM.to_string());
    }
    None
}

#[derive(Debug, Clone)]
pub struct TunedParams {
    pub batch_size: usize,
    pub max_chars: usize,
    pub concurrency: usize,
    pub delay_ms: u64,
}

fn auto_tune_from_stats(unique_count: usize, chars: usize, gcfg: &GlobalConfig) -> TunedParams {
    let avg = if unique_count == 0 {
        50.0
    } else {
        chars as f64 / unique_count as f64
    };
    let conc = (gcfg.concurrency.max(6)).min(12) as usize;
    let base_batch = ((1800.0 / (avg + 20.0)).floor() as usize).clamp(8, 25);
    let batch_size = if unique_count == 0 {
        base_batch
    } else {
        base_batch.min((unique_count + conc - 1) / conc).max(5)
    };
    TunedParams {
        batch_size,
        max_chars: 2500,
        concurrency: conc,
        delay_ms: 0,
    }
}

pub fn auto_tune(todo: &[EntryRecord], gcfg: &GlobalConfig) -> TunedParams {
    let mut seen = HashSet::new();
    let mut chars = 0usize;
    for e in todo {
        if seen.insert(e.original.as_str()) {
            chars += mask_text(&e.original).text.chars().count();
        }
    }
    auto_tune_from_stats(seen.len(), chars, gcfg)
}

#[derive(Debug, Clone)]
pub struct CostEstimate {
    pub items: u64,
    pub batches: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cost: Option<f64>,
    pub batch_size: u32,
    pub auto: bool,
}

pub fn estimate_cost(
    entries: &[EntryRecord],
    gcfg: &GlobalConfig,
    pcfg: &ProjectConfig,
    src: &str,
) -> CostEstimate {
    let mut seen = HashSet::new();
    let mut chars = 0usize;
    let mut ja = 0usize;
    for e in entries {
        if !matches!(e.status.as_str(), "pending" | "error" | "translating") {
            continue;
        }
        if seen.insert(e.original.as_str()) {
            let n = mask_text(&e.original).text.chars().count();
            chars += n;
            if src == "ja"
                || src == "zh"
                || ((src == "auto" || src == "all") && e.parsed_payload().source == "ja")
            {
                ja += n;
            }
        }
    }
    let items = seen.len();
    let tuned = if gcfg.auto {
        auto_tune_from_stats(items, chars, gcfg)
    } else {
        TunedParams {
            batch_size: gcfg.batch_size.max(1) as usize,
            max_chars: gcfg.max_chars.max(200) as usize,
            concurrency: gcfg.concurrency.clamp(1, 12) as usize,
            delay_ms: gcfg.delay,
        }
    };
    let batches = if items == 0 {
        0
    } else {
        ((items + tuned.batch_size - 1) / tuned.batch_size)
            .max((chars + tuned.max_chars - 1) / tuned.max_chars)
    };
    let body = ja as f64 + (chars - ja) as f64 * 0.3;
    let in_tok = (body
        + items as f64 * 15.0
        + batches as f64 * (400.0 + (pcfg.style.chars().count() as f64 / 3.5).ceil()))
    .round() as u64;
    let out_tok = (ja as f64 + (chars - ja) as f64 * 0.36 + items as f64 * 5.0).round() as u64;
    let cost = if gcfg.price_in > 0.0 || gcfg.price_out > 0.0 {
        Some((in_tok as f64 * gcfg.price_in + out_tok as f64 * gcfg.price_out) / 1e6)
    } else {
        None
    };
    CostEstimate {
        items: items as u64,
        batches: batches as u64,
        tokens_in: in_tok,
        tokens_out: out_tok,
        cost,
        batch_size: tuned.batch_size as u32,
        auto: gcfg.auto,
    }
}

#[derive(Debug, Clone)]
pub struct BatchProgress {
    pub batch_no: u64,
    pub count: u32,
    pub phase: String,
    pub elapsed_sec: u64,
}

#[derive(Debug, Clone)]
pub struct TranslationProgress {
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
    pub batches: Vec<BatchProgress>,
}

#[derive(Debug, Clone)]
pub struct TranslationSummary {
    pub done: u64,
    pub error: u64,
    pub cached: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub stopped: bool,
}

#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub cats: Option<Vec<String>>,
    pub only_ids: Option<Vec<i64>>,
}

#[derive(Clone)]
struct WorkUnit {
    id: i64,
    key: String,
    masked: MaskedText,
    speaker: String,
    entries: Vec<EntryRecord>,
    terms: Vec<(String, String)>,
    notes: Vec<(String, String)>,
    must: Vec<(String, String)>,
    similar: Option<(String, String)>,
    hint: Option<String>,
    limit: Option<(usize, usize)>,
    max_chars: usize,
    ctx: Vec<String>,
}

impl WorkUnit {
    fn to_prompt(&self) -> PromptUnit {
        PromptUnit {
            id: self.id,
            text: self.masked.text.clone(),
            speaker: self.speaker.clone(),
            terms: self.terms.clone(),
            notes: self.notes.clone(),
            similar: self.similar.clone(),
            hint: self.hint.clone(),
            limit: self.limit,
            max_chars: self.max_chars,
        }
    }
}

fn make_batches(units: &[WorkUnit], size: usize, max_chars: usize) -> Vec<Vec<WorkUnit>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    let mut n = 0usize;
    for u in units {
        let ul = u.masked.text.chars().count();
        if !cur.is_empty() && (cur.len() >= size.max(1) || n + ul > max_chars.max(100)) {
            out.push(cur);
            cur = Vec::new();
            n = 0;
        }
        cur.push(u.clone());
        n += ul;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn make_batches_owned(units: Vec<WorkUnit>, size: usize, max_chars: usize) -> Vec<Vec<WorkUnit>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    let mut n = 0usize;
    for u in units {
        let ul = u.masked.text.chars().count();
        if !cur.is_empty() && (cur.len() >= size.max(1) || n + ul > max_chars.max(100)) {
            out.push(cur);
            cur = Vec::new();
            n = 0;
        }
        n += ul;
        cur.push(u);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

struct SharedGate {
    until: Option<Instant>,
    next_slot: Option<Instant>,
    pace_ms: u64,
    cur_conc: usize,
    max_conc: usize,
    active: usize,
    ok_run: usize,
    tokens_in: u64,
    tokens_out: u64,
    exp_out: u64,
    nb: u64,
    done_count: u64,
    error_count: u64,
    streak: usize,
    next_bn: u64,
    phase: String,
    recent_completions: VecDeque<(Instant, u64)>,
    last_emit: Instant,
}

struct BatchOut {
    ok: HashMap<i64, String>,
    fail: HashMap<i64, String>,
    drafts: HashMap<i64, String>,
}

struct BatchCtx {
    client: Arc<LlmClient>,
    gcfg: Arc<GlobalConfig>,
    req_ctx: Arc<PreparedRequestCtx>,
    api_key: Arc<String>,
    gate: Arc<Mutex<SharedGate>>,
    auto: bool,
    split_sem: Arc<Semaphore>,
    cancel: CancellationToken,
}

const MAX_SPLIT_DEPTH: u8 = 5;

fn take_split_budget(budget: &AtomicI32) -> bool {
    let mut cur = budget.load(Ordering::Relaxed);
    while cur > 0 {
        match budget.compare_exchange_weak(cur, cur - 1, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return true,
            Err(v) => cur = v,
        }
    }
    false
}

fn translate_batch<'a>(
    units: Vec<WorkUnit>,
    ctx_env: Arc<BatchCtx>,
    budget: Arc<AtomicI32>,
    depth: u8,
    keep: Arc<Mutex<HashMap<i64, String>>>,
    why: Arc<Mutex<HashMap<i64, String>>>,
    drafts: Arc<Mutex<HashMap<i64, String>>>,
) -> Pin<Box<dyn Future<Output = Result<BatchOut, LlmErrDetail>> + Send + 'a>> {
    Box::pin(async move {
        if ctx_env.cancel.is_cancelled() {
            return Err(LlmErrDetail::aborted());
        }
        let ctx_lines = units.first().map(|u| u.ctx.as_slice()).unwrap_or(&[]);
        let prompt_units: Vec<PromptUnit> = units.iter().map(WorkUnit::to_prompt).collect();
        let msgs = Arc::new(build_messages_with_system(
            ctx_env.req_ctx.system_prompt.clone(),
            &prompt_units,
            ctx_lines,
        ));

        let resp = with_retry(4, 1000, 60_000, &ctx_env.cancel, || {
            let env = Arc::clone(&ctx_env);
            let msgs = Arc::clone(&msgs);
            async move {
                let wait_ms = {
                    let mut g = env.gate.lock().unwrap();
                    let now = Instant::now();
                    let until_ms = g
                        .until
                        .and_then(|t| t.checked_duration_since(now))
                        .map(|d| {
                            // Add small jitter so waiting workers do not wake in a thundering herd.
                            let jitter = rand::thread_rng().gen_range(40u64..=260u64);
                            d.as_millis() as u64 + jitter
                        })
                        .unwrap_or(0);
                    let slot_ms = if g.pace_ms > 0 {
                        let base = g.next_slot.map_or(now, |s| s.max(now));
                        let target = base + Duration::from_millis(g.pace_ms);
                        g.next_slot = Some(target);
                        target.saturating_duration_since(now).as_millis() as u64
                    } else {
                        0
                    };
                    until_ms.max(slot_ms)
                };
                if wait_ms > 0 {
                    sleep_cancel(wait_ms, &env.cancel).await?;
                }
                let _permit = tokio::select! {
                    _ = env.cancel.cancelled() => return Err(LlmErrDetail::aborted()),
                    p = env.split_sem.acquire() => p.map_err(|_| LlmErrDetail::aborted())?,
                };
                match env
                    .client
                    .chat_prepared(
                        &env.gcfg,
                        &env.req_ctx,
                        &env.api_key,
                        &msgs,
                        true,
                        &env.cancel,
                    )
                    .await
                {
                    Ok(r) => {
                        let mut g = env.gate.lock().unwrap();
                        g.pace_ms = if g.pace_ms < 150 { 0 } else { g.pace_ms / 2 };
                        if g.pace_ms == 0 {
                            g.next_slot = None;
                        }
                        if env.auto {
                            g.ok_run += 1;
                            if g.ok_run >= 2 && g.cur_conc < g.max_conc {
                                g.cur_conc += 1;
                                g.ok_run = 0;
                            }
                        }
                        Ok(r)
                    }
                    Err(mut e) => {
                        if e.status == 429 {
                            let mut g = env.gate.lock().unwrap();
                            if env.auto {
                                g.cur_conc = g.cur_conc.saturating_sub(1).max(1);
                                g.ok_run = 0;
                            }
                            let wait = e.retry_after_ms.unwrap_or(1500).min(60_000);
                            let target = Instant::now() + Duration::from_millis(wait);
                            g.until = Some(g.until.map_or(target, |prev| prev.max(target)));
                            g.pace_ms = if g.pace_ms == 0 {
                                250
                            } else {
                                (g.pace_ms * 2).min(2000)
                            };
                            e.retry_after_ms = Some(0);
                        }
                        Err(e)
                    }
                }
            }
        })
        .await;

        let resp = match resp {
            Ok(r) => {
                let mut g = ctx_env.gate.lock().unwrap();
                g.tokens_in += r.usage.prompt_tokens;
                g.tokens_out += r.usage.completion_tokens;
                r
            }
            Err(e) => {
                if e.fatal || e.aborted {
                    return Err(e);
                }
                if let Some(ref u) = e.usage {
                    let mut g = ctx_env.gate.lock().unwrap();
                    g.tokens_in += u.prompt_tokens;
                    g.tokens_out += u.completion_tokens;
                }
                let can_split =
                    e.split && units.len() > 1 && depth < MAX_SPLIT_DEPTH && take_split_budget(&budget);
                if can_split {
                    let mid = units.len() / 2;
                    let mut left = units;
                    let right = left.split_off(mid);
                    let (ra, rb) = tokio::join!(
                        translate_batch(
                            left,
                            Arc::clone(&ctx_env),
                            Arc::clone(&budget),
                            depth + 1,
                            Arc::clone(&keep),
                            Arc::clone(&why),
                            Arc::clone(&drafts),
                        ),
                        translate_batch(
                            right,
                            ctx_env,
                            budget,
                            depth + 1,
                            keep,
                            why,
                            drafts,
                        )
                    );
                    let ra = ra?;
                    let rb = rb?;
                    let mut ok = ra.ok;
                    ok.extend(rb.ok);
                    let mut fail = ra.fail;
                    fail.extend(rb.fail);
                    let mut draft_out = ra.drafts;
                    draft_out.extend(rb.drafts);
                    return Ok(BatchOut {
                        ok,
                        fail,
                        drafts: draft_out,
                    });
                }
                let mut fail = HashMap::with_capacity(units.len());
                for u in units {
                    fail.insert(u.id, e.message.clone());
                }
                return Ok(BatchOut {
                    ok: HashMap::new(),
                    fail,
                    drafts: HashMap::new(),
                });
            }
        };

        let parsed = parse_json_loose(&resp.text);
        let pairs = to_id_text_list(parsed.as_ref());
        let unit_map: HashMap<i64, &WorkUnit> = units.iter().map(|u| (u.id, u)).collect();
        let mut ok = HashMap::new();
        let mut fail = HashMap::new();
        let mut draft_out = HashMap::new();

        // Batch-lock shared tracking maps once instead of once per item.
        let mut local_why = Vec::new();
        let mut local_drafts = Vec::new();
        let mut local_keep = Vec::new();
        for (id, raw_txt) in pairs {
            if ok.contains_key(&id) {
                continue;
            }
            let Some(u) = unit_map.get(&id) else {
                continue;
            };
            let txt = fix_kana(&raw_txt);
            if let Some(bad) = check_translation(&u.masked.text, &u.masked, &txt) {
                local_why.push((id, bad));
                if !txt.trim().is_empty() {
                    local_drafts.push((id, txt));
                }
            } else {
                local_keep.push((id, txt.clone()));
                ok.insert(id, txt);
            }
        }
        if !local_why.is_empty() {
            let mut w = why.lock().unwrap();
            for (id, msg) in local_why {
                w.insert(id, msg);
            }
        }
        if !local_drafts.is_empty() {
            let mut d = drafts.lock().unwrap();
            for (id, txt) in local_drafts {
                d.insert(id, txt);
            }
        }
        if !local_keep.is_empty() {
            let mut k = keep.lock().unwrap();
            for (id, txt) in local_keep {
                k.entry(id).or_insert(txt);
            }
        }

        let missing: Vec<WorkUnit> = units
            .iter()
            .filter(|u| !ok.contains_key(&u.id))
            .cloned()
            .collect();
        if missing.is_empty() {
            return Ok(BatchOut {
                ok,
                fail,
                drafts: draft_out,
            });
        }
        if units.len() == 1 || depth >= MAX_SPLIT_DEPTH || !take_split_budget(&budget) {
            let w_guard = why.lock().unwrap();
            let d_guard = drafts.lock().unwrap();
            for u in missing {
                let msg = w_guard
                    .get(&u.id)
                    .cloned()
                    .unwrap_or_else(|| ui_msg::BAD_JSON.to_string());
                if let Some(d) = d_guard.get(&u.id).cloned() {
                    draft_out.insert(u.id, d);
                }
                fail.insert(u.id, msg);
            }
            return Ok(BatchOut {
                ok,
                fail,
                drafts: draft_out,
            });
        }

        if missing.len() < units.len() {
            let sub = translate_batch(
                missing, ctx_env, budget, depth + 1, keep, why, drafts,
            )
            .await?;
            ok.extend(sub.ok);
            fail.extend(sub.fail);
            draft_out.extend(sub.drafts);
        } else {
            let mid = units.len() / 2;
            let mut left = units;
            let right = left.split_off(mid);
            let (ra, rb) = tokio::join!(
                translate_batch(
                    left,
                    Arc::clone(&ctx_env),
                    Arc::clone(&budget),
                    depth + 1,
                    Arc::clone(&keep),
                    Arc::clone(&why),
                    Arc::clone(&drafts),
                ),
                translate_batch(right, ctx_env, budget, depth + 1, keep, why, drafts)
            );
            let ra = ra?;
            let rb = rb?;
            ok.extend(ra.ok);
            ok.extend(rb.ok);
            fail.extend(ra.fail);
            fail.extend(rb.fail);
            draft_out.extend(ra.drafts);
            draft_out.extend(rb.drafts);
        }
        Ok(BatchOut {
            ok,
            fail,
            drafts: draft_out,
        })
    })
}

fn emit_progress(
    gate: &Mutex<SharedGate>,
    total: u64,
    t_start: Instant,
    cb: Option<&(dyn Fn(TranslationProgress) + Send + Sync)>,
    force: bool,
) {
    let Some(f) = cb else {
        return;
    };
    let snap = {
        let mut g = gate.lock().unwrap();
        let now = Instant::now();
        if !force && now.duration_since(g.last_emit) < Duration::from_millis(250) {
            return;
        }
        g.last_emit = now;
        while let Some((ts, _)) = g.recent_completions.front() {
            if now.duration_since(*ts) > Duration::from_secs(300) {
                g.recent_completions.pop_front();
            } else {
                break;
            }
        }
        let eta_sec = if g.recent_completions.len() >= 2 && g.done_count < total {
            let oldest = g.recent_completions.front().unwrap().0;
            let span = now.duration_since(oldest).as_secs_f64().max(1.0);
            let done_recent: u64 = g.recent_completions.iter().map(|(_, n)| *n).sum();
            if done_recent > 0 {
                let rate = done_recent as f64 / span;
                Some(((total - g.done_count) as f64 / rate).round() as u64)
            } else {
                None
            }
        } else {
            None
        };
        let wait_ms = g
            .until
            .and_then(|t| t.checked_duration_since(now))
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
            .max(g.pace_ms);
        let wait_msg = if wait_ms > 1500 {
            format!("Menunggu limit provider ({} dtk)", (wait_ms + 500) / 1000)
        } else {
            String::new()
        };
        TranslationProgress {
            done: g.done_count + g.error_count,
            total,
            elapsed_sec: now.duration_since(t_start).as_secs(),
            eta_sec,
            active_batches: g.active as u32,
            tokens_in: g.tokens_in,
            tokens_out: g.tokens_out,
            phase: g.phase.clone(),
            wait_msg,
            thinking_warn: g.nb >= 3 && (g.tokens_out as f64) > (g.exp_out as f64) * 2.5,
            batches: Vec::new(), // Avoid unused 4Hz cross-FFI marshaling
        }
    };
    f(snap);
}

#[derive(Clone)]
enum FixMode {
    Glossary,
    Lang { tgt: String },
}

pub async fn run_translation(
    storage: &Storage,
    client: &LlmClient,
    project_id: &str,
    api_key: &str,
    opts: RunOptions,
    cancel: CancellationToken,
    progress_cb: Option<Arc<dyn Fn(TranslationProgress) + Send + Sync>>,
    measurer: Option<&dyn TextMeasurer>,
) -> Result<TranslationSummary, RpgtlError> {
    if api_key.trim().is_empty() {
        return Err(RpgtlError::LlmFatal(ui_msg::NO_KEY.to_string()));
    }

    // Offload initial blocking SQLite reads/cleanup off Tokio's 2 async workers.
    let st_init = storage.clone();
    let pid_init = project_id.to_string();
    let cancel_init = cancel.clone();
    let (gcfg, meta, pcfg, all) = tokio::task::spawn_blocking(move || -> Result<_, RpgtlError> {
        let gcfg = st_init.load_global_config()?;
        let meta = st_init.get_project(&pid_init)?;
        let pcfg = st_init.load_project_config(&pid_init)?;
        st_init.skip_key_only_for_project_cancel(&pid_init, Some(&cancel_init))?;
        if cancel_init.is_cancelled() {
            return Ok((gcfg, meta, pcfg, Vec::new()));
        }
        let all = st_init.entries_for_project(&pid_init)?;
        Ok((gcfg, meta, pcfg, all))
    })
    .await
    .map_err(|e| RpgtlError::Io(e.to_string()))??;

    if cancel.is_cancelled() {
        return Ok(TranslationSummary {
            done: 0,
            error: 0,
            cached: 0,
            tokens_in: 0,
            tokens_out: 0,
            stopped: true,
        });
    }

    let req_ctx = Arc::new(
        PreparedRequestCtx::build(&gcfg, &meta.src, &meta.tgt, &pcfg.style)
            .map_err(LlmErrDetail::into_rpgtl_error)?,
    );
    let ecfg = eff_cfg_cow(&meta.msg_plugins, &pcfg);
    let cached_measurer = measurer.map(CachedTextMeasurer::new);
    let eff_measurer: Option<&dyn TextMeasurer> = cached_measurer
        .as_ref()
        .map(|m| m as &dyn TextMeasurer);

    let cats: Option<HashSet<String>> = opts.cats.map(|v| v.into_iter().collect());
    let only: Option<HashSet<i64>> = opts.only_ids.map(|v| v.into_iter().collect());

    let mut pos_map: HashMap<i64, usize> = HashMap::with_capacity(all.len());
    let mut tm: HashMap<String, (String, String)> = HashMap::new();
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    let mut g_idx: HashMap<&str, usize> = HashMap::new();
    let mut total_todo = 0u64;

    for (idx, e) in all.iter().enumerate() {
        if (idx & 255) == 0 && cancel.is_cancelled() {
            return Ok(TranslationSummary {
                done: 0,
                error: 0,
                cached: 0,
                tokens_in: 0,
                tokens_out: 0,
                stopped: true,
            });
        }
        pos_map.insert(e.id, idx);
        if e.original.chars().count() <= 120
            && !e.translation.trim().is_empty()
            && (e.status == "done" || e.status == "edited")
        {
            tm.entry(sim_norm(&e.original))
                .or_insert_with(|| (e.original.clone(), e.translation.clone()));
        }
        if matches!(e.status.as_str(), "pending" | "error" | "translating")
            && cats.as_ref().map_or(true, |c| c.contains(&e.category))
            && only.as_ref().map_or(true, |o| o.contains(&e.id))
        {
            total_todo += 1;
            if let Some(&gi) = g_idx.get(e.original.as_str()) {
                groups[gi].1.push(idx);
            } else {
                g_idx.insert(e.original.as_str(), groups.len());
                groups.push((e.original.clone(), vec![idx]));
            }
        }
    }

    let gl_raw = parse_glossary(&pcfg.glossary);
    let gl = GlossaryMatcher::new(&gl_raw);
    let cn = parse_notes(&pcfg.char_notes);

    let mut hit_updates: Vec<(i64, String, String, String, bool)> = Vec::new();
    let mut cands = Vec::with_capacity(groups.len());
    let mut mask_cache: HashMap<String, MaskedText> = HashMap::new();
    let mut unique_chars = 0usize;

    for (gi, (orig, idxs)) in groups.into_iter().enumerate() {
        if (gi & 127) == 0 && cancel.is_cancelled() {
            return Ok(TranslationSummary {
                done: 0,
                error: 0,
                cached: 0,
                tokens_in: 0,
                tokens_out: 0,
                stopped: true,
            });
        }
        if let Some(gl_to) = gl.exact_match(&orig) {
            for idx in idxs {
                let e = &all[idx];
                hit_updates.push((e.id, gl_to.to_string(), "done".to_string(), String::new(), false));
            }
            continue;
        }
        let sp = all[idxs[0]].speaker.as_str();
        let terms = if sp.is_empty() {
            gl.terms_for(&orig)
        } else {
            let mut combined = String::with_capacity(orig.len() + 1 + sp.len());
            combined.push_str(&orig);
            combined.push('\n');
            combined.push_str(sp);
            gl.terms_for(&combined)
        };
        let notes = notes_for(&cn, sp);
        let key = cache_key(&meta.src, &meta.tgt, &gcfg.model, &orig, &terms, &notes);
        cands.push((orig, idxs, terms, notes, key));
    }

    let keys: Vec<String> = cands.iter().map(|x| x.4.clone()).collect();
    let st_cache = storage.clone();
    let cancel_cache = cancel.clone();
    let cached_vals = tokio::task::spawn_blocking(move || {
        st_cache.cache_get_many_cancel(&keys, Some(&cancel_cache))
    })
    .await
    .map_err(|e| RpgtlError::Io(e.to_string()))??;

    if cancel.is_cancelled() {
        return Ok(TranslationSummary {
            done: 0,
            error: 0,
            cached: 0,
            tokens_in: 0,
            tokens_out: 0,
            stopped: true,
        });
    }

    // Filter TM entries lazily once per unique match rather than re-masking per candidate.
    let mut tm_clean_cache: HashMap<String, Option<(String, String)>> = HashMap::new();
    let mut units = Vec::new();
    let mut uid = 0i64;
    for (ci, ((orig, idxs, terms, notes, key), cached)) in
        cands.into_iter().zip(cached_vals.into_iter()).enumerate()
    {
        if (ci & 63) == 0 && cancel.is_cancelled() {
            return Ok(TranslationSummary {
                done: 0,
                error: 0,
                cached: 0,
                tokens_in: 0,
                tokens_out: 0,
                stopped: true,
            });
        }
        if let Some(c_txt) = cached {
            if cache_ok(&c_txt, &orig, &meta.tgt) {
                for idx in idxs {
                    let e = &all[idx];
                    hit_updates.push((e.id, c_txt.clone(), "done".to_string(), String::new(), false));
                }
                continue;
            }
        }
        let masked = mask_cache
            .entry(orig.clone())
            .or_insert_with(|| mask_text(&orig))
            .clone();
        unique_chars += masked.text.chars().count();

        let e0 = &all[idxs[0]];
        let p = *pos_map.get(&e0.id).unwrap_or(&0);
        let ctx: Vec<String> = if matches!(e0.category.as_str(), "dialog" | "scroll" | "choice") {
            all[p.saturating_sub(3)..p]
                .iter()
                .filter(|x| x.file == e0.file)
                .map(|x| {
                    let xm = mask_cache
                        .entry(x.original.clone())
                        .or_insert_with(|| mask_text(&x.original));
                    xm.text.chars().take(200).collect()
                })
                .collect()
        } else {
            Vec::new()
        };
        let similar = if orig.chars().count() <= 120 {
            let norm = sim_norm(&orig);
            if let Some((rf, rt)) = tm.get(&norm) {
                if rf != &orig {
                    let entry = tm_clean_cache.entry(norm).or_insert_with(|| {
                        if mask_text(rf).tokens.is_empty() && mask_text(rt).tokens.is_empty() {
                            Some((rf.chars().take(160).collect(), rt.chars().take(160).collect()))
                        } else {
                            None
                        }
                    });
                    entry.clone()
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        let mut limit: Option<(usize, usize)> = None;
        let mut max_chars = 0usize;
        let mut ents = Vec::with_capacity(idxs.len());
        for idx in idxs {
            let x = &all[idx];
            let pp = x.parsed_payload();
            if let Some(l) = limit_for(&pp.kind, &x.category, &pp.path, pp.has_face(), &ecfg, eff_measurer) {
                limit = Some(match limit {
                    Some((al, als)) => (al.min(l.line), als.min(l.lines)),
                    None => (l.line, l.lines),
                });
            }
            let lc = label_limit(&pp.kind, &x.category, &x.original, &pcfg);
            if lc > 0 && (max_chars == 0 || lc < max_chars) {
                max_chars = lc;
            }
            ents.push(x.clone());
        }
        // Derive `must` directly from already-matched `terms` (avoiding a second O(G) scan).
        let must = if e0.speaker.is_empty() {
            terms.clone()
        } else {
            let orig_low = orig.to_lowercase();
            terms
                .iter()
                .filter(|(a, _)| orig_low.contains(&a.to_lowercase()))
                .cloned()
                .collect()
        };
        units.push(WorkUnit {
            id: uid,
            key,
            masked,
            speaker: e0.speaker.clone(),
            entries: ents,
            terms,
            notes,
            must,
            similar,
            hint: None,
            limit,
            max_chars,
            ctx,
        });
        uid += 1;
    }

    let eff = if gcfg.auto {
        auto_tune_from_stats(units.len(), unique_chars, &gcfg)
    } else {
        TunedParams {
            batch_size: gcfg.batch_size.max(1) as usize,
            max_chars: gcfg.max_chars.max(200) as usize,
            concurrency: gcfg.concurrency.clamp(1, 12) as usize,
            delay_ms: gcfg.delay,
        }
    };

    let cached_count = hit_updates.len() as u64;
    if !hit_updates.is_empty() {
        let st_hits = storage.clone();
        tokio::task::spawn_blocking(move || st_hits.update_entries_batch(&hit_updates))
            .await
            .map_err(|e| RpgtlError::Io(e.to_string()))??;
    }

    let t_start = Instant::now();
    let gate = Arc::new(Mutex::new(SharedGate {
        until: None,
        next_slot: None,
        pace_ms: 0,
        cur_conc: eff.concurrency,
        max_conc: eff.concurrency,
        active: 0,
        ok_run: 0,
        tokens_in: 0,
        tokens_out: 0,
        exp_out: 0,
        nb: 0,
        done_count: cached_count,
        error_count: 0,
        streak: 0,
        next_bn: 0,
        phase: String::new(),
        recent_completions: VecDeque::new(),
        last_emit: t_start - Duration::from_secs(10),
    }));

    let unit_by_id: Arc<HashMap<i64, WorkUnit>> =
        Arc::new(units.iter().map(|u| (u.id, u.clone())).collect());
    let cur_text: Arc<Mutex<HashMap<i64, String>>> = Arc::new(Mutex::new(HashMap::new()));
    let gcfg_arc = Arc::new(gcfg.clone());
    let shared_client = Arc::new(client.clone_shared());
    let ctx_env = Arc::new(BatchCtx {
        client: Arc::clone(&shared_client),
        gcfg: Arc::clone(&gcfg_arc),
        req_ctx,
        api_key: Arc::new(api_key.to_string()),
        gate: Arc::clone(&gate),
        auto: gcfg.auto,
        split_sem: Arc::new(Semaphore::new(eff.concurrency.max(1))),
        cancel: cancel.clone(),
    });

    let mut batches_iter = make_batches(&units, eff.batch_size, eff.max_chars)
        .into_iter()
        .peekable();
    let mut fatal_err: Option<LlmErrDetail> = None;
    let mut cur_futures = tokio::task::JoinSet::new();

    loop {
        while fatal_err.is_none() && !cancel.is_cancelled() && batches_iter.peek().is_some() {
            let can_launch = {
                let g = gate.lock().unwrap();
                g.active < g.cur_conc
            };
            if !can_launch {
                break;
            }
            let batch = batches_iter.next().unwrap();
            let exp_out_batch: u64 = batch
                .iter()
                .map(|u| u.masked.text.chars().count() as u64 + 5)
                .sum();
            {
                let mut g = gate.lock().unwrap();
                g.active += 1;
                g.next_bn += 1;
            }
            let env = Arc::clone(&ctx_env);
            let gt = Arc::clone(&gate);
            let st_db = storage.clone();
            let cur_t = Arc::clone(&cur_text);
            let ub = Arc::clone(&unit_by_id);

            cur_futures.spawn(async move {
                let keep = Arc::new(Mutex::new(HashMap::new()));
                let why = Arc::new(Mutex::new(HashMap::new()));
                let drafts = Arc::new(Mutex::new(HashMap::new()));
                let budget = Arc::new(AtomicI32::new(12));
                let res = translate_batch(
                    batch,
                    env,
                    budget,
                    0,
                    Arc::clone(&keep),
                    why,
                    drafts,
                )
                .await;

                match res {
                    Ok(out) => {
                        let mut updates = Vec::new();
                        let mut cache_items = Vec::new();
                        let ok_len = out.ok.len();
                        let mut cur_entries = Vec::with_capacity(ok_len);
                        for (id, masked_tr) in out.ok {
                            if let Some(u) = ub.get(&id) {
                                let (_, full_tr) = unmask_full(&masked_tr, &u.masked);
                                cur_entries.push((id, masked_tr));
                                cache_items.push((u.key.clone(), full_tr.clone()));
                                for e in &u.entries {
                                    updates.push((
                                        e.id,
                                        full_tr.clone(),
                                        "done".to_string(),
                                        String::new(),
                                        false,
                                    ));
                                }
                            }
                        }
                        if !cur_entries.is_empty() {
                            let mut ct = cur_t.lock().unwrap();
                            for (id, masked_tr) in cur_entries {
                                ct.insert(id, masked_tr);
                            }
                        }
                        let mut fail_n = 0u64;
                        for (id, msg) in out.fail {
                            if let Some(u) = ub.get(&id) {
                                let draft_full = out.drafts.get(&id).and_then(|d| {
                                    if d.trim().is_empty() {
                                        None
                                    } else {
                                        Some(unmask_full(d, &u.masked).1)
                                    }
                                });
                                for e in &u.entries {
                                    let tr = if let Some(ref df) = draft_full {
                                        if e.status != "done" && e.status != "edited" {
                                            df.clone()
                                        } else {
                                            e.translation.clone()
                                        }
                                    } else {
                                        e.translation.clone()
                                    };
                                    updates.push((
                                        e.id,
                                        tr,
                                        "error".to_string(),
                                        msg.clone(),
                                        false,
                                    ));
                                    fail_n += 1;
                                }
                            }
                        }
                        let done_n = updates.len() as u64 - fail_n;
                        if !cache_items.is_empty() || !updates.is_empty() {
                            let db_res = tokio::task::spawn_blocking(move || {
                                st_db.cache_put_and_update_entries(&cache_items, &updates)
                            })
                            .await
                            .map_err(|e| LlmErrDetail::fatal(e.to_string()))?;
                            if let Err(dbe) = db_res {
                                return Err(LlmErrDetail::fatal(dbe.to_string()));
                            }
                        }
                        let mut g = gt.lock().unwrap();
                        g.active = g.active.saturating_sub(1);
                        g.exp_out += exp_out_batch;
                        g.nb += 1;
                        g.done_count += done_n;
                        g.error_count += fail_n;
                        g.recent_completions
                            .push_back((Instant::now(), done_n + fail_n));
                        g.streak = if ok_len > 0 { 0 } else { g.streak + 1 };
                        if g.streak >= 3 {
                            return Err(LlmErrDetail::fatal(ui_msg::TOO_MANY));
                        }
                        Ok(())
                    }
                    Err(e) => {
                        let saved: Vec<(i64, String)> = keep.lock().unwrap().drain().collect();
                        if !saved.is_empty() {
                            let mut updates = Vec::new();
                            let mut cache_items = Vec::new();
                            let mut saved_n = 0u64;
                            for (id, masked_tr) in saved {
                                if let Some(u) = ub.get(&id) {
                                    let (_, full_tr) = unmask_full(&masked_tr, &u.masked);
                                    cache_items.push((u.key.clone(), full_tr.clone()));
                                    for e in &u.entries {
                                        updates.push((
                                            e.id,
                                            full_tr.clone(),
                                            "done".to_string(),
                                            String::new(),
                                            false,
                                        ));
                                        saved_n += 1;
                                    }
                                }
                            }
                            if tokio::task::spawn_blocking(move || {
                                st_db.cache_put_and_update_entries(&cache_items, &updates)
                            })
                            .await
                            .is_ok_and(|r| r.is_ok())
                            {
                                let mut g = gt.lock().unwrap();
                                g.done_count += saved_n;
                            }
                        }
                        let mut g = gt.lock().unwrap();
                        g.active = g.active.saturating_sub(1);
                        Err(e)
                    }
                }
            });
            if eff.delay_ms > 0 && batches_iter.peek().is_some() {
                let _ = sleep_cancel(eff.delay_ms, &cancel).await;
            }
        }

        if let Some(joined) = cur_futures.join_next().await {
            if let Ok(Err(e)) = joined {
                if !e.aborted && fatal_err.is_none() {
                    fatal_err = Some(e);
                    cancel.cancel();
                }
            }
            emit_progress(&gate, total_todo, t_start, progress_cb.as_deref(), false);
        } else {
            break;
        }
    }

    while let Some(joined) = cur_futures.join_next().await {
        if let Ok(Err(e)) = joined {
            if !e.aborted && fatal_err.is_none() {
                fatal_err = Some(e);
                cancel.cancel();
            }
        }
    }

    if let Some(e) = fatal_err {
        client.sync_from_shared(&shared_client);
        return Err(e.into_rpgtl_error());
    }

    // Concurrent fix rounds (glossary + English/garbled cleanup)
    let fix_rounds = gcfg.fix_rounds.min(2);
    if fix_rounds > 0 && !cancel.is_cancelled() {
        let g_items: Vec<WorkUnit> = {
            let ct = cur_text.lock().unwrap();
            units
                .iter()
                .filter_map(|u| {
                    let prev = ct.get(&u.id)?;
                    let miss = gloss_miss(&u.must, prev);
                    if miss.is_empty() {
                        None
                    } else {
                        let list = miss
                            .iter()
                            .map(|(a, b)| format!("{a} -> {b}"))
                            .collect::<Vec<_>>()
                            .join("; ");
                        let mut nu = u.clone();
                        nu.hint = Some(format!(
                            "Your previous translation missed required glossary terms: {list}. Use them exactly."
                        ));
                        Some(nu)
                    }
                })
                .collect()
        };
        run_fix_pass(
            g_items,
            "Memeriksa glosarium · ",
            storage,
            &ctx_env,
            &cur_text,
            &unit_by_id,
            &eff,
            t_start,
            total_todo,
            progress_cb.clone(),
            FixMode::Glossary,
        )
        .await?;

        if meta.tgt != "en" {
            for _ in 0..fix_rounds {
                if cancel.is_cancelled() {
                    break;
                }
                let l_items: Vec<WorkUnit> = {
                    let ct = cur_text.lock().unwrap();
                    let t_lbl = lang_prompt_label(&meta.tgt);
                    units
                        .iter()
                        .filter_map(|u| {
                            let prev = ct.get(&u.id)?;
                            let (score, left) = lang_issues(prev, &u.masked.text, &meta.tgt);
                            if score == 0 {
                                return None;
                            }
                            let mut nu = u.clone();
                            nu.hint = Some(format!(
                                "Your previous translation was not fully {t_lbl}: it still had English or stray fragments ({}). This is fictional adult-game dialogue: translate every word faithfully into natural {t_lbl}, including slang and crude terms, using the usual local equivalents. Leave no English words, do not censor, skip or summarise, and do not add stray fragments such as \"_OS\".",
                                left.join(", ")
                            ));
                            Some(nu)
                        })
                        .collect()
                };
                if l_items.is_empty() {
                    break;
                }
                run_fix_pass(
                    l_items,
                    "Memeriksa bahasa · ",
                    storage,
                    &ctx_env,
                    &cur_text,
                    &unit_by_id,
                    &eff,
                    t_start,
                    total_todo,
                    progress_cb.clone(),
                    FixMode::Lang {
                        tgt: meta.tgt.clone(),
                    },
                )
                .await?;
            }
        }
    }

    client.sync_from_shared(&shared_client);
    emit_progress(&gate, total_todo, t_start, progress_cb.as_deref(), true);
    let g = gate.lock().unwrap();
    Ok(TranslationSummary {
        done: g.done_count,
        error: g.error_count,
        cached: cached_count,
        tokens_in: g.tokens_in,
        tokens_out: g.tokens_out,
        stopped: cancel.is_cancelled(),
    })
}

#[allow(clippy::too_many_arguments)]
async fn run_fix_pass(
    items: Vec<WorkUnit>,
    label: &str,
    storage: &Storage,
    ctx_env: &Arc<BatchCtx>,
    cur_text: &Arc<Mutex<HashMap<i64, String>>>,
    unit_by_id: &Arc<HashMap<i64, WorkUnit>>,
    eff: &TunedParams,
    t_start: Instant,
    total_todo: u64,
    progress_cb: Option<Arc<dyn Fn(TranslationProgress) + Send + Sync>>,
    mode: FixMode,
) -> Result<(), RpgtlError> {
    if items.is_empty() || ctx_env.cancel.is_cancelled() {
        return Ok(());
    }
    {
        let mut g = ctx_env.gate.lock().unwrap();
        g.phase = label.to_string();
        g.active = 0;
        g.streak = 0;
    }
    emit_progress(
        &ctx_env.gate,
        total_todo,
        t_start,
        progress_cb.as_deref(),
        true,
    );

    let mut batches_iter = make_batches_owned(items, eff.batch_size, eff.max_chars)
        .into_iter()
        .peekable();
    let mut join_set = tokio::task::JoinSet::new();
    let mut fatal_err: Option<LlmErrDetail> = None;

    loop {
        while fatal_err.is_none()
            && !ctx_env.cancel.is_cancelled()
            && batches_iter.peek().is_some()
        {
            let can_launch = {
                let g = ctx_env.gate.lock().unwrap();
                g.active < g.cur_conc
            };
            if !can_launch {
                break;
            }
            let batch = batches_iter.next().unwrap();
            {
                let mut g = ctx_env.gate.lock().unwrap();
                g.active += 1;
            }
            let env = Arc::clone(ctx_env);
            let st_db = storage.clone();
            let cur_t = Arc::clone(cur_text);
            let ub = Arc::clone(unit_by_id);
            let mode_c = mode.clone();
            join_set.spawn(async move {
                let keep = Arc::new(Mutex::new(HashMap::new()));
                let why = Arc::new(Mutex::new(HashMap::new()));
                let drafts = Arc::new(Mutex::new(HashMap::new()));
                let budget = Arc::new(AtomicI32::new(12));
                let res = translate_batch(batch, Arc::clone(&env), budget, 0, keep, why, drafts).await;
                match res {
                    Ok(out) => {
                        let mut updates = Vec::new();
                        let mut cache_items = Vec::new();
                        let mut accepted = 0usize;
                        {
                            let mut ct = cur_t.lock().unwrap();
                            for (id, t) in out.ok {
                                let Some(u) = ub.get(&id) else {
                                    continue;
                                };
                                let Some(prev) = ct.get(&id) else {
                                    continue;
                                };
                                let improved = match mode_c {
                                    FixMode::Glossary => {
                                        gloss_miss_count(&u.must, &t)
                                            < gloss_miss_count(&u.must, prev)
                                    }
                                    FixMode::Lang { ref tgt } => {
                                        lang_score(&t, &u.masked.text, tgt)
                                            < lang_score(prev, &u.masked.text, tgt)
                                    }
                                };
                                if !improved {
                                    continue;
                                }
                                accepted += 1;
                                ct.insert(id, t.clone());
                                let (_, full_tr) = unmask_full(&t, &u.masked);
                                cache_items.push((u.key.clone(), full_tr.clone()));
                                for e in &u.entries {
                                    updates.push((
                                        e.id,
                                        full_tr.clone(),
                                        "done".to_string(),
                                        String::new(),
                                        false,
                                    ));
                                }
                            }
                        }
                        if !cache_items.is_empty() || !updates.is_empty() {
                            let db_res = tokio::task::spawn_blocking(move || {
                                st_db.cache_put_and_update_entries(&cache_items, &updates)
                            })
                            .await
                            .map_err(|e| LlmErrDetail::fatal(e.to_string()))?;
                            if let Err(dbe) = db_res {
                                return Err(LlmErrDetail::fatal(dbe.to_string()));
                            }
                        }
                        let mut g = env.gate.lock().unwrap();
                        g.active = g.active.saturating_sub(1);
                        g.streak = if accepted > 0 { 0 } else { g.streak + 1 };
                        Ok(())
                    }
                    Err(e) => {
                        let mut g = env.gate.lock().unwrap();
                        g.active = g.active.saturating_sub(1);
                        Err(e)
                    }
                }
            });
            if eff.delay_ms > 0 && batches_iter.peek().is_some() {
                let _ = sleep_cancel(eff.delay_ms, &ctx_env.cancel).await;
            }
        }
        if let Some(joined) = join_set.join_next().await {
            if let Ok(Err(e)) = joined {
                if e.fatal && fatal_err.is_none() {
                    fatal_err = Some(e);
                    ctx_env.cancel.cancel();
                }
            }
            emit_progress(
                &ctx_env.gate,
                total_todo,
                t_start,
                progress_cb.as_deref(),
                false,
            );
        } else {
            break;
        }
    }
    while let Some(joined) = join_set.join_next().await {
        if let Ok(Err(e)) = joined {
            if e.fatal && fatal_err.is_none() {
                fatal_err = Some(e);
                ctx_env.cancel.cancel();
            }
        }
    }
    if let Some(e) = fatal_err {
        return Err(e.into_rpgtl_error());
    }
    Ok(())
}

pub async fn retranslate_entry(
    storage: &Storage,
    client: &LlmClient,
    project_id: &str,
    entry_id: i64,
    api_key: &str,
    measurer: Option<&dyn TextMeasurer>,
) -> Result<String, RpgtlError> {
    let st_r = storage.clone();
    let pid_r = project_id.to_string();
    let (gcfg, meta, pcfg, e) = tokio::task::spawn_blocking(move || -> Result<_, RpgtlError> {
        let gcfg = st_r.load_global_config()?;
        let meta = st_r.get_project(&pid_r)?;
        let pcfg = st_r.load_project_config(&pid_r)?;
        let e = st_r
            .get_entry_by_id(&pid_r, entry_id)?
            .ok_or_else(|| RpgtlError::InvalidInput("Entri tidak ditemukan".to_string()))?;
        Ok((gcfg, meta, pcfg, e))
    })
    .await
    .map_err(|e| RpgtlError::Io(e.to_string()))??;

    let req_ctx = Arc::new(
        PreparedRequestCtx::build(&gcfg, &meta.src, &meta.tgt, &pcfg.style)
            .map_err(LlmErrDetail::into_rpgtl_error)?,
    );
    let ecfg = eff_cfg_cow(&meta.msg_plugins, &pcfg);
    let gl_raw = parse_glossary(&pcfg.glossary);
    let gl = GlossaryMatcher::new(&gl_raw);
    let cn = parse_notes(&pcfg.char_notes);
    let terms = if e.speaker.is_empty() {
        gl.terms_for(&e.original)
    } else {
        gl.terms_for(&format!("{}\n{}", e.original, e.speaker))
    };
    let notes = notes_for(&cn, &e.speaker);
    let key = cache_key(&meta.src, &meta.tgt, &gcfg.model, &e.original, &terms, &notes);
    let masked = mask_text(&e.original);
    let pp = e.parsed_payload();
    let lim = limit_for(&pp.kind, &e.category, &pp.path, pp.has_face(), &ecfg, measurer)
        .map(|l| (l.line, l.lines));
    let must = gl.terms_for(&masked.text);
    let u0 = WorkUnit {
        id: 0,
        key: key.clone(),
        masked: masked.clone(),
        speaker: e.speaker.clone(),
        entries: vec![e],
        terms,
        notes,
        must,
        similar: None,
        hint: None,
        limit: lim,
        max_chars: 0,
        ctx: vec![],
    };

    let shared_client = Arc::new(client.clone_shared());
    let gate = Arc::new(Mutex::new(SharedGate {
        until: None,
        next_slot: None,
        pace_ms: 0,
        cur_conc: 1,
        max_conc: 1,
        active: 0,
        ok_run: 0,
        tokens_in: 0,
        tokens_out: 0,
        exp_out: 0,
        nb: 0,
        done_count: 0,
        error_count: 0,
        streak: 0,
        next_bn: 0,
        phase: String::new(),
        recent_completions: VecDeque::new(),
        last_emit: Instant::now(),
    }));
    let ctx_env = Arc::new(BatchCtx {
        client: Arc::clone(&shared_client),
        gcfg: Arc::new(gcfg),
        req_ctx,
        api_key: Arc::new(api_key.to_string()),
        gate,
        auto: false,
        split_sem: Arc::new(Semaphore::new(1)),
        cancel: CancellationToken::new(),
    });
    let res = translate_batch(
        vec![u0],
        ctx_env,
        Arc::new(AtomicI32::new(12)),
        0,
        Arc::new(Mutex::new(HashMap::new())),
        Arc::new(Mutex::new(HashMap::new())),
        Arc::new(Mutex::new(HashMap::new())),
    )
    .await
    .map_err(LlmErrDetail::into_rpgtl_error)?;
    client.sync_from_shared(&shared_client);

    let Some(masked_tr) = res.ok.get(&0) else {
        let msg = res
            .fail
            .get(&0)
            .cloned()
            .unwrap_or_else(|| ui_msg::BAD_JSON.to_string());
        return Err(RpgtlError::LlmTransient(msg));
    };
    let (_, full_tr) = unmask_full(masked_tr, &masked);
    let st_w = storage.clone();
    let full_c = full_tr.clone();
    tokio::task::spawn_blocking(move || {
        st_w.cache_put_and_update_entries(
            &[(key, full_c.clone())],
            &[(entry_id, full_c, "done".to_string(), String::new(), false)],
        )
    })
    .await
    .map_err(|e| RpgtlError::Io(e.to_string()))??;
    Ok(full_tr)
}

pub fn mark_retranslate(
    storage: &Storage,
    project_id: &str,
    ids: &[i64],
) -> Result<(u64, u64), RpgtlError> {
    if ids.is_empty() {
        return Ok((0, 0));
    }
    let gcfg = storage.load_global_config()?;
    let meta = storage.get_project(project_id)?;
    let pcfg = storage.load_project_config(project_id)?;
    let gl_raw = parse_glossary(&pcfg.glossary);
    let gl = GlossaryMatcher::new(&gl_raw);
    let cn = parse_notes(&pcfg.char_notes);
    let rows = storage.entries_by_ids(project_id, ids)?;
    let mut keys = HashSet::new();
    let mut updates = Vec::with_capacity(rows.len());
    for e in rows {
        let terms = if e.speaker.is_empty() {
            gl.terms_for(&e.original)
        } else {
            gl.terms_for(&format!("{}\n{}", e.original, e.speaker))
        };
        let notes = notes_for(&cn, &e.speaker);
        keys.insert(cache_key(
            &meta.src,
            &meta.tgt,
            &gcfg.model,
            &e.original,
            &terms,
            &notes,
        ));
        updates.push((
            e.id,
            e.translation,
            "error".to_string(),
            ui_msg::MARK.to_string(),
            false,
        ));
    }
    let kvec: Vec<String> = keys.into_iter().collect();
    storage.cache_delete_and_update_entries(&kvec, &updates)?;
    Ok((updates.len() as u64, kvec.len() as u64))
}
