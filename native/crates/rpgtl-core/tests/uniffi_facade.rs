use std::os::fd::IntoRawFd;
use std::sync::{Arc, Mutex};

use base64::Engine;
use rpgtl_core::{
    FfiEntryFilter, FfiNeighborDirection, FfiReviewIssueFilter, FfiSearchMode,
    FfiTranslationProgress, FfiTranslationSummary, ImportProgressListener, ProgressListener,
    RpgtlEngine,
};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct NoopImport;
impl ImportProgressListener for NoopImport {
    fn on_step(&self, _message: String, _current: u32, _total: u32) {}
}

#[derive(Default)]
struct RecordingListener {
    progress_calls: Mutex<u32>,
    completed: Mutex<Option<FfiTranslationSummary>>,
    errors: Mutex<Vec<String>>,
}
impl ProgressListener for RecordingListener {
    fn on_progress(&self, _p: FfiTranslationProgress) {
        *self.progress_calls.lock().unwrap() += 1;
    }
    fn on_complete(&self, summary: FfiTranslationSummary) {
        *self.completed.lock().unwrap() = Some(summary);
    }
    fn on_error(&self, message: String, _fatal: bool) {
        self.errors.lock().unwrap().push(message);
    }
}

fn spawn_sync_mock() -> (String, std::thread::JoinHandle<()>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tx.send(format!("http://{addr}/v1")).unwrap();
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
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
                    let head = String::from_utf8_lossy(&buf[..header_end]);
                    let cl = head
                        .lines()
                        .find_map(|l| l.to_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()))
                        .unwrap_or(0);
                    while buf.len() - header_end < cl {
                        let n = match sock.read(&mut chunk).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let req: Value = serde_json::from_slice(&buf[header_end..header_end + cl]).unwrap_or(json!({}));
                    let user: Value = serde_json::from_str(req["messages"][1]["content"].as_str().unwrap_or("{}")).unwrap_or(json!({}));
                    let mut map = serde_json::Map::new();
                    for it in user["items"].as_array().cloned().unwrap_or_default() {
                        let id = it["id"].as_i64().unwrap().to_string();
                        map.insert(id, json!("Halo Dunia"));
                    }
                    let resp_body = json!({
                        "choices": [{ "finish_reason": "stop", "message": { "content": Value::Object(map).to_string() } }],
                        "usage": { "prompt_tokens": 8, "completion_tokens": 4 }
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
    });
    (rx.recv().unwrap(), handle)
}

