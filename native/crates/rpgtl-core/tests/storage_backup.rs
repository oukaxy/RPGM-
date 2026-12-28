use base64::Engine;
use rpgtl_core::backup::{build_backup_v1, preview_restore_v1, restore_backup_v1};
use rpgtl_core::config::{GlobalConfig, ProjectConfig, BACKUP_VERSION, PAGE_SIZE};
use rpgtl_core::error::RpgtlError;
use rpgtl_core::storage::{
    EntryFilter, NeighborDirection, ReviewIssueFilter, SearchMode, Storage,
};
use rpgtl_core::zip_io::{write_zip_to_file, ZipStreamReader};
use serde_json::{json, Value};

#[test]
fn schema_cascade_and_per_project_settings_isolation() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("rpgtl.db");
    let cache = dir.path().join("cache");
    let st = Storage::open(&db, &cache).unwrap();

    let mut gcfg = GlobalConfig::default();
    gcfg.defaults.style = "Default Global Style".to_string();
    st.save_global_config(&gcfg).unwrap();

    let mut s1 = st.begin_import("ja", "");
    s1.add_file_bytes("data/Map001.json", r#"{"displayName":"村A","events":[null]}"#.as_bytes()).unwrap();
    let p1 = s1.finish().unwrap();

    let mut s2 = st.begin_import("ja", "");
    s2.add_file_bytes("data/Map001.json", r#"{"displayName":"村B","events":[null]}"#.as_bytes()).unwrap();
    let p2 = s2.finish().unwrap();

    assert_eq!(st.load_project_config(&p1.id).unwrap().style, "Default Global Style");
    let mut cfg1 = st.load_project_config(&p1.id).unwrap();
    cfg1.glossary = "アリス = Alice".to_string();
    cfg1.wrap_width = 32;
    st.save_project_config(&p1.id, &cfg1).unwrap();

    let cfg2 = st.load_project_config(&p2.id).unwrap();
    assert_eq!(cfg2.glossary, "");
    assert_eq!(cfg2.wrap_width, 48);

    // Delete cascades entries and orig_files
    assert_eq!(st.list_projects().unwrap().len(), 2);
    st.delete_project(&p1.id).unwrap();
    assert_eq!(st.list_projects().unwrap().len(), 1);
    assert!(st.orig_files_for_project(&p1.id).unwrap().is_empty());
    assert!(st.entries_for_project(&p1.id).unwrap().is_empty());
}

#[test]
fn import_zip_with_embedded_rgss3a_and_cleanup_temp() {
    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("rpgtl.db"), &dir.path().join("cache")).unwrap();
    let rgss_fx: Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{}/tests/fixtures/rgss3a.json", env!("CARGO_MANIFEST_DIR"))).unwrap(),
    )
    .unwrap();
    let rgss_bytes = base64::engine::general_purpose::STANDARD
        .decode(rgss_fx["origB64"].as_str().unwrap())
        .unwrap();

    let zip_path = dir.path().join("game.zip");
    write_zip_to_file(&zip_path, &[("Game.rgss3a".to_string(), rgss_bytes)], false).unwrap();

    let mut sess = st.begin_import("ja", "");
    sess.add_zip_file(std::fs::File::open(&zip_path).unwrap()).unwrap();
    let proj = sess.finish().unwrap();
    assert_eq!(proj.engine, "VX Ace");
    assert!(proj.total >= 2);
    assert!(std::fs::read_dir(dir.path().join("cache")).unwrap().count() == 0, "temp rgss3a must be deleted");
}

