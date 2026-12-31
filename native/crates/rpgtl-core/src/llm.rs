use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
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
        .and_then(|x| {
            x.host_str()
                .map(|h| h == "openrouter.ai" || h.ends_with(".openrouter.ai"))
        })
        .unwrap_or(false)
}

#[inline]
fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.len() > hb.len() {
        return false;
    }
    hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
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
    let t = s.trim();
    // Fast path when model returned bare JSON without markdown code fences.
    if (t.starts_with('{') && t.ends_with('}')) || (t.starts_with('[') && t.ends_with(']')) {
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            return Some(v);
        }
    }
    static FENCE_START: OnceLock<Regex> = OnceLock::new();
    static FENCE_END: OnceLock<Regex> = OnceLock::new();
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
        let mut out = Vec::with_capacity(arr.len());
        for it in arr {
            if let (Some(id), Some(text)) = (
                it.get("id")
                    .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok())),
                it.get("text").and_then(Value::as_str),
            ) {
                out.push((id, text.to_string()));
            }
        }
        return out;
    }
    if let Some(o) = val.as_object() {
        let mut out = Vec::with_capacity(o.len());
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

pub fn build_system_prompt(src: &str, tgt: &str, style: &str) -> String {
    let style_line = if style.trim().is_empty() {
        String::new()
    } else {
        let flat = style.split_whitespace().collect::<Vec<_>>().join(" ");
        format!("\n- Style guide for all text: {flat}")
    };
    let s_lbl = lang_prompt_label(src);
    let t_lbl = lang_prompt_label(tgt);
    format!(
        "Translate RPG text from {s_lbl} to {t_lbl}.
Rules:
- Keep every ⟦n⟧ token verbatim (same count, attached to same word, no added spaces). Never emit raw codes (\\C[2], \\V[1], <tags>, %1) unless given as ⟦n⟧.
- Copy code, identifiers (CamelCase/snake_case/ALL_CAPS), keywords (if/else/true/false/nil), vars (s[12], v[3], $gameVariables), filenames, numbers, and key=value verbatim. For \"label:⟦0⟧\", translate only the label.
- Keep line breaks and line count when possible.
- Output ONLY natural {t_lbl}: no CJK/source or other foreign words (romanize names if needed). Translate slang, crude, and adult terms naturally without censoring, skipping, or summarizing. Fix stray MT words or typos.
- For \"glossary\" (map of source->target), use each target value verbatim. For \"similar\" ({{from,to}}), reuse wording/vocab but keep ONLY the current item's numbers. Follow \"note\" and \"character_notes\" (overrides style guide).{style_line}
- Respect \"max_chars_per_line\"/\"max_lines\" (break with \\n, exclude ⟦n⟧; shorten if needed) and \"max_chars\" (single line, exclude ⟦n⟧).
- \"context\" (if present) is reference only; do not translate or return it.
- Return ONE JSON object only (no code fence/commentary): {{\"0\":\"translation\",\"1\":\"translation\"}} keyed by item id."
    )
}

pub fn build_messages_with_system(
    system: String,
    units: &[PromptUnit],
    context: &[String],
) -> Vec<ChatMessage> {
    let mut cns: BTreeMap<&str, &str> = BTreeMap::new();
    let mut gls: BTreeMap<&str, &str> = BTreeMap::new();
    for u in units {
        for (a, b) in &u.notes {
            cns.insert(a.as_str(), b.as_str());
        }
        for (a, b) in &u.terms {
            gls.insert(a.as_str(), b.as_str());
        }
    }

    #[derive(Serialize)]
    struct SimOut<'a> {
        from: &'a str,
        to: &'a str,
    }
    #[derive(Serialize)]
    struct NoteOut<'a> {
        name: &'a str,
        note: &'a str,
    }
    #[derive(Serialize)]
    struct ItemOut<'a> {
        id: i64,
        #[serde(skip_serializing_if = "str::is_empty")]
        speaker: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        similar: Option<SimOut<'a>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max_chars_per_line: Option<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max_lines: Option<usize>,
        #[serde(skip_serializing_if = "is_zero")]
        max_chars: usize,
        text: &'a str,
    }
    #[derive(Serialize)]
    struct PayloadOut<'a> {
        #[serde(skip_serializing_if = "<[String]>::is_empty")]
        context: &'a [String],
        #[serde(skip_serializing_if = "BTreeMap::is_empty")]
        glossary: BTreeMap<&'a str, &'a str>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        character_notes: Vec<NoteOut<'a>>,
        items: Vec<ItemOut<'a>>,
    }
    fn is_zero(n: &usize) -> bool {
        *n == 0
    }

    let items: Vec<ItemOut<'_>> = units
        .iter()
        .map(|u| ItemOut {
            id: u.id,
            speaker: u.speaker.as_str(),
            similar: u
                .similar
                .as_ref()
                .map(|(f, t)| SimOut { from: f, to: t }),
            note: u.hint.as_deref(),
            max_chars_per_line: u.limit.map(|(l, _)| l),
            max_lines: u.limit.map(|(_, ls)| ls),
            max_chars: u.max_chars,
            text: u.text.as_str(),
        })
        .collect();
    let character_notes: Vec<NoteOut<'_>> = cns
        .into_iter()
        .map(|(name, note)| NoteOut { name, note })
        .collect();
    let payload = PayloadOut {
        context,
        glossary: gls,
        character_notes,
        items,
    };
    let user_content = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());

    vec![
        ChatMessage {
            role: "system".to_string(),
            content: system,
        },
        ChatMessage {
            role: "user".to_string(),
            content: user_content,
        },
    ]
}

