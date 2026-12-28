use std::io::Cursor;

use base64::Engine;
use rpgtl_core::diff_guard::diff_guard;
use rpgtl_core::marshal::{marshal_to_view, view_to_marshal};
use rpgtl_core::patch::{
    build_patch, export_patch_zip, export_rgss3a_patch, PatchBuildOptions, PatchEntry, PatchFile,
    PatchWrapOpts,
};
use rpgtl_core::plugins::parse_allow;
use rpgtl_core::rgss3a::{parse_rgss3a, read_rgss3a_entry};
use rpgtl_core::zip_io::ZipStreamReader;
use serde_json::{json, Value};

fn load_fixture() -> Value {
    let path = format!("{}/tests/fixtures/extract_patch.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn to_patch_entries(arr: &Value) -> Vec<PatchEntry> {
    arr.as_array()
        .unwrap()
        .iter()
        .map(|e| PatchEntry {
            file: e["file"].as_str().unwrap().to_string(),
            path: e["path"].as_str().unwrap().to_string(),
            kind: e["kind"].as_str().unwrap().to_string(),
            category: e["category"].as_str().unwrap().to_string(),
            original: e["original"].as_str().unwrap().to_string(),
            translation: e["translation"].as_str().unwrap().to_string(),
            status: e["status"].as_str().unwrap().to_string(),
            meta: e.get("meta").cloned().unwrap_or_else(|| json!({})),
        })
        .collect()
}

#[test]
fn build_patch_and_diff_guard_match_app_js_golden_fixture() {
    let fx = load_fixture();
    let allow = parse_allow(fx["allowText"].as_str().unwrap());
    let orig_map = &fx["mvMap"];
    let entries = to_patch_entries(&fx["patch"]["entries"]);

    let res = build_patch(
        &[PatchFile {
            path: "data/Map001.json".to_string(),
            text: serde_json::to_string(orig_map).unwrap(),
        }],
        &entries,
        &PatchBuildOptions {
            model: "test-model".to_string(),
            wrap: Some(PatchWrapOpts {
                width: 32.0,
                face: 28.0,
                rows: 2,
                tag: false,
                px: false,
                font: "Arial".to_string(),
                font_size: 28.0,
                measurer: None,
            }),
            notes: vec![],
            allow: Some(allow.clone()),
            src: "ja".to_string(),
        },
    );

    assert!(res.ok, "build_patch failed: {:?}", res.problems);
    assert!(res.problems.is_empty());
    assert_eq!(res.stat.files, fx["patch"]["stat"]["files"].as_u64().unwrap() as usize);
    assert_eq!(res.stat.applied, fx["patch"]["stat"]["applied"].as_u64().unwrap() as usize);
    assert_eq!(res.stat.wrapped, fx["patch"]["stat"]["wrapped"].as_u64().unwrap() as usize);
    assert_eq!(res.stat.paged, fx["patch"]["stat"]["paged"].as_u64().unwrap() as usize);
    let patched_json: Value = serde_json::from_slice(&res.files[0].1).unwrap();
    assert_eq!(patched_json, fx["patch"]["patchedMap"]);

    // Tampered file must fail diff_guard
    let mut tampered = orig_map.clone();
    tampered["events"][1]["pages"][0]["list"][5]["code"] = json!(999);
    let probs = diff_guard(orig_map, &tampered, "data/Map001.json", Some(&allow), "ja");
    assert!(!probs.is_empty(), "tampered event code must be rejected by diff_guard");
}

#[test]
fn build_patch_wordwrap_and_mismatch_resilience_and_vx_ace_rgss3a_export() {
    let fx = load_fixture();
    let orig_map = &fx["mvMap"];
    let allow = parse_allow(fx["allowText"].as_str().unwrap());

    // Mismatch resilience: corrupt one entry's original text -> dropped into warnings, rest applied
    let mut entries = to_patch_entries(&fx["patch"]["entries"]);
    let bad_idx = entries.iter().position(|e| e.kind == "choice").unwrap();
    entries[bad_idx].original = "WRONG_ORIGINAL".to_string();

    let res = build_patch(
        &[PatchFile {
            path: "data/Map001.json".to_string(),
            text: serde_json::to_string(orig_map).unwrap(),
        }],
        &entries,
        &PatchBuildOptions {
            model: "m".to_string(),
            wrap: Some(PatchWrapOpts {
                width: 32.0,
                face: 28.0,
                rows: 4,
                tag: true,
                px: false,
                font: "Arial".to_string(),
                font_size: 28.0,
                measurer: None,
            }),
            notes: vec![],
            allow: Some(allow.clone()),
            src: "ja".to_string(),
        },
    );
    assert!(res.ok, "problems: {:?}", res.problems);
    assert_eq!(res.stat.mismatch, 1);
    assert_eq!(res.stat.tagged, 1);
    let patched: Value = serde_json::from_slice(&res.files[0].1).unwrap();
    let line0 = patched["events"][1]["pages"][0]["list"][1]["parameters"][0].as_str().unwrap();
    assert!(line0.starts_with("<WordWrap>"), "got: {line0}");

    // Zip export includes patch-report.txt
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("patch.zip");
    export_patch_zip(&zip_path, &res).unwrap();
    let mut zr = ZipStreamReader::open(std::fs::File::open(&zip_path).unwrap()).unwrap();
    assert!(zr.read_entry_bytes("patch-report.txt").is_ok());

    // VX Ace .rvdata2 round-trip + RGSS3A rebuild
    let ace_fx: Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{}/tests/fixtures/rgss3a.json", env!("CARGO_MANIFEST_DIR"))).unwrap(),
    )
    .unwrap();
    let orig_rgss = base64::engine::general_purpose::STANDARD
        .decode(ace_fx["origB64"].as_str().unwrap())
        .unwrap();
    let orig_sys_rv = base64::engine::general_purpose::STANDARD
        .decode(ace_fx["expectedSystemB64"].as_str().unwrap())
        .unwrap();
    let orig_sys_view = marshal_to_view(&orig_sys_rv).unwrap();

    let ace_res = build_patch(
        &[PatchFile {
            path: "Data/System.rvdata2".to_string(),
            text: serde_json::to_string(&orig_sys_view).unwrap(),
        }],
        &[PatchEntry {
            file: "Data/System.rvdata2".to_string(),
            path: "[\"game_title\"]".to_string(),
            kind: "field".to_string(),
            category: "system".to_string(),
            original: "テスト".to_string(),
            translation: "Game Terjemahan".to_string(),
            status: "done".to_string(),
            meta: json!({}),
        }],
        &PatchBuildOptions {
            model: "m".to_string(),
            wrap: None,
            notes: vec![],
            allow: None,
            src: "ja".to_string(),
        },
    );
    assert!(ace_res.ok, "ace patch failed: {:?}", ace_res.problems);
    let _ = view_to_marshal;

    let mut rebuilt = Vec::new();
    let rep = export_rgss3a_patch(&mut Cursor::new(&orig_rgss), &mut rebuilt, &ace_res).unwrap();
    assert_eq!(rep.replaced, 1);

    let mut rc = Cursor::new(&rebuilt);
    let hdr = parse_rgss3a(&mut rc).unwrap();
    let sys_ent = hdr.entries.iter().find(|e| e.name == "Data/System.rvdata2").unwrap();
    let decrypted = read_rgss3a_entry(&mut rc, sys_ent).unwrap();
    let view_back = marshal_to_view(&decrypted).unwrap();
    assert_eq!(view_back["game_title"], "Game Terjemahan");
}