#[test]
fn full_uniffi_facade_lifecycle_mv_and_vx_ace_fd() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("rpgtl.db");
    let cache = dir.path().join("cache");
    let engine = RpgtlEngine::new(db.to_string_lossy().into(), cache.to_string_lossy().into()).unwrap();

    let (base_url, _srv) = spawn_sync_mock();
    let mut gcfg = engine.load_global_config().unwrap();
    gcfg.base_url = base_url;
    gcfg.model = "plain-model".to_string();
    gcfg.auto = false;
    gcfg.fix_rounds = 0;
    engine.save_global_config(gcfg).unwrap();

    // 1. Import VX Ace RGSS3A via raw detached Unix FD
    let rgss_fx: Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{}/tests/fixtures/rgss3a.json", env!("CARGO_MANIFEST_DIR"))).unwrap(),
    )
    .unwrap();
    let rgss_bytes = base64::engine::general_purpose::STANDARD
        .decode(rgss_fx["origB64"].as_str().unwrap())
        .unwrap();
    let rgss_path = dir.path().join("Game.rgss3a");
    std::fs::write(&rgss_path, &rgss_bytes).unwrap();
    let raw_fd = std::fs::File::open(&rgss_path).unwrap().into_raw_fd();
    let ace_proj = engine
        .import_rgss3a_fd(raw_fd, "ja".into(), "".into(), Box::new(NoopImport))
        .unwrap();
    assert_eq!(ace_proj.engine, "VX Ace");

    // 2. Import MV folder via ImportSessionHandle
    let sess = engine.begin_import("ja".into(), "".into()).unwrap();
    sess.add_file_bytes(
        "data/Map001.json".into(),
        r#"{"displayName":"始まりの村","events":[null,{"pages":[{"list":[{"code":101,"indent":0,"parameters":["",0,0,2,"アリス"]},{"code":401,"indent":0,"parameters":["こんにちは"]},{"code":0,"indent":0,"parameters":[]}]}]}]}"#.as_bytes().to_vec(),
    )
    .unwrap();
    let mv_proj = sess.finish(Box::new(NoopImport)).unwrap();
    assert_eq!(mv_proj.engine, "MV");

    engine.set_project_target(mv_proj.id.clone(), "id".into()).unwrap();
    let est = engine.estimate_cost(mv_proj.id.clone(), None).unwrap();
    assert!(est.items >= 2);

    // 3. Translate via start_translation + await_finish + ProgressListener
    let rec = Arc::new(RecordingListener::default());
    let rec_proxy = {
        struct Proxy(Arc<RecordingListener>);
        impl ProgressListener for Proxy {
            fn on_progress(&self, p: FfiTranslationProgress) { self.0.on_progress(p); }
            fn on_complete(&self, s: FfiTranslationSummary) { self.0.on_complete(s); }
            fn on_error(&self, m: String, f: bool) { self.0.on_error(m, f); }
        }
        Box::new(Proxy(rec.clone()))
    };
    let handle = engine
        .start_translation(mv_proj.id.clone(), "sk-test".into(), None, rec_proxy, None)
        .unwrap();
    let summary = handle.await_finish().unwrap();
    assert!(summary.done >= 2);
    assert!(*rec.progress_calls.lock().unwrap() >= 1);
    assert!(rec.completed.lock().unwrap().is_some());

    // 4. Review lifecycle
    let filter = FfiEntryFilter {
        status: None,
        category: None,
        search: String::new(),
        search_mode: FfiSearchMode::Loose,
        issue: FfiReviewIssueFilter::All,
    };
    let page = engine.query_entries(mv_proj.id.clone(), filter.clone(), 0, None).unwrap();
    assert!(page.total >= 2);
    let first_id = page.items[0].id;
    let next_id = engine
        .get_neighbor_entry_id(mv_proj.id.clone(), filter.clone(), first_id, FfiNeighborDirection::Next, None)
        .unwrap();
    assert!(next_id.is_some());
    let preview = engine.preview_filtered_action(mv_proj.id.clone(), filter.clone(), None).unwrap();
    assert_eq!(preview.total, page.total);

    let detail = engine.get_entry_detail(mv_proj.id.clone(), first_id).unwrap();
    assert_eq!(detail.translation, "Halo Dunia");
    engine.save_entry_edit(mv_proj.id.clone(), first_id, "Desa Awal".into(), true).unwrap();
    let br = engine
        .bulk_replace(mv_proj.id.clone(), filter.clone(), "Dunia".into(), "Game".into(), true, None)
        .unwrap();
    assert!(br.updated >= 1);

    let marked = engine.mark_retranslate_filtered(mv_proj.id.clone(), filter.clone(), None).unwrap();
    assert!(marked.entries >= 2);
    let rec2 = Box::new(RecordingListener::default());
    let h2 = engine
        .start_translation_filtered(mv_proj.id.clone(), "sk-test".into(), filter, rec2, None)
        .unwrap();
    assert!(h2.await_finish().unwrap().done >= 2);

    // 5. Export patch zip + VX Ace RGSS3A rebuild via FD
    let out_zip = dir.path().join("mv_patch.zip");
    let ex_mv = engine.export_patch_zip(mv_proj.id.clone(), "plain-model".into(), out_zip.to_string_lossy().into(), None).unwrap();
    assert!(ex_mv.ok && out_zip.exists());

    let out_rgss = dir.path().join("Game_out.rgss3a");
    let rgss_fd2 = std::fs::File::open(&rgss_path).unwrap().into_raw_fd();
    let ace_entries = engine
        .query_entries(
            ace_proj.id.clone(),
            FfiEntryFilter {
                status: None,
                category: None,
                search: String::new(),
                search_mode: FfiSearchMode::Loose,
                issue: FfiReviewIssueFilter::All,
            },
            0,
            None,
        )
        .unwrap();
    engine.save_entry_edit(ace_proj.id.clone(), ace_entries.items[0].id, "Ace Translated".into(), true).unwrap();
    let ex_ace = engine
        .export_rgss3a_rebuild_fd(
            ace_proj.id.clone(),
            "plain-model".into(),
            rgss_fd2,
            out_rgss.to_string_lossy().into(),
            None,
        )
        .unwrap();
    assert!(ex_ace.ok && out_rgss.exists() && ex_ace.replaced >= 1);

    // 6. Backup -> delete -> restore
    let bkp = dir.path().join("bkp.zip");
    let mut pcfg = engine.load_project_config(mv_proj.id.clone()).unwrap();
    pcfg.glossary = "アリス = Alice".into();
    engine.save_project_config(mv_proj.id.clone(), pcfg).unwrap();
    engine.build_backup(mv_proj.id.clone(), bkp.to_string_lossy().into()).unwrap();
    engine.delete_project(mv_proj.id.clone()).unwrap();
    let prev = engine.preview_restore(bkp.to_string_lossy().into()).unwrap();
    assert!(!prev.already_exists);
    let restored = engine.restore_backup(bkp.to_string_lossy().into(), false).unwrap();
    assert_eq!(restored.project_id, mv_proj.id);
    assert_eq!(engine.load_project_config(mv_proj.id).unwrap().glossary, "アリス = Alice");

    let stats = engine.storage_stats().unwrap();
    assert!(stats.project_count >= 2);
}