#[test]
fn review_pagination_filters_search_bulk_replace_scan_and_reset() {
    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("rpgtl.db"), &dir.path().join("cache")).unwrap();

    let mut list = vec![];
    for i in 0..120 {
        list.push(json!({ "code": 101, "indent": 0, "parameters": ["", 0, 0, 2, "アリス"] }));
        list.push(json!({ "code": 401, "indent": 0, "parameters": [format!("こんにちは {i}")] }));
    }
    list.push(json!({ "code": 0, "indent": 0, "parameters": [] }));
    let map_json = json!({ "displayName": "村", "events": [null, { "pages": [{ "list": list }] }] });

    let mut sess = st.begin_import("ja", "");
    sess.add_file_bytes("data/Map001.json", map_json.to_string().as_bytes()).unwrap();
    let proj = sess.finish().unwrap();
    let pcfg = ProjectConfig::default();

    let entries = st.entries_for_project(&proj.id).unwrap();
    let dialogs: Vec<_> = entries.iter().filter(|e| e.category == "dialog").collect();
    assert_eq!(dialogs.len(), 120);

    // Edit several dialogs to test filters
    st.update_entry_manual(&proj.id, dialogs[0].id, "Halo \\C[2]teman\\C[0] dunia", false).unwrap();
    st.update_entry_manual(&proj.id, dialogs[1].id, "Halo teman", false).unwrap(); // mark as edited
    // Make dialog 2 'done' with stray kanji, dialog 3 'done' with foreign word, dialog 4 'done' with long line
    st.set_entry_translation_status(dialogs[2].id, "Halo 漢字", "done", "", false).unwrap();
    st.set_entry_translation_status(dialogs[3].id, "Halo obrigado muito", "done", "", false).unwrap();
    st.set_entry_translation_status(dialogs[4].id, &"kata ".repeat(15), "done", "", false).unwrap();
    // Dialog 5 same as original (left untranslated)
    st.set_entry_translation_status(dialogs[5].id, &dialogs[5].original, "done", "", false).unwrap();
    // Dialog 6 manually edited with foreign word -> scan_done_entries must NOT touch it!
    st.update_entry_manual(&proj.id, dialogs[6].id, "Halo obrigado", true).unwrap();
    // Dialog 7 flagged check_later
    st.set_entry_flags(&proj.id, dialogs[7].id, None, Some(true), None).unwrap();

    // Pagination
    let f_all = EntryFilter {
        project_id: proj.id.clone(),
        category: Some("dialog".to_string()),
        ..Default::default()
    };
    let page0 = st.query_entries_page(&f_all, 0, None).unwrap();
    assert_eq!(page0.items.len(), PAGE_SIZE as usize);
    assert_eq!(page0.total, 120);
    let page2 = st.query_entries_page(&f_all, 2, None).unwrap();
    assert_eq!(page2.items.len(), 20);

    // Neighbor across page boundary
    let last_on_p0 = page0.items.last().unwrap().id;
    let first_on_p1 = st.get_neighbor_entry_id(&f_all, last_on_p0, NeighborDirection::Next, None).unwrap();
    assert_eq!(first_on_p1, Some(dialogs[50].id));

    // Issue filters
    let mut f_stray = f_all.clone();
    f_stray.issue = ReviewIssueFilter::Stray;
    // dialogs[2] ("Halo 漢字") and dialogs[5] (left untranslated Japanese)
    assert_eq!(st.query_entries_page(&f_stray, 0, None).unwrap().total, 2);

    let mut f_for = f_all.clone();
    f_for.issue = ReviewIssueFilter::Foreign;
    assert_eq!(st.query_entries_page(&f_for, 0, None).unwrap().total, 2);

    let mut f_long = f_all.clone();
    f_long.issue = ReviewIssueFilter::LongLine;
    assert_eq!(st.query_entries_page(&f_long, 0, None).unwrap().total, 1);

    let mut f_same = f_all.clone();
    f_same.issue = ReviewIssueFilter::LeftUntranslated;
    assert_eq!(st.query_entries_page(&f_same, 0, None).unwrap().total, 1);

    let mut f_check = f_all.clone();
    f_check.status = Some("check_later".to_string());
    assert_eq!(st.query_entries_page(&f_check, 0, None).unwrap().total, 1);

    // Invalid regex returns InvalidRegex without panic
    let mut f_bad_re = f_all.clone();
    f_bad_re.search = "([unclosed".to_string();
    f_bad_re.search_mode = SearchMode::Regex;
    assert!(matches!(
        st.query_entries_page(&f_bad_re, 0, None),
        Err(RpgtlError::InvalidRegex(_))
    ));

    // Bulk replace respects escape codes
    let mut f_d0 = f_all.clone();
    f_d0.search = "Halo".to_string();
    f_d0.search_mode = SearchMode::Exact;
    let mut cfg_with_esc = pcfg;
    cfg_with_esc.wrap_width = 48;
    st.update_entry_manual(&proj.id, dialogs[0].id, "Halo \\C[2]Halo\\C[0] dunia", true).unwrap();
    let br = st.bulk_replace_respecting_escapes(&f_d0, "Halo", "Hai", true, None).unwrap();
    assert!(br.updated >= 1);
    let d0_after = st.get_entry_detail(&proj.id, dialogs[0].id).unwrap();
    assert_eq!(d0_after.translation, "Hai \\C[2]Hai\\C[0] dunia");

    // Same original apply (skip skipped entries)
    let same_cnt = st.count_same_original(&proj.id, dialogs[0].id, "TestSame").unwrap();
    assert_eq!(same_cnt.count, 0);

    // scan_done_entries marks broken 'done' entries as 'error', never touches 'edited'
    let scanned = st.scan_done_entries(&proj.id).unwrap();
    assert!(scanned >= 3); // stray, foreign, long/left_untranslated
    assert_eq!(st.get_entry_detail(&proj.id, dialogs[2].id).unwrap().status, "error");
    assert_eq!(st.get_entry_detail(&proj.id, dialogs[6].id).unwrap().status, "edited");

    // preview_filtered_action + reset_categories
    let prev = st.preview_filtered_action(&f_all, None).unwrap();
    assert_eq!(prev.total, 120);
    let reset_n = st.reset_categories(&proj.id, &["dialog".to_string()]).unwrap();
    assert!(reset_n > 0);
    assert_eq!(st.get_entry_detail(&proj.id, dialogs[0].id).unwrap().status, "pending");
}

