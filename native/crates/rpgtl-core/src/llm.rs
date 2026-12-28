use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use chrono::{DateTime, Utc};
use rand::Rng;
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::config::{ui_msg, GlobalConfig};
use crate::error::{LlmErrDetail, RpgtlError, TokenUsageMeta};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Default)]
pub struct LlmResponse {
    pub text: String,
    pub usage: TokenUsageMeta,
}

#[derive(Debug, Clone)]
pub struct TestConnResult {
    pub reply: String,
    pub tokens_in: u64,
    pub tokens_out: u64,
}

#[derive(Debug, Clone)]
pub struct PromptUnit {
    pub id: i64,
    pub text: String,
    pub speaker: String,
    pub terms: Vec<(String, String)>,
    pub notes: Vec<(String, String)>,
    pub similar: Option<(String, String)>,
    pub hint: Option<String>,
    pub limit: Option<(usize, usize)>,
    pub max_chars: usize,
}

pub fn lang_prompt_label(code: &str) -> &'static str {
    match code {
        "ja" => "Japanese",
        "zh" => "Chinese (Simplified or Traditional)",
        "en" => "English",
        "id" => "Indonesian",
        "all" => "any language (each item may be Japanese, English, Indonesian, Korean, etc.; if an item is already entirely clean Indonesian, return it unchanged; if it mixes Indonesian with other languages or has typos, rewrite it as clean Indonesian)",
        _ => "Japanese or English (each item may be in either language; if an item is already entirely clean Indonesian, return it unchanged; if it mixes Indonesian with other languages or has typos, rewrite it as clean Indonesian)",
    }
}

pub fn url_ok(u: &str) -> bool {
    let Ok(x) = Url::parse(u) else {
        return false;
    };
    if x.scheme() == "https" {
        return true;
    }
    x.scheme() == "http" && matches!(x.host_str(), Some("localhost" | "127.0.0.1"))
}

fn is_openrouter(u: &str) -> bool {
    Url::parse(u)
        .ok()
        .and_then(|x| x.host_str().map(|h| h == "openrouter.ai" || h.ends_with(".openrouter.ai")))
        .unwrap_or(false)
}

pub fn parse_retry_after(v: &str) -> Option<u64> {
    let s = v.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(sec) = s.parse::<f64>() {
        if sec.is_finite() {
            return Some((sec.max(0.0) * 1000.0) as u64);
        }
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(s) {
        let diff_ms = (dt.with_timezone(&Utc) - Utc::now()).num_milliseconds();
        return Some(diff_ms.max(0) as u64);
    }
    None
}

pub fn parse_json_loose(s: &str) -> Option<Value> {
    static FENCE_START: OnceLock<Regex> = OnceLock::new();
    static FENCE_END: OnceLock<Regex> = OnceLock::new();
    let t = s.trim();
    let t = FENCE_START
        .get_or_init(|| Regex::new(r"(?i)^```(?:json)?\s*").unwrap())
        .replace(t, "");
    let t = FENCE_END
        .get_or_init(|| Regex::new(r"\s*```$").unwrap())
        .replace(&t, "");
    let t = t.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Some(v);
    }
    for (a, b) in [('[', ']'), ('{', '}')] {
        if let (Some(i), Some(j)) = (t.find(a), t.rfind(b)) {
            if j > i {
                if let Ok(v) = serde_json::from_str::<Value>(&t[i..=j]) {
                    return Some(v);
                }
            }
        }
    }
    None
}

pub fn to_id_text_list(p: Option<&Value>) -> Vec<(i64, String)> {
    let Some(val) = p else {
        return Vec::new();
    };
    let arr_items = if let Some(a) = val.as_array() {
        Some(a)
    } else if let Some(o) = val.as_object() {
        o.values().find_map(Value::as_array)
    } else {
        None
    };
    if let Some(arr) = arr_items {
        let mut out = Vec::new();
        for it in arr {
            if let (Some(id), Some(text)) = (
                it.get("id").and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok())),
                it.get("text").and_then(Value::as_str),
            ) {
                out.push((id, text.to_string()));
            }
        }
        return out;
    }
    if let Some(o) = val.as_object() {
        let mut out = Vec::new();
        for (k, v) in o {
            if !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()) {
                if let (Ok(id), Some(text)) = (k.parse::<i64>(), v.as_str()) {
                    out.push((id, text.to_string()));
                }
            }
        }
        return out;
    }
    Vec::new()
}