pub fn build_messages(
    src: &str,
    tgt: &str,
    units: &[PromptUnit],
    context: &[String],
    style: &str,
) -> Vec<ChatMessage> {
    build_messages_with_system(build_system_prompt(src, tgt, style), units, context)
}

fn supports_openrouter_cache_control(model: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(?:anthropic/|claude|gemini)").unwrap())
        .is_match(model)
}

pub fn format_messages_json(
    messages: &[ChatMessage],
    openrouter: bool,
    model: &str,
    allow_cache_control: bool,
) -> Value {
    let use_cache = openrouter && allow_cache_control && supports_openrouter_cache_control(model);
    if !use_cache {
        return json!(messages);
    }
    let arr: Vec<Value> = messages
        .iter()
        .enumerate()
        .map(|(i, m)| {
            if i == 0 && m.role == "system" {
                json!({
                    "role": m.role,
                    "content": [{
                        "type": "text",
                        "text": m.content,
                        "cache_control": { "type": "ephemeral" }
                    }]
                })
            } else {
                json!(m)
            }
        })
        .collect();
    Value::Array(arr)
}

/// Precomputed per-run request metadata eliminating repeated URL/regex/JSON parsing per batch.
#[derive(Clone)]
pub struct PreparedRequestCtx {
    pub endpoint: String,
    pub openrouter: bool,
    pub is_reasoner: bool,
    pub supports_cache_ctrl: bool,
    pub extra: Map<String, Value>,
    pub cap_from_extra: bool,
    pub has_reasoning_extra: bool,
    pub has_response_format_extra: bool,
    pub system_prompt: String,
}

impl PreparedRequestCtx {
    pub fn build(cfg: &GlobalConfig, src: &str, tgt: &str, style: &str) -> Result<Self, LlmErrDetail> {
        if !url_ok(&cfg.base_url) {
            return Err(LlmErrDetail::fatal(ui_msg::URL_BAD));
        }
        let mut extra = Map::new();
        if !cfg.extra_body.trim().is_empty() {
            let parsed: Value = serde_json::from_str(&cfg.extra_body).map_err(|_| {
                LlmErrDetail::fatal("Body tambahan di Pengaturan bukan objek JSON yang valid")
            })?;
            let Some(obj) = parsed.as_object() else {
                return Err(LlmErrDetail::fatal(
                    "Body tambahan di Pengaturan bukan objek JSON yang valid",
                ));
            };
            extra = obj.clone();
            extra.remove("model");
            extra.remove("messages");
        }
        static REASONER: OnceLock<Regex> = OnceLock::new();
        let is_reasoner = REASONER
            .get_or_init(|| {
                Regex::new(r"(?i)gpt-oss|(?:^|[/:_-])o[134](?:-|$)|deepseek-?r1|qwq|magistral|reasoner")
                    .unwrap()
            })
            .is_match(&cfg.model);
        let openrouter = is_openrouter(&cfg.base_url);
        let supports_cache_ctrl = openrouter && supports_openrouter_cache_control(&cfg.model);
        let cap_from_extra =
            extra.contains_key("max_tokens") || extra.contains_key("max_completion_tokens");
        let has_reasoning_extra =
            extra.contains_key("reasoning_effort") || extra.contains_key("reasoning");
        let has_response_format_extra = extra.contains_key("response_format");
        let endpoint = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
        let system_prompt = if src.is_empty() {
            String::new()
        } else {
            build_system_prompt(src, tgt, style)
        };
        Ok(Self {
            endpoint,
            openrouter,
            is_reasoner,
            supports_cache_ctrl,
            extra,
            cap_from_extra,
            has_reasoning_extra,
            has_response_format_extra,
            system_prompt,
        })
    }
}

