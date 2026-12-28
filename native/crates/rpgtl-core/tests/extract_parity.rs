use std::collections::HashSet;

use base64::Engine;
use rpgtl_core::extract::{extract_file, normalize_data_path, scan_gaps, scan_scripts, ExtractOptions};
use rpgtl_core::plugins::{detect_message_plugins, parse_allow, parse_plugins_js};
use serde_json::Value;

fn load_fixture() -> Value {
    let path = format!("{}/tests/fixtures/extract_patch.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn assert_extracted_eq(got: &[rpgtl_core::extract::ExtractedEntry], exp: &Value, label: &str) {
    let arr = exp.as_array().unwrap();
    assert_eq!(got.len(), arr.len(), "{label}: count mismatch\ngot={got:#?}\nexp={arr:#?}");
    for (i, (g, e)) in got.iter().zip(arr.iter()).enumerate() {
        assert_eq!(g.file, e["file"].as_str().unwrap(), "{label}[{i}].file");
        assert_eq!(g.path, e["path"].as_str().unwrap(), "{label}[{i}].path");
        assert_eq!(g.kind, e["kind"].as_str().unwrap(), "{label}[{i}].kind");
        assert_eq!(g.category, e["category"].as_str().unwrap(), "{label}[{i}].category");
        assert_eq!(g.original, e["original"].as_str().unwrap(), "{label}[{i}].original");
        assert_eq!(g.line_count, e["lineCount"].as_u64().unwrap() as usize, "{label}[{i}].lineCount");
        if let Some(em) = e.get("meta").and_then(Value::as_object) {
            assert_eq!(Value::Object(em.clone()), g.meta, "{label}[{i}].meta");
        }
    }
}

#[test]
fn normalize_paths_and_plugins_detection_match_app_js() {
    let fx = load_fixture();
    for case in fx["normalizePaths"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let exp = case["expected"].as_str();
        assert_eq!(normalize_data_path(input).as_deref(), exp, "normalize_data_path({input:?})");
    }
    let plugins_text = fx["pluginsJsText"].as_str().unwrap();
    let exp_mp: Vec<String> = serde_json::from_value(fx["msgPlugins"].clone()).unwrap();
    assert_eq!(detect_message_plugins(plugins_text), exp_mp);

    let allow = parse_allow(fx["allowText"].as_str().unwrap());
    assert!(allow.auto);
    assert_eq!(allow.mz, vec!["MyPlug.Show.text"]);
    assert_eq!(allow.mv, vec!["D_TEXT"]);
}

#[test]
fn extract_file_matches_app_js_across_mv_ace_and_plugins() {
    let fx = load_fixture();
    let allow = parse_allow(fx["allowText"].as_str().unwrap());
    let opts = ExtractOptions {
        src: "ja".to_string(),
        allow: Some(allow),
        strict: true,
        skip_keys: true,
    };

    let got_map = extract_file("data/Map001.json", &fx["mvMap"], &opts);
    assert_extracted_eq(&got_map, &fx["extracted"]["mvMap"], "mvMap");

    let got_actors = extract_file("data/Actors.json", &fx["mvActors"], &opts);
    assert_extracted_eq(&got_actors, &fx["extracted"]["mvActors"], "mvActors");

    let got_sys = extract_file("data/System.json", &fx["mvSystem"], &opts);
    assert_extracted_eq(&got_sys, &fx["extracted"]["mvSystem"], "mvSystem");

    let pj = parse_plugins_js(fx["pluginsJsText"].as_str().unwrap()).unwrap();
    let got_plug = extract_file("js/plugins.js", &pj.arr, &opts);
    assert_extracted_eq(&got_plug, &fx["extracted"]["plugins"], "plugins");

    let got_ace = extract_file("Data/Map001.rvdata2", &fx["aceMap"], &opts);
    assert_extracted_eq(&got_ace, &fx["extracted"]["aceMap"], "aceMap");
}

#[test]
fn scan_gaps_and_scan_scripts_match_app_js() {
    let fx = load_fixture();
    let allow = parse_allow(fx["allowText"].as_str().unwrap());
    let opts = ExtractOptions {
        src: "ja".to_string(),
        allow: Some(allow),
        strict: true,
        skip_keys: true,
    };
    let got_map = extract_file("data/Map001.json", &fx["mvMap"], &opts);
    let mut covered = HashSet::new();
    for e in &got_map {
        for l in e.original.split('\n') {
            covered.insert(l.trim().to_string());
        }
        if let Some(sp) = e.meta.get("speaker").and_then(Value::as_str) {
            covered.insert(sp.trim().to_string());
        }
    }
    let gaps = scan_gaps("data/Map001.json", &fx["mvMap"], &covered);
    assert_eq!(gaps.len(), fx["mapGaps"].as_array().unwrap().len());

    let scripts_bytes = base64::engine::general_purpose::STANDARD
        .decode(fx["scriptsFixture"]["bytesB64"].as_str().unwrap())
        .unwrap();
    let diag = scan_scripts(&scripts_bytes).unwrap();
    assert_eq!(diag.total, fx["scriptsFixture"]["expected"]["total"].as_u64().unwrap() as usize);
    assert_eq!(diag.found.len(), 1);
    assert_eq!(diag.found[0].name, "Main");
    assert_eq!(diag.found[0].count, 1);
}

#[test]
fn double_quoted_read_multi_and_case_insensitive_data_path() {
    use rpgtl_core::extract::read_multi;

    let cmds = vec![
        serde_json::json!({"code": 355, "indent": 0, "parameters": ["$msg = \"こんにちは"]}),
        serde_json::json!({"code": 655, "indent": 0, "parameters": ["世界\""]}),
    ];
    let hit = read_multi(&cmds, 0).expect("double-quoted multi-line script string must parse");
    assert_eq!(hit.n, 2);
    assert_eq!(hit.segs, vec!["こんにちは".to_string(), "世界".to_string()]);

    assert_eq!(
        normalize_data_path("Data/Map001.json").as_deref(),
        Some("data/Map001.json")
    );
}

#[test]
fn scan_gaps_ignores_non_text_control_and_media_codes() {
    let map = serde_json::json!({
        "events": [
            null,
            {
                "pages": [{
                    "list": [
                        {"code": 101, "indent": 0, "parameters": ["シロクマ face image file", 0, 0, 2, "Hero Speaker Name"], "_original": "古いテキストのバックアップです"},
                        {"code": 45, "indent": 0, "parameters": ["this.character(7).requestBall(1)"]},
                        {"code": 111, "indent": 0, "parameters": [12, "This is a long script branch"]},
                        {"code": 118, "indent": 0, "parameters": ["label start here now"]},
                        {"code": 119, "indent": 0, "parameters": ["jump to next label"]},
                        {"code": 132, "indent": 0, "parameters": [{"name": "battle theme bgm track"}]},
                        {"code": 231, "indent": 0, "parameters": [1, "title background image file", 0, 0, 0, 0, 100, 100, 255, 0]},
                        {"code": 241, "indent": 0, "parameters": [{"name": "battle theme music track", "pan": 0, "pitch": 100, "volume": 90}]},
                        {"code": 250, "indent": 0, "parameters": [{"name": "sound effect click button", "pan": 0, "pitch": 100, "volume": 90}]},
                        {"code": 320, "indent": 0, "parameters": [1, "Hero Name Changed"]},
                        {"code": 355, "indent": 0, "parameters": ["play_voice(\"Audio/VOICE/970701a02\")"]},
                        {"code": 355, "indent": 0, "parameters": ["Graphics.loadFont(\"fonts/Amarante-Regular.ttf\")"]},
                        {"code": 356, "indent": 0, "parameters": ["CustomText Show hello world"]},
                        {"code": 0, "indent": 0, "parameters": []}
                    ]
                }]
            }
        ],
        "encryptionKey": "7a674153c63cff1ad7f0e261c369ab2c",
        "formula": "attack damage formula text",
        "b64": "AgAAAAgAAABkAAAAAQAAACAD",
        "note": "some internal plugin note text",
        "characterName": "hero walking sprite sheet",
        "battler_name": "dragon boss battler image"
    });
    let gaps = scan_gaps("data/Map001.json", &map, &HashSet::new());
    let labels: Vec<&str> = gaps.iter().map(|(k, _)| k.as_str()).collect();
    assert!(!labels.iter().any(|l| l.starts_with("kode 45 ")), "got {labels:?}");
    assert!(!labels.iter().any(|l| l.starts_with("kode 111 ")), "got {labels:?}");
    assert!(!labels.iter().any(|l| l.starts_with("kode 118 ")), "got {labels:?}");
    assert!(!labels.iter().any(|l| l.starts_with("kode 119 ")), "got {labels:?}");
    assert!(!labels.iter().any(|l| l.starts_with("kode 132 ")), "got {labels:?}");
    assert!(!labels.iter().any(|l| l.starts_with("kode 231 ")), "got {labels:?}");
    assert!(!labels.iter().any(|l| l.starts_with("kode 241 ")), "got {labels:?}");
    assert!(!labels.iter().any(|l| l.starts_with("kode 250 ")), "got {labels:?}");
    assert!(!labels.iter().any(|l| l.starts_with("kode 355 ")), "expected Audio/fonts path ignored, got {labels:?}");
    assert!(!labels.iter().any(|l| l.ends_with(".encryptionKey") || l.ends_with(".formula") || l.ends_with(".b64") || l.ends_with(".note") || l.ends_with(".characterName") || l.ends_with(".battler_name")), "got {labels:?}");
    let g101 = gaps.iter().find(|(k, _)| k.starts_with("kode 101 "));
    assert!(g101.is_some() && g101.unwrap().1.n == 1 && g101.unwrap().1.samples[0].contains("Hero Speaker"), "got {g101:?}");
    assert!(labels.iter().any(|l| l.starts_with("kode 320 ")), "expected 320 name change kept, got {labels:?}");
    assert!(labels.iter().any(|l| l.starts_with("kode 356 ")), "expected 356 plugin command kept, got {labels:?}");
    let trp = serde_json::json!([null, {"name": "Particle emitter description text"}]);
    assert!(scan_gaps("data/TrpParticles.json", &trp, &HashSet::new()).is_empty());
}

