#[test]
fn fixtures_and_vocab_assets_exist_and_parse() {
    for name in ["text_vocab", "marshal", "rgss3a", "extract_patch", "backup"] {
        let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
        let raw = std::fs::read_to_string(&path).expect(&path);
        let v: serde_json::Value = serde_json::from_str(&raw).expect(&path);
        assert!(v.is_object(), "{name} must be a JSON object");
    }
    assert!(rpgtl_core::vocab_asset_counts().id_w > 100);
}