pub struct LlmClient {
    http: Arc<OnceLock<Client>>,
    cap_boost_x100: Arc<AtomicU64>,
    no_effort: Arc<AtomicBool>,
    no_cache_ctrl: Arc<AtomicBool>,
    no_json_mode: Arc<AtomicBool>,
}

impl Default for LlmClient {
    fn default() -> Self {
        Self::new()
    }
}

impl LlmClient {
    /// Lightweight constructor: defers `reqwest::Client` / TLS root cert loading until first request
    /// so app cold start is not blocked on `rustls` initialization.
    pub fn new() -> Self {
        Self {
            http: Arc::new(OnceLock::new()),
            cap_boost_x100: Arc::new(AtomicU64::new(100)),
            no_effort: Arc::new(AtomicBool::new(false)),
            no_cache_ctrl: Arc::new(AtomicBool::new(false)),
            no_json_mode: Arc::new(AtomicBool::new(false)),
        }
    }

    fn http_client(&self) -> &Client {
        self.http.get_or_init(|| {
            Client::builder()
                .use_rustls_tls()
                .connect_timeout(Duration::from_secs(15))
                .tcp_keepalive(Duration::from_secs(30))
                .build()
                .expect("reqwest rustls client")
        })
    }

    pub fn cap_boost(&self) -> f64 {
        (self.cap_boost_x100.load(Ordering::Relaxed) as f64) / 100.0
    }

    pub fn is_no_effort(&self) -> bool {
        self.no_effort.load(Ordering::Relaxed)
    }

    pub fn clone_shared(&self) -> Self {
        Self {
            http: Arc::clone(&self.http),
            cap_boost_x100: Arc::clone(&self.cap_boost_x100),
            no_effort: Arc::clone(&self.no_effort),
            no_cache_ctrl: Arc::clone(&self.no_cache_ctrl),
            no_json_mode: Arc::clone(&self.no_json_mode),
        }
    }

    pub fn sync_from_shared(&self, other: &Self) {
        self.cap_boost_x100
            .fetch_max(other.cap_boost_x100.load(Ordering::Relaxed), Ordering::Relaxed);
        if other.no_effort.load(Ordering::Relaxed) {
            self.no_effort.store(true, Ordering::Relaxed);
        }
        if other.no_cache_ctrl.load(Ordering::Relaxed) {
            self.no_cache_ctrl.store(true, Ordering::Relaxed);
        }
        if other.no_json_mode.load(Ordering::Relaxed) {
            self.no_json_mode.store(true, Ordering::Relaxed);
        }
    }

    pub async fn chat(
        &self,
        cfg: &GlobalConfig,
        api_key: &str,
        messages: &[ChatMessage],
        cancel: &CancellationToken,
    ) -> Result<LlmResponse, LlmErrDetail> {
        let ctx = PreparedRequestCtx::build(cfg, "", "", "")?;
        self.chat_prepared(cfg, &ctx, api_key, messages, false, cancel)
            .await
    }