pub fn build_messages(
    src: &str,
    tgt: &str,
    units: &[PromptUnit],
    context: &[String],
    style: &str,
) -> Vec<ChatMessage> {
    let style_line = if style.trim().is_empty() {
        String::new()
    } else {
        let flat = style.split_whitespace().collect::<Vec<_>>().join(" ");
        format!("\n- Style guide for all text: {flat}")
    };
    let s_lbl = lang_prompt_label(src);
    let t_lbl = lang_prompt_label(tgt);
    let system = format!(
        "You translate RPG game text from {s_lbl} to {t_lbl}.
Rules:
- Keep every ⟦n⟧ token exactly as given: same count, same form. Never translate, add, or remove them.
- Never translate or alter anything that looks like code: function names and keywords (if, en, else, true, false, nil), variable names (s[12], v[3], $gameVariables), file names, or key=value strings. \"if\" must never become \"jika\"/\"if\"-equivalents. Copy them verbatim. For labels like \"bait:⟦0⟧\", translate only the label word and keep the token.
- A ⟦n⟧ token stands for one game code (color, name, variable, icon, function call). Treat it as an opaque word: keep it attached to the same neighbouring word as in the source (\"⟦0⟧Potion\" -> \"⟦0⟧Ramuan\", no added space or punctuation), never split, merge, or replace it.
- Never write game codes yourself: no backslash codes (\\C[2], \\V[1], \\N[1]), no <tags>, no %1 placeholders unless they appear as ⟦n⟧ tokens in the source. If the source has none, the translation has none.
- If an item is only code, a number, a variable/file/switch name, or key=value pairs, copy it unchanged. Do not fix, normalise, or reformat code: keep brackets, parentheses, operators, digits, and letter case exactly. Never translate identifiers (CamelCase, snake_case, ALL_CAPS).
- Keep line breaks as line breaks and keep the same number of lines when possible.
- Translate every word into {t_lbl}. Never leave Japanese, Chinese, or Korean characters in the translation and never mix source-language words into the sentence; romanize a name if you must keep it. Reply only in {t_lbl}.
- Slang, crude, and adult terms in the source must also be translated, using their natural equivalents in {t_lbl}. Never leave them in the source language and never skip, censor, or summarise a line.
- HARD RULE: the output language is {t_lbl} and nothing else. Never answer in French, Spanish, Portuguese, German, Italian or any other language, even for very short lines, quotes, or lines that look already translated. Do not copy the language of a neighbouring line.
- The source may already be machine-translated, half-translated, or contain stray words from other languages (e.g. Portuguese \"mesmo\", \"você\", Spanish \"gracias\", \"pero\") or typos. Fix all of them: the result must be clean, correctly spelled {t_lbl} with no leftover foreign words.
- Translate as natural game dialogue. Keep names consistent. Keep short UI terms short.
- If an item has \"glossary\", every term listed there must appear in that item's translation exactly as its \"to\" value, in the same wording every time (never a synonym or a different word for the same term).
- If an item has \"similar\" ({{from, to}}), it is almost identical to a line already translated: reuse the same wording as \"to\" and change only what differs (numbers, names). Numbers in your translation must be exactly the numbers in the current item's text, never copied from \"to\". Keep the same vocabulary.
- If an item has \"note\", follow it.{style_line}
- If \"character_notes\" is given, follow each note for lines spoken by that speaker; it overrides the general style guide.
- If an item has max_chars_per_line and max_lines, the translation must fit: break lines with \\n, never exceed max_chars_per_line characters per line (not counting ⟦n⟧ tokens) or max_lines lines. Indonesian and English run longer than Japanese, so shorten the wording when needed and keep the meaning.
- If an item has max_chars, it is a short label (menu entry, name, term, or choice): the translation must be one line of at most max_chars characters (not counting ⟦n⟧ tokens), with no line breaks. Prefer a shorter synonym or a common abbreviation over a long phrase, and keep the meaning.
- \"context\" holds earlier lines for reference only. Do not translate or return them.
- Reply with one JSON object only, no code fence, no commentary: {{\"0\":\"translation\",\"1\":\"translation\"}}. One key per item, using the item's id."
    );

    let mut cns: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for u in units {
        for (a, b) in &u.notes {
            cns.insert(a.clone(), b.clone());
        }
    }
    let items: Vec<Value> = units
        .iter()
        .map(|u| {
            let mut m = Map::new();
            m.insert("id".to_string(), json!(u.id));
            if !u.speaker.is_empty() {
                m.insert("speaker".to_string(), json!(u.speaker));
            }
            if !u.terms.is_empty() {
                let gl: Vec<Value> = u.terms.iter().map(|(f, t)| json!({ "from": f, "to": t })).collect();
                m.insert("glossary".to_string(), Value::Array(gl));
            }
            if let Some((ref f, ref t)) = u.similar {
                m.insert("similar".to_string(), json!({ "from": f, "to": t }));
            }
            if let Some(ref h) = u.hint {
                m.insert("note".to_string(), json!(h));
            }
            if let Some((line, lines)) = u.limit {
                m.insert("max_chars_per_line".to_string(), json!(line));
                m.insert("max_lines".to_string(), json!(lines));
            }
            if u.max_chars > 0 {
                m.insert("max_chars".to_string(), json!(u.max_chars));
            }
            m.insert("text".to_string(), json!(u.text));
            Value::Object(m)
        })
        .collect();

    let mut payload = Map::new();
    payload.insert("context".to_string(), json!(context));
    if !cns.is_empty() {
        let notes_arr: Vec<Value> = cns
            .into_iter()
            .map(|(name, note)| json!({ "name": name, "note": note }))
            .collect();
        payload.insert("character_notes".to_string(), Value::Array(notes_arr));
    }
    payload.insert("items".to_string(), Value::Array(items));

    vec![
        ChatMessage {
            role: "system".to_string(),
            content: system,
        },
        ChatMessage {
            role: "user".to_string(),
            content: Value::Object(payload).to_string(),
        },
    ]
}

pub struct LlmClient {
    http: Client,
    cap_boost_x100: AtomicU64,
    no_effort: AtomicBool,
}

impl Default for LlmClient {
    fn default() -> Self {
        Self::new()
    }
}

impl LlmClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .use_rustls_tls()
            .build()
            .expect("reqwest rustls client");
        Self {
            http,
            cap_boost_x100: AtomicU64::new(100),
            no_effort: AtomicBool::new(false),
        }
    }

    pub fn cap_boost(&self) -> f64 {
        (self.cap_boost_x100.load(Ordering::Relaxed) as f64) / 100.0
    }

    pub fn is_no_effort(&self) -> bool {
        self.no_effort.load(Ordering::Relaxed)
    }

    pub fn clone_shared(&self) -> Self {
        Self {
            http: self.http.clone(),
            cap_boost_x100: AtomicU64::new(self.cap_boost_x100.load(Ordering::Relaxed)),
            no_effort: AtomicBool::new(self.no_effort.load(Ordering::Relaxed)),
        }
    }

    pub fn sync_from_shared(&self, other: &Self) {
        self.cap_boost_x100
            .store(other.cap_boost_x100.load(Ordering::Relaxed), Ordering::Relaxed);
        self.no_effort
            .store(other.no_effort.load(Ordering::Relaxed), Ordering::Relaxed);
    }

    pub async fn chat(
        &self,
        cfg: &GlobalConfig,
        api_key: &str,
        messages: &[ChatMessage],
        cancel: &CancellationToken,
    ) -> Result<LlmResponse, LlmErrDetail> {
        if api_key.trim().is_empty() {
            return Err(LlmErrDetail::fatal(ui_msg::NO_KEY));
        }
        if !url_ok(&cfg.base_url) {
            return Err(LlmErrDetail::fatal(ui_msg::URL_BAD));
        }

        let mut extra = Map::new();
        if !cfg.extra_body.trim().is_empty() {
            let parsed: Value = serde_json::from_str(&cfg.extra_body)
                .map_err(|_| LlmErrDetail::fatal("Body tambahan di Pengaturan bukan objek JSON yang valid"))?;
            let Some(obj) = parsed.as_object() else {
                return Err(LlmErrDetail::fatal("Body tambahan di Pengaturan bukan objek JSON yang valid"));
            };
            extra = obj.clone();
            extra.remove("model");
            extra.remove("messages");
        }

        let boost = self.cap_boost();
        let last_len = messages.last().map(|m| m.content.chars().count()).unwrap_or(0);
        let auto_cap = (((last_len as f64 / 1.5).ceil() + 4000.0).max(6000.0) * boost)
            .round()
            .min(16000.0) as u32;
        let cap_tok = if cfg.max_tokens > 0 { cfg.max_tokens } else { auto_cap };
        let cap_from_extra = extra.contains_key("max_tokens") || extra.contains_key("max_completion_tokens");

        static REASONER: OnceLock<Regex> = OnceLock::new();
        let is_reasoner = REASONER
            .get_or_init(|| Regex::new(r"(?i)gpt-oss|(?:^|[/:_-])o[134](?:-|$)|deepseek-?r1|qwq|magistral|reasoner").unwrap())
            .is_match(&cfg.model);
        let openrouter = is_openrouter(&cfg.base_url);
        let send_effort = !self.no_effort.load(Ordering::Relaxed)
            && is_reasoner
            && !openrouter
            && !extra.contains_key("reasoning_effort")
            && !extra.contains_key("reasoning");

        let mut body = Map::new();
        body.insert("model".to_string(), json!(cfg.model));
        body.insert("temperature".to_string(), json!(cfg.temperature));
        body.insert("messages".to_string(), json!(messages));
        if !cap_from_extra {
            body.insert("max_tokens".to_string(), json!(cap_tok));
        }
        if cfg.fast && openrouter {
            body.insert("reasoning".to_string(), json!({ "enabled": false }));
        }
        if send_effort {
            body.insert("reasoning_effort".to_string(), json!("low"));
        }
        for (k, v) in extra {
            body.insert(k, v);
        }

        let endpoint = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
        let timeout_sec = if cfg.timeout >= 10 {
            cfg.timeout
        } else {
            (120.0 * boost.max(1.0)).round() as u64
        };

        let req_fut = self
            .http
            .post(&endpoint)
            .bearer_auth(api_key)
            .json(&Value::Object(body))
            .timeout(Duration::from_secs(timeout_sec))
            .send();

        let res = tokio::select! {
            _ = cancel.cancelled() => return Err(LlmErrDetail::aborted()),
            r = req_fut => match r {
                Ok(resp) => resp,
                Err(e) if e.is_timeout() => {
                    return Err(LlmErrDetail {
                        message: ui_msg::TIMEOUT.to_string(),
                        status: 0,
                        fatal: false,
                        aborted: false,
                        retry_after_ms: None,
                        split: true,
                        no_retry: true,
                        usage: None,
                    });
                }
                Err(_) => {
                    return Err(LlmErrDetail {
                        message: ui_msg::NET.to_string(),
                        status: 0,
                        fatal: false,
                        aborted: false,
                        retry_after_ms: None,
                        split: false,
                        no_retry: false,
                        usage: None,
                    });
                }
            }
        };

        let status = res.status().as_u16();
        let retry_after_ms = res
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(parse_retry_after);

        if !(200..300).contains(&status) {
            let err_json: Value = tokio::select! {
                _ = cancel.cancelled() => return Err(LlmErrDetail::aborted()),
                r = res.json() => r.unwrap_or(Value::Null),
            };
            let detail = err_json
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if status == 401 || status == 403 {
                let suffix = if detail.is_empty() {
                    String::new()
                } else {
                    format!(": {}", detail.chars().take(160).collect::<String>())
                };
                return Err(LlmErrDetail::fatal(format!("{} ({status}{suffix})", ui_msg::KEY_BAD)));
            }
            if status == 402 {
                return Err(LlmErrDetail::fatal(ui_msg::CREDIT));
            }
            static RE_EFF: OnceLock<Regex> = OnceLock::new();
            if send_effort
                && status == 400
                && RE_EFF
                    .get_or_init(|| Regex::new(r"(?i)reasoning|effort").unwrap())
                    .is_match(&detail)
            {
                self.no_effort.store(true, Ordering::Relaxed);
                return Err(LlmErrDetail {
                    message: "Provider tidak menerima reasoning_effort; diulang tanpa field itu".to_string(),
                    status,
                    fatal: false,
                    aborted: false,
                    retry_after_ms: Some(0),
                    split: false,
                    no_retry: false,
                    usage: None,
                });
            }
            static RE_FATAL_MSG: OnceLock<Regex> = OnceLock::new();
            let is_fatal_msg = RE_FATAL_MSG
                .get_or_init(|| Regex::new(r"(?i)model|api.?key|auth|credit|quota|billing|permission").unwrap())
                .is_match(&detail);
            let split = (matches!(status, 400 | 413 | 422) && !is_fatal_msg)
                || matches!(status, 408 | 504 | 524);
            let fatal = status != 429 && status < 500 && !split;
            let msg = format!(
                "Provider menolak permintaan ({status}). {}",
                if !detail.is_empty() {
                    detail
                } else if fatal {
                    "Periksa model di Pengaturan".to_string()
                } else {
                    "Coba lagi nanti".to_string()
                }
            );
            return Err(LlmErrDetail {
                message: msg.trim().to_string(),
                status,
                fatal,
                aborted: false,
                retry_after_ms,
                split,
                no_retry: split,
                usage: None,
            });
        }

        let j: Value = tokio::select! {
            _ = cancel.cancelled() => return Err(LlmErrDetail::aborted()),
            r = res.json() => r.map_err(|_| LlmErrDetail {
                message: ui_msg::BAD_RESP.to_string(),
                status,
                fatal: false,
                aborted: false,
                retry_after_ms: None,
                split: false,
                no_retry: false,
                usage: None,
            })?,
        };
        let usage = TokenUsageMeta {
            prompt_tokens: j.pointer("/usage/prompt_tokens").and_then(Value::as_u64).unwrap_or(0),
            completion_tokens: j.pointer("/usage/completion_tokens").and_then(Value::as_u64).unwrap_or(0),
        };
        if j.pointer("/choices/0/finish_reason").and_then(Value::as_str) == Some("length") {
            let next = ((boost * 1.5).min(2.0) * 100.0).round() as u64;
            self.cap_boost_x100.store(next, Ordering::Relaxed);
            return Err(LlmErrDetail {
                message: ui_msg::TOO_LONG.to_string(),
                status,
                fatal: false,
                aborted: false,
                retry_after_ms: None,
                split: true,
                no_retry: true,
                usage: Some(usage),
            });
        }
        let Some(raw_text) = j.pointer("/choices/0/message/content").and_then(Value::as_str) else {
            return Err(LlmErrDetail {
                message: ui_msg::BAD_RESP.to_string(),
                status,
                fatal: false,
                aborted: false,
                retry_after_ms: None,
                split: false,
                no_retry: false,
                usage: Some(usage),
            });
        };
        static THINK_RE: OnceLock<Regex> = OnceLock::new();
        let cleaned = THINK_RE
            .get_or_init(|| Regex::new(r"(?is)<think(?:ing)?>[\s\S]*?</think(?:ing)?>").unwrap())
            .replace_all(raw_text, "")
            .trim()
            .to_string();
        if cleaned.is_empty() {
            return Err(LlmErrDetail {
                message: ui_msg::BAD_RESP.to_string(),
                status,
                fatal: false,
                aborted: false,
                retry_after_ms: None,
                split: false,
                no_retry: false,
                usage: Some(usage),
            });
        }
        Ok(LlmResponse {
            text: cleaned,
            usage,
        })
    }
}

pub async fn sleep_cancel(ms: u64, cancel: &CancellationToken) -> Result<(), LlmErrDetail> {
    if cancel.is_cancelled() {
        return Err(LlmErrDetail::aborted());
    }
    if ms == 0 {
        return Ok(());
    }
    tokio::select! {
        _ = cancel.cancelled() => Err(LlmErrDetail::aborted()),
        _ = tokio::time::sleep(Duration::from_millis(ms)) => Ok(()),
    }
}

pub async fn with_retry<F, Fut>(
    tries: usize,
    base_ms: u64,
    cap_ms: u64,
    cancel: &CancellationToken,
    mut f: F,
) -> Result<LlmResponse, LlmErrDetail>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<LlmResponse, LlmErrDetail>>,
{
    for i in 0..tries.max(1) {
        match f().await {
            Ok(r) => return Ok(r),
            Err(e) => {
                if e.aborted || e.fatal || e.no_retry || i + 1 >= tries.max(1) {
                    return Err(e);
                }
                let delay = match e.retry_after_ms {
                    Some(ms) => ms.min(cap_ms),
                    None => {
                        let jitter = rand::thread_rng().gen_range(0.75..=1.25);
                        let raw = (base_ms as f64) * (2.0_f64.powi(i as i32)) * jitter;
                        (raw as u64).min(cap_ms)
                    }
                };
                sleep_cancel(delay, cancel).await?;
            }
        }
    }
    unreachable!()
}

pub async fn test_connection(
    client: &LlmClient,
    cfg: &GlobalConfig,
    api_key: &str,
) -> Result<TestConnResult, RpgtlError> {
    let cancel = CancellationToken::new();
    let msgs = vec![ChatMessage {
        role: "user".to_string(),
        content: "Balas singkat: OK".to_string(),
    }];
    let resp = client
        .chat(cfg, api_key, &msgs, &cancel)
        .await
        .map_err(LlmErrDetail::into_rpgtl_error)?;
    Ok(TestConnResult {
        reply: resp.text,
        tokens_in: resp.usage.prompt_tokens,
        tokens_out: resp.usage.completion_tokens,
    })
}
