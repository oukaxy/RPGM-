use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rpgtl_core::config::GlobalConfig;
use rpgtl_core::error::RpgtlError;
use rpgtl_core::llm::{parse_json_loose, parse_retry_after, url_ok, LlmClient};
use rpgtl_core::storage::{sha256_hex, Storage};
use rpgtl_core::translate::{
    cache_key, mark_retranslate, run_translation, RunOptions,
};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

async fn spawn_mock_server<F>(handler: F) -> (String, tokio::task::JoinHandle<()>)
where
    F: Fn(String, String) -> (u16, Vec<(String, String)>, String) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end;
                loop {
                    let n = match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = pos + 4;
                        break;
                    }
                }
                let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                let content_len = head
                    .lines()
                    .find_map(|l| {
                        let low = l.to_lowercase();
                        low.strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                while buf.len() - header_end < content_len {
                    let n = match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&chunk[..n]);
                }
                let body = String::from_utf8_lossy(&buf[header_end..header_end + content_len]).to_string();
                let (status, headers, resp_body) = h(head, body);
                let mut resp = format!("HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n", resp_body.len());
                for (k, v) in headers {
                    resp.push_str(&format!("{k}: {v}\r\n"));
                }
                resp.push_str("\r\n");
                resp.push_str(&resp_body);
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    (format!("http://{addr}/v1"), task)
}