    pub async fn chat_prepared(
        &self,
        cfg: &GlobalConfig,
        ctx: &PreparedRequestCtx,
        api_key: &str,
        messages: &[ChatMessage],
        expect_json: bool,
        cancel: &CancellationToken,
    ) -> Result<LlmResponse, LlmErrDetail> {
        if api_key.trim().is_empty() {
            return Err(LlmErrDetail::fatal(ui_msg::NO_KEY));
        }

        let boost = self.cap_boost();
        let last_len = messages.last().map(|m| m.content.chars().count()).unwrap_or(0);
        // Scale floor proportionally to payload size instead of reserving 6000 TPM on 1-item retries.
        let auto_cap = if expect_json {
            (((last_len as f64 / 1.4).ceil() + 1200.0).max(2048.0) * boost)
                .round()
                .min(16000.0) as u32
        } else {
            (((last_len as f64 / 1.5).ceil() + 256.0).max(256.0) * boost)
                .round()
                .min(4000.0) as u32
        };
        let cap_tok = if cfg.max_tokens > 0 {
            cfg.max_tokens
        } else {
            auto_cap
        };

        let send_effort = !self.no_effort.load(Ordering::Relaxed)
            && ctx.is_reasoner
            && !ctx.openrouter
            && !ctx.has_reasoning_extra;
        let sys_len = messages.first().map(|m| m.content.len()).unwrap_or(0);
        // Skip cache_control when system prompt is far below typical 1024-token cache minimums.
        let allow_cache_ctrl = !self.no_cache_ctrl.load(Ordering::Relaxed) && sys_len >= 3200;
        let sent_cache_ctrl = ctx.supports_cache_ctrl && allow_cache_ctrl;
        let sent_json_mode = expect_json
            && !self.no_json_mode.load(Ordering::Relaxed)
            && !ctx.has_response_format_extra;

        let mut body = Map::with_capacity(8 + ctx.extra.len());
        body.insert("model".to_string(), json!(cfg.model));
        body.insert("temperature".to_string(), json!(cfg.temperature));
        body.insert(
            "messages".to_string(),
            format_messages_json(messages, ctx.openrouter, &cfg.model, allow_cache_ctrl),
        );
        if !ctx.cap_from_extra {
            body.insert("max_tokens".to_string(), json!(cap_tok));
        }
        if sent_json_mode {
            body.insert("response_format".to_string(), json!({ "type": "json_object" }));
        }
        if cfg.fast && ctx.openrouter {
            body.insert("reasoning".to_string(), json!({ "enabled": false }));
        }
        if send_effort {
            body.insert("reasoning_effort".to_string(), json!("low"));
        }
        for (k, v) in &ctx.extra {
            body.insert(k.clone(), v.clone());
        }

        let timeout_sec = if cfg.timeout >= 10 {
            cfg.timeout
        } else {
            (120.0 * boost.max(1.0)).round() as u64
        };

        let req_fut = self
            .http_client()
            .post(&ctx.endpoint)
            .bearer_auth(api_key)
            .json(&Value::Object(body))
            .timeout(Duration::from_secs(timeout_sec))
            .send();

        let res = tokio::select! {
            _ = cancel.cancelled() => return Err(LlmErrDetail::aborted()),
            r = req_fut => match r {
                Ok(resp) => resp,
                Err(e) if e.is_connect() => {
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
                return Err(LlmErrDetail::fatal(format!(
                    "{} ({status}{suffix})",
                    ui_msg::KEY_BAD
                )));
            }
            if status == 402 {
                return Err(LlmErrDetail::fatal(ui_msg::CREDIT));
            }
            static RE_CACHE: OnceLock<Regex> = OnceLock::new();
            if sent_cache_ctrl
                && status == 400
                && RE_CACHE
                    .get_or_init(|| Regex::new(r"(?i)cache_control|content.*(?:string|array)").unwrap())
                    .is_match(&detail)
            {
                self.no_cache_ctrl.store(true, Ordering::Relaxed);
                return Err(LlmErrDetail {
                    message: "Provider tidak menerima cache_control; diulang tanpa cache_control"
                        .to_string(),
                    status,
                    fatal: false,
                    aborted: false,
                    retry_after_ms: Some(0),
                    split: false,
                    no_retry: false,
                    usage: None,
                });
            }
            static RE_JSON_MODE: OnceLock<Regex> = OnceLock::new();
            if sent_json_mode
                && status == 400
                && RE_JSON_MODE
                    .get_or_init(|| Regex::new(r"(?i)response_format|json_object|json mode").unwrap())
                    .is_match(&detail)
            {
                self.no_json_mode.store(true, Ordering::Relaxed);
                return Err(LlmErrDetail {
                    message: "Provider tidak menerima response_format json_object; diulang tanpa mode JSON"
                        .to_string(),
                    status,
                    fatal: false,
                    aborted: false,
                    retry_after_ms: Some(0),
                    split: false,
                    no_retry: false,
                    usage: None,
                });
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
                    message: "Provider tidak menerima reasoning_effort; diulang tanpa field itu"
                        .to_string(),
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
                .get_or_init(|| {
                    Regex::new(r"(?i)model|api.?key|auth|credit|quota|billing|permission").unwrap()
                })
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
            prompt_tokens: j
                .pointer("/usage/prompt_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            completion_tokens: j
                .pointer("/usage/completion_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        };
        if j.pointer("/choices/0/finish_reason").and_then(Value::as_str) == Some("length") {
            let next = ((boost * 1.5).min(2.0) * 100.0).round() as u64;
            self.cap_boost_x100.fetch_max(next, Ordering::Relaxed);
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
        let Some(raw_text) = j
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
        else {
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
        let cleaned = if contains_ascii_ci(raw_text, "<think") {
            static THINK_RE: OnceLock<Regex> = OnceLock::new();
            THINK_RE
                .get_or_init(|| Regex::new(r"(?is)<think(?:ing)?>[\s\S]*?</think(?:ing)?>").unwrap())
                .replace_all(raw_text, "")
                .trim()
                .to_string()
        } else {
            raw_text.trim().to_string()
        };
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