#[test]
fn backup_v1_roundtrip_isolation_collision_and_rejections() {
    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("rpgtl.db"), &dir.path().join("cache")).unwrap();

    // Project A (to back up)
    let mut sa = st.begin_import("ja", "");
    sa.add_file_bytes("data/Map001.json", r#"{"displayName":"村A","events":[null]}"#.as_bytes()).unwrap();
    let pa = sa.finish().unwrap();
    let mut cfga = st.load_project_config(&pa.id).unwrap();
    cfga.glossary = "村A = Desa A".to_string();
    st.save_project_config(&pa.id, &cfga).unwrap();
    let ea = st.entries_for_project(&pa.id).unwrap();
    st.update_entry_manual(&pa.id, ea[0].id, "Desa A", true).unwrap();

    // Project B (must remain untouched when A is restored)
    let mut sb = st.begin_import("ja", "");
    sb.add_file_bytes("data/Map001.json", r#"{"displayName":"村B","events":[null]}"#.as_bytes()).unwrap();
    let pb = sb.finish().unwrap();
    let mut cfgb = st.load_project_config(&pb.id).unwrap();
    cfgb.glossary = "村B = Desa B".to_string();
    st.save_project_config(&pb.id, &cfgb).unwrap();

    let backup_zip = dir.path().join("backup_a.zip");
    build_backup_v1(&st, &pa.id, &backup_zip).unwrap();

    // Verify manifest structure matches web v1
    let mut zr = ZipStreamReader::open(std::fs::File::open(&backup_zip).unwrap()).unwrap();
    let manifest: Value = serde_json::from_slice(&zr.read_entry_bytes("manifest.json").unwrap()).unwrap();
    assert_eq!(manifest["app"], "rpgtl-backup");
    assert_eq!(manifest["version"], BACKUP_VERSION);
    assert!(manifest["settings"].get("apiKey").is_none());

    // Collision preview does not mutate DB
    let preview = preview_restore_v1(&st, &backup_zip).unwrap();
    assert!(preview.already_exists);
    assert_eq!(preview.backup_done, 1);

    // Modify A's glossary, then restore overwrite=true -> only A restored, B untouched
    let mut cfga_mod = st.load_project_config(&pa.id).unwrap();
    cfga_mod.glossary = "CHANGED".to_string();
    st.save_project_config(&pa.id, &cfga_mod).unwrap();

    let restored = restore_backup_v1(&st, &backup_zip, true).unwrap();
    assert_eq!(restored.project.id, pa.id);
    assert_eq!(st.load_project_config(&pa.id).unwrap().glossary, "村A = Desa A");
    assert_eq!(st.load_project_config(&pb.id).unwrap().glossary, "村B = Desa B");

    // langFile: true backup roundtrip preserves engine, lang_file flag, and BOM metadata
    let lang_zip = dir.path().join("lang_backup.zip");
    let mut sl = st.begin_import_lang("en");
    let lang_bytes = b"\xEF\xBB\xBF{\r\n    \"Actors\": {\r\n        \"name\": \"Liz\"\r\n    }\r\n}";
    sl.add_file_bytes("en.json", lang_bytes).unwrap();
    let pl = sl.finish().unwrap();
    assert!(pl.lang_file);
    assert_eq!(pl.bom.get("languages/en.json").copied(), Some(true));
    build_backup_v1(&st, &pl.id, &lang_zip).unwrap();

    let lang_prev = preview_restore_v1(&st, &lang_zip).unwrap();
    assert!(lang_prev.already_exists);
    assert_eq!(lang_prev.engine, "File bahasa");
    let lang_restored = restore_backup_v1(&st, &lang_zip, true).unwrap();
    assert!(lang_restored.project.lang_file);
    assert_eq!(lang_restored.project.bom.get("languages/en.json").copied(), Some(true));
    assert_eq!(st.get_project(&pl.id).unwrap().engine, "File bahasa");
    assert_eq!(st.load_project_config(&pb.id).unwrap().glossary, "村B = Desa B");

    // Reject BAD_PATH in orig
    let bad_zip = dir.path().join("bad_backup.zip");
    let bad_manifest = json!({
        "app": "rpgtl-backup",
        "version": 1,
        "date": "2026-12-28T00:00:00Z",
        "project": { "id": "pbad1", "engine": "MZ", "src": "ja", "tgt": "id" },
        "entries": 0,
        "done": 0,
        "settings": {},
        "orig": [{ "file": "orig/0.txt", "path": "../evil.json" }]
    });
    write_zip_to_file(
        &bad_zip,
        &[
            ("manifest.json".to_string(), bad_manifest.to_string().into_bytes()),
            ("entries.json".to_string(), b"[]".to_vec()),
            ("orig/0.txt".to_string(), b"{}".to_vec()),
        ],
        true,
    )
    .unwrap();
    assert!(matches!(restore_backup_v1(&st, &bad_zip, true), Err(RpgtlError::Backup(_))));
    assert!(st.get_project("pbad1").is_err());
}

#[test]
fn bulk_replace_literal_dollar_and_game_zip_rejects_zip_slip() {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("db.sqlite"), &dir.path().join("cache")).unwrap();
    let mut sess = st.begin_import("ja", "");
    sess.add_file_bytes(
        "data/Map001.json",
        r#"{"displayName":"金貨","events":[null]}"#.as_bytes(),
    )
    .unwrap();
    let proj = sess.finish().unwrap();
    let eid = st.entries_for_project(&proj.id).unwrap()[0].id;
    st.update_entry_manual(&proj.id, eid, r"\C[2]gold coin", true).unwrap();

    let br = st
        .bulk_replace_respecting_escapes(
            &EntryFilter {
                project_id: proj.id.clone(),
                ..Default::default()
            },
            "gold",
            "$100",
            true,
            None,
        )
        .unwrap();
    assert_eq!(br.updated, 1);
    assert_eq!(
        st.get_entry_detail(&proj.id, eid).unwrap().translation,
        r"\C[2]$100 coin"
    );

    // Game zip with ../ zip-slip entry must return typed RpgtlError::Zip
    let slip_zip = dir.path().join("slip.zip");
    {
        let f = std::fs::File::create(&slip_zip).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file("../evil.json", SimpleFileOptions::default()).unwrap();
        zw.write_all(b"{}").unwrap();
        zw.finish().unwrap();
    }
    let mut sess2 = st.begin_import("ja", "");
    let res = sess2.add_zip_file(std::fs::File::open(&slip_zip).unwrap());
    assert!(matches!(res, Err(RpgtlError::Zip(_))));
}

