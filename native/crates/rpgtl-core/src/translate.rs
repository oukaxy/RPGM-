use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;

use crate::config::{eff_cfg, ui_msg, GlobalConfig, ProjectConfig};
use crate::error::{LlmErrDetail, RpgtlError};
use crate::glossary::{notes_for, parse_glossary, parse_notes, sim_norm, terms_for};
use crate::llm::{build_messages, lang_prompt_label, parse_json_loose, sleep_cancel, to_id_text_list, with_retry, LlmClient, PromptUnit};
use crate::storage::{sha256_hex, EntryRecord, Storage};
use crate::text::{
    code_problem, label_limit, len_off, limit_for, mask_text, num_diff, unmask_full, MaskedText,
    TextMeasurer,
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
    let mut s = format!("{src}|{tgt}|{model}|{original}");
    if !terms.is_empty() {
        let g = terms
            .iter()
            .map(|(a, b)| format!("{a}={b}"))
            .collect::<Vec<_>>()
            .join(";");
        s.push_str("|g:");
        s.push_str(&g);
    }
    if !notes.is_empty() {
        let n = notes
            .iter()
            .map(|(a, b)| format!("{a}={b}"))
            .collect::<Vec<_>>()
            .join(";");
        s.push_str("|n:");
        s.push_str(&n);
    }
    sha256_hex(&s)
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
    let low = t.to_lowercase();
    must.iter()
        .filter(|(_, b)| !low.contains(&b.to_lowercase()))
        .cloned()
        .collect()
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
        return Some(format!("Ada kata bahasa asing (Prancis/Spanyol/Portugis/dll) yang muncul: {sample}"));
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
            if src == "ja" || src == "zh" || ((src == "auto" || src == "all") && e.source() == "ja") {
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
    let in_tok = (body + items as f64 * 15.0 + batches as f64 * (400.0 + (pcfg.style.chars().count() as f64 / 3.5).ceil())).round() as u64;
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

struct SharedGate {
    until: Option<Instant>,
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
    act_batches: HashMap<u64, (u32, Instant, String)>,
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

fn translate_batch<'a>(
    units: Vec<WorkUnit>,
    client: Arc<LlmClient>,
    gcfg: Arc<GlobalConfig>,
    api_key: Arc<String>,
    src: Arc<String>,
    tgt: Arc<String>,
    style: Arc<String>,
    gate: Arc<Mutex<SharedGate>>,
    auto: bool,
    cancel: CancellationToken,
    budget: Arc<Mutex<i32>>,
    keep: Arc<Mutex<HashMap<i64, String>>>,
    why: Arc<Mutex<HashMap<i64, String>>>,
    drafts: Arc<Mutex<HashMap<i64, String>>>,
) -> Pin<Box<dyn Future<Output = Result<BatchOut, LlmErrDetail>> + Send + 'a>> {
    Box::pin(async move {
        if cancel.is_cancelled() {
            return Err(LlmErrDetail::aborted());
        }
        let ctx = units.first().map(|u| u.ctx.clone()).unwrap_or_default();
        let prompt_units: Vec<PromptUnit> = units.iter().map(WorkUnit::to_prompt).collect();
        let msgs = build_messages(&src, &tgt, &prompt_units, &ctx, &style);

        let resp = with_retry(4, 1000, 60_000, &cancel, || {
            let client = client.clone();
            let gcfg = gcfg.clone();
            let api_key = api_key.clone();
            let msgs = msgs.clone();
            let gate = gate.clone();
            let cancel = cancel.clone();
            async move {
                let wait_ms = {
                    let g = gate.lock().unwrap();
                    let u = g
                        .until
                        .and_then(|t| t.checked_duration_since(Instant::now()))
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    u.max(g.pace_ms)
                };
                if wait_ms > 0 {
                    sleep_cancel(wait_ms, &cancel).await?;
                }
                match client.chat(&gcfg, &api_key, &msgs, &cancel).await {
                    Ok(r) => {
                        let mut g = gate.lock().unwrap();
                        g.pace_ms = if g.pace_ms < 150 { 0 } else { g.pace_ms / 2 };
                        if auto {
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
                            let mut g = gate.lock().unwrap();
                            if auto {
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
                let mut g = gate.lock().unwrap();
                g.tokens_in += r.usage.prompt_tokens;
                g.tokens_out += r.usage.completion_tokens;
                r
            }
            Err(e) => {
                if e.fatal || e.aborted {
                    return Err(e);
                }
                if let Some(ref u) = e.usage {
                    let mut g = gate.lock().unwrap();
                    g.tokens_in += u.prompt_tokens;
                    g.tokens_out += u.completion_tokens;
                }
                let can_split = e.split && units.len() > 1 && {
                    let mut b = budget.lock().unwrap();
                    if *b > 0 {
                        *b -= 1;
                        true
                    } else {
                        false
                    }
                };
                if can_split {
                    let mid = units.len() / 2;
                    let left = units[..mid].to_vec();
                    let right = units[mid..].to_vec();
                    let (ra, rb) = tokio::join!(
                        translate_batch(
                            left, client.clone(), gcfg.clone(), api_key.clone(), src.clone(), tgt.clone(),
                            style.clone(), gate.clone(), auto, cancel.clone(),
                            budget.clone(), keep.clone(), why.clone(), drafts.clone()
                        ),
                        translate_batch(
                            right, client, gcfg, api_key, src, tgt,
                            style, gate, auto, cancel, budget, keep, why, drafts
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
                    return Ok(BatchOut { ok, fail, drafts: draft_out });
                }
                let mut fail = HashMap::new();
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

        for (id, raw_txt) in pairs {
            if ok.contains_key(&id) {
                continue;
            }
            let Some(u) = unit_map.get(&id) else {
                continue;
            };
            let txt = fix_kana(&raw_txt);
            if let Some(bad) = check_translation(&u.masked.text, &u.masked, &txt) {
                why.lock().unwrap().insert(id, bad);
                if !txt.trim().is_empty() {
                    drafts.lock().unwrap().insert(id, txt);
                }
            } else {
                keep.lock().unwrap().entry(id).or_insert_with(|| txt.clone());
                ok.insert(id, txt);
            }
        }

        let missing: Vec<WorkUnit> = units.iter().filter(|u| !ok.contains_key(&u.id)).cloned().collect();
        if missing.is_empty() {
            return Ok(BatchOut { ok, fail, drafts: draft_out });
        }
        if units.len() == 1 {
            let id = units[0].id;
            let msg = why
                .lock()
                .unwrap()
                .get(&id)
                .cloned()
                .unwrap_or_else(|| ui_msg::BAD_JSON.to_string());
            if let Some(d) = drafts.lock().unwrap().get(&id).cloned() {
                draft_out.insert(id, d);
            }
            fail.insert(id, msg);
            return Ok(BatchOut { ok, fail, drafts: draft_out });
        }

        let parts = if missing.len() < units.len() {
            vec![missing]
        } else {
            let mid = units.len() / 2;
            vec![units[..mid].to_vec(), units[mid..].to_vec()]
        };
        for part in parts {
            let sub = translate_batch(
                part,
                client.clone(),
                gcfg.clone(),
                api_key.clone(),
                src.clone(),
                tgt.clone(),
                style.clone(),
                gate.clone(),
                auto,
                cancel.clone(),
                budget.clone(),
                keep.clone(),
                why.clone(),
                drafts.clone(),
            )
            .await?;
            ok.extend(sub.ok);
            fail.extend(sub.fail);
            draft_out.extend(sub.drafts);
        }
        Ok(BatchOut { ok, fail, drafts: draft_out })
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
        let batches: Vec<BatchProgress> = g
            .act_batches
            .iter()
            .take(8)
            .map(|(&bn, (cnt, t0, ph))| BatchProgress {
                batch_no: bn,
                count: *cnt,
                phase: ph.clone(),
                elapsed_sec: now.duration_since(*t0).as_secs(),
            })
            .collect();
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
            batches,
        }
    };
    f(snap);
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
    let gcfg = storage.load_global_config()?;
    let meta = storage.get_project(project_id)?;
    let pcfg = storage.load_project_config(project_id)?;
    let ecfg = eff_cfg(&meta.msg_plugins, &pcfg);

    storage.skip_key_only_for_project(project_id)?;
    let all = storage.entries_for_project(project_id)?;
    let cats: Option<HashSet<String>> = opts.cats.map(|v| v.into_iter().collect());
    let only: Option<HashSet<i64>> = opts.only_ids.map(|v| v.into_iter().collect());
    let todo: Vec<EntryRecord> = all
        .iter()
        .filter(|e| {
            matches!(e.status.as_str(), "pending" | "error" | "translating")
                && cats.as_ref().map_or(true, |c| c.contains(&e.category))
                && only.as_ref().map_or(true, |o| o.contains(&e.id))
        })
        .cloned()
        .collect();

    let total_todo = todo.len() as u64;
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

    let eff = if gcfg.auto {
        auto_tune(&todo, &gcfg)
    } else {
        TunedParams {
            batch_size: gcfg.batch_size.max(1) as usize,
            max_chars: gcfg.max_chars.max(200) as usize,
            concurrency: gcfg.concurrency.clamp(1, 12) as usize,
            delay_ms: gcfg.delay,
        }
    };

    let gl = parse_glossary(&pcfg.glossary);
    let cn = parse_notes(&pcfg.char_notes);
    let pos_map: HashMap<i64, usize> = all.iter().enumerate().map(|(i, e)| (e.id, i)).collect();

    let mut tm: HashMap<String, (String, String)> = HashMap::new();
    for e in &all {
        if e.original.chars().count() <= 120
            && !e.translation.trim().is_empty()
            && (e.status == "done" || e.status == "edited")
        {
            tm.entry(sim_norm(&e.original))
                .or_insert_with(|| (e.original.clone(), e.translation.clone()));
        }
    }

    let mut groups: Vec<(String, Vec<EntryRecord>)> = Vec::new();
    let mut g_idx: HashMap<String, usize> = HashMap::new();
    for e in todo {
        if let Some(&idx) = g_idx.get(&e.original) {
            groups[idx].1.push(e);
        } else {
            g_idx.insert(e.original.clone(), groups.len());
            groups.push((e.original.clone(), vec![e]));
        }
    }

    let mut units = Vec::new();
    let mut hit_updates: Vec<(i64, String, String, String, bool)> = Vec::new();
    let mut cands = Vec::new();
    for (orig, ents) in groups {
        if let Some((_, gl_to)) = gl.iter().find(|(a, _)| a.eq_ignore_ascii_case(orig.trim())) {
            for e in ents {
                hit_updates.push((e.id, gl_to.clone(), "done".to_string(), String::new(), false));
            }
            continue;
        }
        let sp = ents[0].speaker.clone();
        let terms = terms_for(&gl, &format!("{orig}\n{sp}"));
        let notes = notes_for(&cn, &sp);
        let key = cache_key(&meta.src, &meta.tgt, &gcfg.model, &orig, &terms, &notes);
        cands.push((orig, ents, terms, notes, key));
    }

    let keys: Vec<String> = cands.iter().map(|x| x.4.clone()).collect();
    let cached_vals = storage.cache_get_many(&keys)?;
    let mut uid = 0i64;
    for ((orig, ents, terms, notes, key), cached) in cands.into_iter().zip(cached_vals.into_iter()) {
        if let Some(c_txt) = cached {
            if cache_ok(&c_txt, &orig, &meta.tgt) {
                for e in ents {
                    hit_updates.push((e.id, c_txt.clone(), "done".to_string(), String::new(), false));
                }
                continue;
            }
        }
        let masked = mask_text(&orig);
        let e0 = &ents[0];
        let p = *pos_map.get(&e0.id).unwrap_or(&0);
        let ctx: Vec<String> = if matches!(e0.category.as_str(), "dialog" | "scroll" | "choice") {
            all[p.saturating_sub(3)..p]
                .iter()
                .filter(|x| x.file == e0.file)
                .map(|x| mask_text(&x.original).text.chars().take(200).collect())
                .collect()
        } else {
            Vec::new()
        };
        let similar = if orig.chars().count() <= 120 {
            tm.get(&sim_norm(&orig)).and_then(|(rf, rt)| {
                if rf != &orig && mask_text(rf).tokens.is_empty() && mask_text(rt).tokens.is_empty() {
                    Some((
                        rf.chars().take(160).collect(),
                        rt.chars().take(160).collect(),
                    ))
                } else {
                    None
                }
            })
        } else {
            None
        };
        let limit = ents
            .iter()
            .filter_map(|x| limit_for(&x.kind(), &x.category, &x.path(), x.has_face(), &ecfg, measurer))
            .fold(None, |acc: Option<(usize, usize)>, l| {
                Some(match acc {
                    Some((al, als)) => (al.min(l.line), als.min(l.lines)),
                    None => (l.line, l.lines),
                })
            });
        let max_chars = ents
            .iter()
            .map(|x| label_limit(&x.kind(), &x.category, &x.original, &pcfg))
            .filter(|&v| v > 0)
            .min()
            .unwrap_or(0);
        let must = terms_for(&gl, &orig);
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

    let cached_count = hit_updates.len() as u64;
    if !hit_updates.is_empty() {
        storage.update_entries_batch(&hit_updates)?;
    }

    let t_start = Instant::now();
    let gate = Arc::new(Mutex::new(SharedGate {
        until: None,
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
        act_batches: HashMap::new(),
        next_bn: 0,
        phase: String::new(),
        recent_completions: VecDeque::new(),
        last_emit: t_start - Duration::from_secs(10),
    }));

    let unit_by_id: HashMap<i64, WorkUnit> = units.iter().map(|u| (u.id, u.clone())).collect();
    let cur_text: Arc<Mutex<HashMap<i64, String>>> = Arc::new(Mutex::new(HashMap::new()));
    let gcfg_arc = Arc::new(gcfg.clone());
    let api_arc = Arc::new(api_key.to_string());
    let src_arc = Arc::new(meta.src.clone());
    let tgt_arc = Arc::new(meta.tgt.clone());
    let style_arc = Arc::new(pcfg.style.clone());
    let shared_client = Arc::new(client.clone_shared());
    let batches = make_batches(&units, eff.batch_size, eff.max_chars);

    let mut fatal_err: Option<LlmErrDetail> = None;
    let mut b_idx = 0usize;
    let mut cur_futures = tokio::task::JoinSet::new();

    loop {
        while fatal_err.is_none() && !cancel.is_cancelled() && b_idx < batches.len() {
            let can_launch = {
                let g = gate.lock().unwrap();
                g.active < g.cur_conc
            };
            if !can_launch {
                break;
            }
            let batch = batches[b_idx].clone();
            b_idx += 1;
            let bn = {
                let mut g = gate.lock().unwrap();
                g.active += 1;
                g.next_bn += 1;
                let bn = g.next_bn;
                g.act_batches.insert(bn, (batch.len() as u32, Instant::now(), "menerjemahkan".to_string()));
                bn
            };
            let sc = shared_client.clone();
            let gc = gcfg_arc.clone();
            let ak = api_arc.clone();
            let sr = src_arc.clone();
            let tg = tgt_arc.clone();
            let st_s = style_arc.clone();
            let gt = gate.clone();
            let ct = cancel.clone();
            let st_db = storage.clone();
            let cur_t = cur_text.clone();
            let ub = unit_by_id.clone();
            let auto = gcfg.auto;

            cur_futures.spawn(async move {
                let keep = Arc::new(Mutex::new(HashMap::new()));
                let why = Arc::new(Mutex::new(HashMap::new()));
                let drafts = Arc::new(Mutex::new(HashMap::new()));
                let budget = Arc::new(Mutex::new(12i32));
                let res = translate_batch(
                    batch.clone(),
                    sc,
                    gc,
                    ak,
                    sr,
                    tg,
                    st_s,
                    gt.clone(),
                    auto,
                    ct,
                    budget,
                    keep.clone(),
                    why,
                    drafts,
                )
                .await;

                match res {
                    Ok(out) => {
                        let mut updates = Vec::new();
                        let mut cache_items = Vec::new();
                        let ok_len = out.ok.len();
                        for (id, masked_tr) in out.ok {
                            if let Some(u) = ub.get(&id) {
                                let (_, full_tr) = unmask_full(&masked_tr, &u.masked);
                                cur_t.lock().unwrap().insert(id, masked_tr);
                                cache_items.push((u.key.clone(), full_tr.clone()));
                                for e in &u.entries {
                                    updates.push((e.id, full_tr.clone(), "done".to_string(), String::new(), false));
                                }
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
                                    updates.push((e.id, tr, "error".to_string(), msg.clone(), false));
                                    fail_n += 1;
                                }
                            }
                        }
                        let done_n = updates.len() as u64 - fail_n;
                        if !cache_items.is_empty() {
                            if let Err(dbe) = st_db.cache_put_many(&cache_items) {
                                return Err(LlmErrDetail::fatal(dbe.to_string()));
                            }
                        }
                        if !updates.is_empty() {
                            if let Err(dbe) = st_db.update_entries_batch(&updates) {
                                return Err(LlmErrDetail::fatal(dbe.to_string()));
                            }
                        }
                        let mut g = gt.lock().unwrap();
                        g.active = g.active.saturating_sub(1);
                        g.act_batches.remove(&bn);
                        g.exp_out += batch.iter().map(|u| u.masked.text.chars().count() as u64 + 5).sum::<u64>();
                        g.nb += 1;
                        g.done_count += done_n;
                        g.error_count += fail_n;
                        g.recent_completions.push_back((Instant::now(), done_n + fail_n));
                        g.streak = if ok_len > 0 { 0 } else { g.streak + 1 };
                        if g.streak >= 3 {
                            return Err(LlmErrDetail::fatal(ui_msg::TOO_MANY));
                        }
                        Ok(())
                    }
                    Err(e) => {
                        // Flush any entries that succeeded before abort/fatal error.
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
                                        updates.push((e.id, full_tr.clone(), "done".to_string(), String::new(), false));
                                        saved_n += 1;
                                    }
                                }
                            }
                            if st_db.cache_put_many(&cache_items).is_ok()
                                && st_db.update_entries_batch(&updates).is_ok()
                            {
                                let mut g = gt.lock().unwrap();
                                g.done_count += saved_n;
                            }
                        }
                        let mut g = gt.lock().unwrap();
                        g.active = g.active.saturating_sub(1);
                        g.act_batches.remove(&bn);
                        Err(e)
                    }
                }
            });
            if eff.delay_ms > 0 && b_idx < batches.len() {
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

    // Drain any remaining tasks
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

    // Fix rounds (glossary + English/garbled cleanup)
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
            &shared_client,
            &gcfg_arc,
            &api_arc,
            &src_arc,
            &tgt_arc,
            &style_arc,
            &gate,
            &cancel,
            &cur_text,
            &unit_by_id,
            &eff,
            gcfg.auto,
            t_start,
            total_todo,
            progress_cb.as_deref(),
            |u, t, prev| gloss_miss(&u.must, t).len() < gloss_miss(&u.must, prev).len(),
        )
        .await?;

        if meta.tgt != "en" {
            for _ in 0..fix_rounds {
                if cancel.is_cancelled() {
                    break;
                }
                let l_items: Vec<WorkUnit> = {
                    let ct = cur_text.lock().unwrap();
                    units
                        .iter()
                        .filter_map(|u| {
                            let prev = ct.get(&u.id)?;
                            if lang_score(prev, &u.masked.text, &meta.tgt) == 0 {
                                return None;
                            }
                            let mut left = english_left(prev, &meta.tgt, &u.masked.text);
                            left.extend(garbled(prev, &u.masked.text));
                            left.truncate(6);
                            let t_lbl = lang_prompt_label(&meta.tgt);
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
                let tgt_cmp = meta.tgt.clone();
                run_fix_pass(
                    l_items,
                    "Memeriksa bahasa · ",
                    storage,
                    &shared_client,
                    &gcfg_arc,
                    &api_arc,
                    &src_arc,
                    &tgt_arc,
                    &style_arc,
                    &gate,
                    &cancel,
                    &cur_text,
                    &unit_by_id,
                    &eff,
                    gcfg.auto,
                    t_start,
                    total_todo,
                    progress_cb.as_deref(),
                    move |u, t, prev| {
                        lang_score(t, &u.masked.text, &tgt_cmp) < lang_score(prev, &u.masked.text, &tgt_cmp)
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
async fn run_fix_pass<F>(
    items: Vec<WorkUnit>,
    label: &str,
    storage: &Storage,
    client: &Arc<LlmClient>,
    gcfg: &Arc<GlobalConfig>,
    api_key: &Arc<String>,
    src: &Arc<String>,
    tgt: &Arc<String>,
    style: &Arc<String>,
    gate: &Arc<Mutex<SharedGate>>,
    cancel: &CancellationToken,
    cur_text: &Arc<Mutex<HashMap<i64, String>>>,
    unit_by_id: &HashMap<i64, WorkUnit>,
    eff: &TunedParams,
    auto: bool,
    t_start: Instant,
    total_todo: u64,
    progress_cb: Option<&(dyn Fn(TranslationProgress) + Send + Sync)>,
    better: F,
) -> Result<(), RpgtlError>
where
    F: Fn(&WorkUnit, &str, &str) -> bool,
{
    if items.is_empty() || cancel.is_cancelled() {
        return Ok(());
    }
    {
        let mut g = gate.lock().unwrap();
        g.phase = label.to_string();
    }
    emit_progress(gate, total_todo, t_start, progress_cb, true);
    for batch in make_batches(&items, eff.batch_size, eff.max_chars) {
        if cancel.is_cancelled() {
            break;
        }
        let keep = Arc::new(Mutex::new(HashMap::new()));
        let why = Arc::new(Mutex::new(HashMap::new()));
        let drafts = Arc::new(Mutex::new(HashMap::new()));
        let budget = Arc::new(Mutex::new(12i32));
        match translate_batch(
            batch,
            client.clone(),
            gcfg.clone(),
            api_key.clone(),
            src.clone(),
            tgt.clone(),
            style.clone(),
            gate.clone(),
            auto,
            cancel.clone(),
            budget,
            keep,
            why,
            drafts,
        )
        .await
        {
            Ok(out) => {
                let mut updates = Vec::new();
                let mut cache_items = Vec::new();
                for (id, t) in out.ok {
                    let Some(u) = unit_by_id.get(&id) else {
                        continue;
                    };
                    let prev = cur_text.lock().unwrap().get(&id).cloned();
                    let Some(prev) = prev else {
                        continue;
                    };
                    if !better(u, &t, &prev) {
                        continue;
                    }
                    cur_text.lock().unwrap().insert(id, t.clone());
                    let (_, full_tr) = unmask_full(&t, &u.masked);
                    cache_items.push((u.key.clone(), full_tr.clone()));
                    for e in &u.entries {
                        updates.push((e.id, full_tr.clone(), "done".to_string(), String::new(), false));
                    }
                }
                if !cache_items.is_empty() {
                    storage.cache_put_many(&cache_items)?;
                }
                if !updates.is_empty() {
                    storage.update_entries_batch(&updates)?;
                }
            }
            Err(e) if e.fatal => {
                cancel.cancel();
                return Err(e.into_rpgtl_error());
            }
            Err(_) => {}
        }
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
    let gcfg = storage.load_global_config()?;
    let meta = storage.get_project(project_id)?;
    let pcfg = storage.load_project_config(project_id)?;
    let ecfg = eff_cfg(&meta.msg_plugins, &pcfg);
    let e = storage
        .get_entry_by_id(project_id, entry_id)?
        .ok_or_else(|| RpgtlError::InvalidInput("Entri tidak ditemukan".to_string()))?;

    let gl = parse_glossary(&pcfg.glossary);
    let cn = parse_notes(&pcfg.char_notes);
    let terms = terms_for(&gl, &format!("{}\n{}", e.original, e.speaker));
    let notes = notes_for(&cn, &e.speaker);
    let key = cache_key(&meta.src, &meta.tgt, &gcfg.model, &e.original, &terms, &notes);
    let masked = mask_text(&e.original);
    let lim = limit_for(&e.kind(), &e.category, &e.path(), e.has_face(), &ecfg, measurer).map(|l| (l.line, l.lines));
    let u0 = WorkUnit {
        id: 0,
        key: key.clone(),
        masked: masked.clone(),
        speaker: e.speaker.clone(),
        entries: vec![e],
        terms,
        notes,
        must: terms_for(&gl, &masked.text),
        similar: None,
        hint: None,
        limit: lim,
        max_chars: 0,
        ctx: vec![],
    };

    let shared_client = Arc::new(client.clone_shared());
    let gate = Arc::new(Mutex::new(SharedGate {
        until: None,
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
        act_batches: HashMap::new(),
        next_bn: 0,
        phase: String::new(),
        recent_completions: VecDeque::new(),
        last_emit: Instant::now(),
    }));
    let cancel = CancellationToken::new();
    let res = translate_batch(
        vec![u0.clone()],
        shared_client.clone(),
        Arc::new(gcfg),
        Arc::new(api_key.to_string()),
        Arc::new(meta.src),
        Arc::new(meta.tgt),
        Arc::new(pcfg.style),
        gate,
        false,
        cancel,
        Arc::new(Mutex::new(12)),
        Arc::new(Mutex::new(HashMap::new())),
        Arc::new(Mutex::new(HashMap::new())),
        Arc::new(Mutex::new(HashMap::new())),
    )
    .await
    .map_err(LlmErrDetail::into_rpgtl_error)?;
    client.sync_from_shared(&shared_client);

    let Some(masked_tr) = res.ok.get(&0) else {
        let msg = res.fail.get(&0).cloned().unwrap_or_else(|| ui_msg::BAD_JSON.to_string());
        return Err(RpgtlError::LlmTransient(msg));
    };
    let (_, full_tr) = unmask_full(masked_tr, &masked);
    storage.set_entry_translation_status(entry_id, &full_tr, "done", "", false)?;
    storage.cache_put_many(&[(key, full_tr.clone())])?;
    Ok(full_tr)
}

pub fn mark_retranslate(storage: &Storage, project_id: &str, ids: &[i64]) -> Result<(u64, u64), RpgtlError> {
    if ids.is_empty() {
        return Ok((0, 0));
    }
    let gcfg = storage.load_global_config()?;
    let meta = storage.get_project(project_id)?;
    let pcfg = storage.load_project_config(project_id)?;
    let gl = parse_glossary(&pcfg.glossary);
    let cn = parse_notes(&pcfg.char_notes);
    let rows = storage.entries_by_ids(project_id, ids)?;
    let mut keys = HashSet::new();
    let mut updates = Vec::with_capacity(rows.len());
    for e in rows {
        let terms = terms_for(&gl, &format!("{}\n{}", e.original, e.speaker));
        let notes = notes_for(&cn, &e.speaker);
        keys.insert(cache_key(&meta.src, &meta.tgt, &gcfg.model, &e.original, &terms, &notes));
        updates.push((e.id, e.translation, "error".to_string(), ui_msg::MARK.to_string(), false));
    }
    let kvec: Vec<String> = keys.into_iter().collect();
    storage.cache_delete_many(&kvec)?;
    storage.update_entries_batch(&updates)?;
    Ok((updates.len() as u64, kvec.len() as u64))
}