#[test]
fn url_ok_retry_after_parse_json_and_cache_key() {
    assert!(url_ok("https://openrouter.ai/api/v1"));
    assert!(url_ok("http://localhost:11434/v1"));
    assert!(url_ok("http://127.0.0.1:8080/v1"));
    assert!(!url_ok("http://example.com/v1"));
    assert!(!url_ok("ftp://openrouter.ai"));

    assert_eq!(parse_retry_after("3"), Some(3000));
    assert!(parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT").is_some());
    assert_eq!(parse_retry_after("not-a-date"), None);

    assert_eq!(
        parse_json_loose("Here is output:\n```json\n{\"0\":\"Halo\"}\n```\nDone"),
        Some(json!({ "0": "Halo" }))
    );

    let k = cache_key("ja", "id", "google/gemini-2.5-flash", "こんにちは", &[("アリス".into(), "Alice".into())], &[]);
    assert_eq!(k, sha256_hex("ja|id|google/gemini-2.5-flash|こんにちは|g:アリス=Alice"));
}

#[tokio::test]
async fn llm_rejects_bad_url_extra_body_and_empty_key() {
    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("db.sqlite"), &dir.path().join("cache")).unwrap();
    let mut sess = st.begin_import("ja", "");
    sess.add_file_bytes("data/Map001.json", r#"{"displayName":"村","events":[null]}"#.as_bytes()).unwrap();
    let proj = sess.finish().unwrap();

    let client = LlmClient::new();
    // Empty key
    let err = run_translation(&st, &client, &proj.id, "", RunOptions::default(), CancellationToken::new(), None, None).await;
    assert!(matches!(err, Err(RpgtlError::LlmFatal(_))));

    // Non-HTTPS non-localhost
    let mut cfg = GlobalConfig::default();
    cfg.base_url = "http://example.com/v1".to_string();
    st.save_global_config(&cfg).unwrap();
    let err2 = run_translation(&st, &client, &proj.id, "sk-test", RunOptions::default(), CancellationToken::new(), None, None).await;
    assert!(matches!(err2, Err(RpgtlError::LlmFatal(_))));

    // Invalid extra_body
    cfg.base_url = "http://127.0.0.1:9999/v1".to_string();
    cfg.extra_body = "[1,2,3]".to_string();
    st.save_global_config(&cfg).unwrap();
    let err3 = run_translation(&st, &client, &proj.id, "sk-test", RunOptions::default(), CancellationToken::new(), None, None).await;
    assert!(matches!(err3, Err(RpgtlError::LlmFatal(_))));
}

#[tokio::test]
async fn mock_llm_handles_think_tags_effort_fallback_429_length_bisect_and_resume() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen_bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
    let c2 = calls.clone();
    let sb2 = seen_bodies.clone();

    let (base_url, srv) = spawn_mock_server(move |_head, body| {
        let idx = c2.fetch_add(1, Ordering::SeqCst);
        let req: Value = serde_json::from_str(&body).unwrap_or(json!({}));
        sb2.lock().unwrap().push(req.clone());

        // 1st call: reject reasoning_effort with HTTP 400 -> client must retry without it
        if idx == 0 && req.get("reasoning_effort").is_some() {
            return (
                400,
                vec![],
                json!({ "error": { "message": "unknown field reasoning_effort" } }).to_string(),
            );
        }
        // 2nd call: return 429 with Retry-After: 0
        if idx == 1 {
            return (
                429,
                vec![("Retry-After".to_string(), "0".to_string())],
                json!({ "error": { "message": "rate limited" } }).to_string(),
            );
        }
        let user_str = req["messages"][1]["content"].as_str().unwrap_or("{}");
        let user: Value = serde_json::from_str(user_str).unwrap_or(json!({}));
        let items = user["items"].as_array().cloned().unwrap_or_default();

        // 3rd call (batch size > 1): simulate truncated finish_reason: "length" to force bisect
        if idx == 2 && items.len() > 1 {
            return (
                200,
                vec![],
                json!({
                    "choices": [{ "finish_reason": "length", "message": { "content": "{\"0\":\"cut" } }],
                    "usage": { "prompt_tokens": 11, "completion_tokens": 22 }
                })
                .to_string(),
            );
        }

        let mut map = serde_json::Map::new();
        for it in items {
            let id = it["id"].as_i64().unwrap().to_string();
            let txt = it["text"].as_str().unwrap_or("");
            let tr = if txt.contains('A') { "Desa A" } else { "Desa B" };
            map.insert(id, json!(tr));
        }
        let content = format!("<think>internal reasoning</think>\n```json\n{}\n```", Value::Object(map));
        (
            200,
            vec![],
            json!({
                "choices": [{ "finish_reason": "stop", "message": { "content": content } }],
                "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
            })
            .to_string(),
        )
    })
    .await;

    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("db.sqlite"), &dir.path().join("cache")).unwrap();
    let mut cfg = GlobalConfig::default();
    cfg.base_url = base_url;
    cfg.model = "deepseek-r1".to_string();
    cfg.auto = false;
    cfg.batch_size = 2;
    cfg.concurrency = 1;
    cfg.delay = 0;
    cfg.fix_rounds = 0;
    st.save_global_config(&cfg).unwrap();

    let mut sess = st.begin_import("ja", "");
    sess.add_file_bytes("data/Map001.json", r#"{"displayName":"村A","events":[null]}"#.as_bytes()).unwrap();
    sess.add_file_bytes("data/Map002.json", r#"{"displayName":"村B","events":[null]}"#.as_bytes()).unwrap();
    let proj = sess.finish().unwrap();

    let client = LlmClient::new();
    let summary = run_translation(&st, &client, &proj.id, "sk-test", RunOptions::default(), CancellationToken::new(), None, None).await.unwrap();
    assert_eq!(summary.done, 2);
    assert_eq!(summary.error, 0);
    assert!(summary.tokens_in >= 20);
    assert!(summary.tokens_out >= 22);
    assert!(client.is_no_effort(), "no_effort must flip after 400 rejecting reasoning_effort");

    // Mark one entry for retranslate -> clears only its cache key
    let all = st.entries_for_project(&proj.id).unwrap();
    let target_id = all[0].id;
    let marked = mark_retranslate(&st, &proj.id, &[target_id]).unwrap();
    assert_eq!(marked.0, 1);
    assert_eq!(marked.1, 1);
    assert_eq!(st.get_entry_detail(&proj.id, target_id).unwrap().status, "error");

    // Resume translates only the marked entry (and still hits DB cleanly)
    let sum2 = run_translation(&st, &client, &proj.id, "sk-test", RunOptions::default(), CancellationToken::new(), None, None).await.unwrap();
    assert_eq!(sum2.done, 1);
    assert_eq!(sum2.cached, 0);

    // Verify CancelToken stops cleanly
    let ct = CancellationToken::new();
    ct.cancel();
    let sum3 = run_translation(&st, &client, &proj.id, "sk-test", RunOptions::default(), ct, None, None).await.unwrap();
    assert!(sum3.stopped);

    srv.abort();
}

#[tokio::test]
async fn gloss_fix_and_lang_fix_improve_results() {
    let seen = Arc::new(AtomicUsize::new(0));
    let s2 = seen.clone();
    let (base_url, srv) = spawn_mock_server(move |_head, body| {
        let idx = s2.fetch_add(1, Ordering::SeqCst);
        let req: Value = serde_json::from_str(&body).unwrap();
        let user: Value = serde_json::from_str(req["messages"][1]["content"].as_str().unwrap()).unwrap();
        let note = user["items"][0].get("note").and_then(Value::as_str).unwrap_or("");
        let tr = if idx == 0 {
            "Dia pergi walking dengan obat" // misses glossary 'Ramuan' and leaves English 'walking'
        } else if note.contains("glossary") {
            "Dia pergi walking dengan Ramuan" // fixes glossary
        } else {
            "Dia pergi berjalan dengan Ramuan" // fixes English
        };
        let mut map = serde_json::Map::new();
        map.insert(user["items"][0]["id"].as_i64().unwrap().to_string(), json!(tr));
        (
            200,
            vec![],
            json!({
                "choices": [{ "finish_reason": "stop", "message": { "content": Value::Object(map).to_string() } }],
                "usage": { "prompt_tokens": 5, "completion_tokens": 5 }
            })
            .to_string(),
        )
    })
    .await;

    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("db.sqlite"), &dir.path().join("cache")).unwrap();
    let mut cfg = GlobalConfig::default();
    cfg.base_url = base_url;
    cfg.model = "plain-model".to_string();
    cfg.auto = false;
    cfg.batch_size = 10;
    cfg.concurrency = 1;
    cfg.delay = 0;
    cfg.fix_rounds = 1;
    st.save_global_config(&cfg).unwrap();

    let mut sess = st.begin_import("ja", "");
    sess.add_file_bytes("data/Map001.json", r#"{"displayName":"ポーション屋","events":[null]}"#.as_bytes()).unwrap();
    let proj = sess.finish().unwrap();
    let mut pcfg = st.load_project_config(&proj.id).unwrap();
    pcfg.glossary = "ポーション = Ramuan".to_string();
    st.save_project_config(&proj.id, &pcfg).unwrap();

    let client = LlmClient::new();
    let sum = run_translation(&st, &client, &proj.id, "sk-test", RunOptions::default(), CancellationToken::new(), None, None).await.unwrap();
    assert_eq!(sum.done, 1);
    let e = st.entries_for_project(&proj.id).unwrap().pop().unwrap();
    assert_eq!(e.translation, "Dia pergi berjalan dengan Ramuan");
    srv.abort();
}

#[tokio::test]
async fn mid_batch_cancel_flushes_completed_batch_and_keeps_rest_pending() {
    let seen = Arc::new(AtomicUsize::new(0));
    let ct = CancellationToken::new();
    let s2 = seen.clone();
    let ct2 = ct.clone();
    let (base_url, srv) = spawn_mock_server(move |_head, body| {
        let idx = s2.fetch_add(1, Ordering::SeqCst);
        let req: Value = serde_json::from_str(&body).unwrap();
        let user: Value = serde_json::from_str(req["messages"][1]["content"].as_str().unwrap()).unwrap();
        if idx == 1 {
            // Trigger cancel while second batch is in-flight
            ct2.cancel();
        }
        let mut map = serde_json::Map::new();
        for it in user["items"].as_array().unwrap() {
            map.insert(it["id"].as_i64().unwrap().to_string(), json!("Halo"));
        }
        (
            200,
            vec![],
            json!({
                "choices": [{ "finish_reason": "stop", "message": { "content": Value::Object(map).to_string() } }],
                "usage": { "prompt_tokens": 5, "completion_tokens": 5 }
            })
            .to_string(),
        )
    })
    .await;

    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("db.sqlite"), &dir.path().join("cache")).unwrap();
    let mut cfg = GlobalConfig::default();
    cfg.base_url = base_url;
    cfg.model = "plain-model".to_string();
    cfg.auto = false;
    cfg.batch_size = 1;
    cfg.concurrency = 1;
    cfg.delay = 0;
    cfg.fix_rounds = 0;
    st.save_global_config(&cfg).unwrap();

    let mut sess = st.begin_import("ja", "");
    sess.add_file_bytes(
        "data/Map001.json",
        r#"{"displayName":"村A","events":[null,{"pages":[{"list":[{"code":101,"indent":0,"parameters":["",0,0,2]},{"code":401,"indent":0,"parameters":["村B"]},{"code":101,"indent":0,"parameters":["",0,0,2]},{"code":401,"indent":0,"parameters":["村C"]},{"code":0,"indent":0,"parameters":[]}]}]}]}"#.as_bytes(),
    )
    .unwrap();
    let proj = sess.finish().unwrap();

    let client = LlmClient::new();
    let sum = run_translation(&st, &client, &proj.id, "sk-test", RunOptions::default(), ct, None, None)
        .await
        .unwrap();
    assert!(sum.stopped);
    let rows = st.entries_for_project(&proj.id).unwrap();
    assert!(rows.iter().any(|r| r.status == "done"), "completed batch must be flushed to SQLite");
    assert!(rows.iter().any(|r| r.status == "pending"), "remaining batch must stay pending");
    srv.abort();
}