#[test]
fn preview_dedup_scales_latin_tokens_and_where_pushdown_matches_filters() {
    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("rpgtl.db"), &dir.path().join("cache")).unwrap();

    // 100 identical Latin entries (100 chars each = 10,000 raw chars, but 1 unique string)
    let long_en = "Hello adventurer, please bring me ten healing herbs from the northern forest before sunset tonight.";
    assert!(long_en.len() >= 95);
    let mut list = vec![];
    for i in 0..100 {
        list.push(json!({ "code": 101, "indent": 0, "parameters": ["", 0, 0, 2] }));
        list.push(json!({ "code": 401, "indent": 0, "parameters": [long_en] }));
        if i == 0 {
            // unique entry to verify reviewed/unchecked/category pushdown
            list.push(json!({ "code": 101, "indent": 0, "parameters": ["", 0, 0, 2] }));
            list.push(json!({ "code": 401, "indent": 0, "parameters": ["Welcome back hero to the quiet village square today."] }));
        }
    }
    list.push(json!({ "code": 0, "indent": 0, "parameters": [] }));
    let map_json = json!({ "displayName": "Town Square", "events": [null, { "pages": [{ "list": list }] }] });

    let mut sess = st.begin_import("en", "");
    sess.add_file_bytes("data/Map001.json", map_json.to_string().as_bytes()).unwrap();
    let proj = sess.finish().unwrap();

    let f_dialog = EntryFilter {
        project_id: proj.id.clone(),
        category: Some("dialog".to_string()),
        ..Default::default()
    };
    let prev = st.preview_filtered_action(&f_dialog, None).unwrap();
    assert_eq!(prev.total, 101);
    // Deduplicated (2 unique strings ~150 chars * 0.3 = 45 body + 30 item overhead + 400 prompt < 1000 tokens, NOT 10,000+)
    assert!(
        prev.est_tokens_in < 1000,
        "expected deduplicated scaled tokens_in < 1000, got {}",
        prev.est_tokens_in
    );
    assert!(
        prev.est_tokens_out < 200,
        "expected deduplicated scaled tokens_out < 200, got {}",
        prev.est_tokens_out
    );

    // Status pushdown: done/edited/unchecked/check_later/error
    let dialogs = st.query_entries_page(&f_dialog, 0, None).unwrap().items;
    st.set_entry_translation_status(dialogs[0].id, "Terjemahan A", "done", "", false).unwrap();
    st.set_entry_translation_status(dialogs[1].id, "Terjemahan B", "done", "", true).unwrap();
    st.set_entry_flags(&proj.id, dialogs[2].id, None, Some(true), None).unwrap();
    st.set_entry_translation_status(dialogs[3].id, "Draf gagal", "error", "Angka berbeda", false).unwrap();

    let f_uncheck = EntryFilter {
        status: Some("unchecked".to_string()),
        ..f_dialog.clone()
    };
    assert_eq!(st.query_entries_page(&f_uncheck, 0, None).unwrap().total, 1);
    assert_eq!(st.collect_filtered_ids(&f_uncheck, None).unwrap(), vec![dialogs[0].id]);

    let f_later = EntryFilter {
        status: Some("check_later".to_string()),
        ..f_dialog.clone()
    };
    assert_eq!(st.collect_filtered_ids(&f_later, None).unwrap(), vec![dialogs[2].id]);

    // Neighbor across full list with pushdown fast path
    assert_eq!(
        st.get_neighbor_entry_id(&f_dialog, dialogs[0].id, NeighborDirection::NextError, None).unwrap(),
        Some(dialogs[3].id)
    );
    assert_eq!(
        st.get_neighbor_entry_id(&f_dialog, dialogs[1].id, NeighborDirection::Prev, None).unwrap(),
        Some(dialogs[0].id)
    );
    // Current id outside filtered set returns None for Prev/Next
    let f_err = EntryFilter {
        status: Some("error".to_string()),
        ..f_dialog.clone()
    };
    assert_eq!(
        st.get_neighbor_entry_id(&f_err, dialogs[0].id, NeighborDirection::Next, None).unwrap(),
        None
    );
}

#[test]
fn storage_todo_filter_bulk_replace_fast_path_same_file_sim_and_vacuum() {
    let dir = tempfile::tempdir().unwrap();
    let st = Storage::open(&dir.path().join("rpgtl.db"), &dir.path().join("cache")).unwrap();

    // Verify todo_entries_for_project skips done/edited/skipped and filters categories
    let mut sess = st.begin_import("ja", "");
    sess.add_file_bytes(
        "data/Items.json",
        r#"[null,{"name":"薬草","description":"HPを回復する"}]"#.as_bytes(),
    )
    .unwrap();
    sess.add_file_bytes(
        "data/Map001.json",
        r#"{"displayName":"村","events":[null,{"pages":[{"list":[{"code":101,"indent":0,"parameters":["",0,0,2]},{"code":401,"indent":0,"parameters":["こんにちは勇者さま"]},{"code":101,"indent":0,"parameters":["",0,0,2]},{"code":401,"indent":0,"parameters":["こんにちは勇者さん"]},{"code":0,"indent":0,"parameters":[]}]}]}]}"#.as_bytes(),
    )
    .unwrap();
    let proj = sess.finish().unwrap();

    let all = st.entries_for_project(&proj.id).unwrap();
    let first_item = all.iter().find(|e| e.file == "data/Items.json").unwrap();
    st.set_entry_translation_status(first_item.id, "Ramuan", "done", "", false).unwrap();

    assert_eq!(
        st.todo_entries_for_project(&proj.id, Some(&[])).unwrap().len(),
        0
    );
    let todo_all = st.todo_entries_for_project(&proj.id, None).unwrap();
    assert_eq!(todo_all.len(), all.len() - 1);
    let todo_dialog = st
        .todo_entries_for_project(&proj.id, Some(&["dialog".to_string()]))
        .unwrap();
    assert_eq!(todo_dialog.len(), 2);

    // Verify bulk_replace fast path preserves escape codes
    st.update_entry_manual(&proj.id, todo_dialog[0].id, r"\C[1]Halo pahlawan", true).unwrap();
    let br = st
        .bulk_replace_respecting_escapes(
            &EntryFilter {
                project_id: proj.id.clone(),
                category: Some("dialog".to_string()),
                ..Default::default()
            },
            "Halo",
            "Hai",
            true,
            None,
        )
        .unwrap();
    assert_eq!(br.updated, 1);
    assert_eq!(
        st.get_entry_detail(&proj.id, todo_dialog[0].id).unwrap().translation,
        r"\C[1]Hai pahlawan"
    );

    // Same-file similar entry is prioritized over earlier rows from another file
    let detail = st.get_entry_detail(&proj.id, todo_dialog[1].id).unwrap();
    assert!(
        detail.similar_refs.iter().any(|s| s.id == todo_dialog[0].id),
        "expected same-file similar entry, got {:?}",
        detail.similar_refs
    );

    // Verify composite index idx_entries_proj_orig_sp exists
    assert!(st.has_index("idx_entries_proj_orig_sp").unwrap());

    // Populate large cache and ensure clear_cache shrinks DB+WAL bytes via VACUUM + checkpoint
    let big: Vec<(String, String)> = (0..500)
        .map(|i| (format!("k{i}"), "x".repeat(4000)))
        .collect();
    st.cache_put_many(&big).unwrap();
    let wal_path = dir.path().join("rpgtl.db-wal");
    let total_bytes = || {
        st.storage_stats().unwrap().db_bytes
            + std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0)
    };
    let before = total_bytes();
    st.clear_cache().unwrap();
    let after = total_bytes();
    assert!(
        after < before,
        "expected VACUUM after clear_cache to shrink DB+WAL ({after} < {before})"
    );
}