#[tokio::test]
async fn zh_prompt_label_and_rejected_draft_saved_on_error() {
    use rpgtl_core::llm::lang_prompt_label;
    assert!(
        lang_prompt_label("zh").contains("Chinese"),
        "got {}",
        lang_prompt_label("zh")
    );

    let (base_url, srv) = spawn_mock_server(move |_head, body| {
        let req: Value = serde_json::from_str(&body).unwrap();
        let user: Value = serde_json::from_str(req["messages"][1]["content"].as_str().unwrap()).unwrap();
        let mut map = serde_json::Map::new();
        for it in user["items"].as_array().unwrap() {
            // Deliberately wrong number (16 instead of 15) to trigger num_diff rejection
            map.insert(it["id"].as_i64().unwrap().to_string(), json!("Serangan +16"));
        }
        (
            200,
            vec![],
            json!({
                "choices": [{ "finish_reason": "stop", "message": { "content": Value::Object(map).to_string() } }],
                "usage": { "prompt_tokens": 5, "completion_tokens": 5 }
            })
            .to_string(),
        )
    })
    .await;

    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("db.sqlite"), &dir.path().join("cache")).unwrap();
    let mut cfg = GlobalConfig::default();
    cfg.base_url = base_url;
    cfg.model = "plain-model".to_string();
    cfg.auto = false;
    cfg.batch_size = 1;
    cfg.concurrency = 1;
    cfg.delay = 0;
    cfg.fix_rounds = 0;
    st.save_global_config(&cfg).unwrap();

    let mut sess = st.begin_import("zh", "");
    sess.add_file_bytes("data/Map001.json", r#"{"displayName":"攻击+15","events":[null]}"#.as_bytes()).unwrap();
    let proj = sess.finish().unwrap();

    let client = LlmClient::new();
    let sum = run_translation(&st, &client, &proj.id, "sk-test", RunOptions::default(), CancellationToken::new(), None, None)
        .await
        .unwrap();
    assert_eq!(sum.error, 1);
    let e = st.entries_for_project(&proj.id).unwrap().pop().unwrap();
    assert_eq!(e.status, "error");
    assert_eq!(e.translation, "Serangan +16");
    assert!(!e.error.is_empty());

    srv.abort();
}

#[tokio::test]
async fn compressed_prompt_omits_empty_context_and_db_skips_context() {
    use rpgtl_core::llm::{build_messages, format_messages_json, PromptUnit};

    let msgs = build_messages(
        "ja",
        "id",
        &[PromptUnit {
            id: 0,
            text: "薬草".to_string(),
            speaker: String::new(),
            terms: vec![],
            notes: vec![],
            similar: None,
            hint: None,
            limit: None,
            max_chars: 12,
        }],
        &[],
        "",
    );
    let sys = &msgs[0].content;
    assert!(
        sys.chars().count() < 2200,
        "system prompt should be compact (<2200 chars), got {}",
        sys.chars().count()
    );
    for kw in ["⟦n⟧", "glossary", "similar", "max_chars", "JSON"] {
        assert!(sys.contains(kw), "compressed prompt missing rule keyword {kw}");
    }
    let user_val: Value = serde_json::from_str(&msgs[1].content).unwrap();
    assert!(
        user_val.get("context").is_none(),
        "empty context must be omitted from payload: {user_val}"
    );

    // OpenRouter cache_control gating
    let or_claude = format_messages_json(&msgs, true, "anthropic/claude-3.5-sonnet", true);
    assert_eq!(
        or_claude[0]["content"][0]["cache_control"]["type"],
        "ephemeral"
    );
    let or_ds = format_messages_json(&msgs, true, "deepseek/deepseek-chat", true);
    assert!(or_ds[0]["content"].is_string());
    let non_or = format_messages_json(&msgs, false, "anthropic/claude-3.5-sonnet", true);
    assert!(non_or[0]["content"].is_string());

    // Non-dialog database entries must not send context from preceding rows
    let seen_user = Arc::new(Mutex::new(Vec::<Value>::new()));
    let su2 = seen_user.clone();
    let (base_url, srv) = spawn_mock_server(move |_head, body| {
        let req: Value = serde_json::from_str(&body).unwrap();
        let u: Value = serde_json::from_str(req["messages"][1]["content"].as_str().unwrap()).unwrap();
        su2.lock().unwrap().push(u.clone());
        let mut map = serde_json::Map::new();
        for it in u["items"].as_array().unwrap() {
            map.insert(it["id"].as_i64().unwrap().to_string(), json!("Ramuan"));
        }
        (
            200,
            vec![],
            json!({
                "choices": [{ "finish_reason": "stop", "message": { "content": Value::Object(map).to_string() } }],
                "usage": { "prompt_tokens": 5, "completion_tokens": 5 }
            })
            .to_string(),
        )
    })
    .await;

    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("db.sqlite"), &dir.path().join("cache")).unwrap();
    let mut cfg = GlobalConfig::default();
    cfg.base_url = base_url;
    cfg.model = "plain-model".to_string();
    cfg.auto = false;
    cfg.batch_size = 1;
    cfg.concurrency = 1;
    cfg.delay = 0;
    cfg.fix_rounds = 0;
    st.save_global_config(&cfg).unwrap();

    let mut sess = st.begin_import("ja", "");
    sess.add_file_bytes(
        "data/Items.json",
        r#"[null,{"name":"薬草","description":"HPを回復する"},{"name":"毒消し草","description":"毒を治す"}]"#.as_bytes(),
    )
    .unwrap();
    let proj = sess.finish().unwrap();

    let client = LlmClient::new();
    let sum = run_translation(&st, &client, &proj.id, "sk-test", RunOptions::default(), CancellationToken::new(), None, None)
        .await
        .unwrap();
    assert_eq!(sum.done, 4);
    for req in seen_user.lock().unwrap().iter() {
        assert!(
            req.get("context").is_none(),
            "database batch should omit context, got {req}"
        );
    }

    srv.abort();
}


