use base64::Engine;
use rpgtl_core::marshal::{marshal_to_view, view_to_marshal};
use serde_json::{json, Value};

fn b64_dec(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(s).unwrap()
}

fn load_fixture() -> Value {
    let path = format!("{}/tests/fixtures/marshal.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn marshal_golden_cases_roundtrip_identically() {
    let fx = load_fixture();
    for case in fx["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let bytes = b64_dec(case["bytesB64"].as_str().unwrap());
        let expected_round = &case["round"];

        let decoded = marshal_to_view(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(&decoded, expected_round, "marshal_to_view mismatch for {name}");

        let reencoded = view_to_marshal(&decoded).unwrap_or_else(|e| panic!("{name} reencode: {e}"));
        let decoded2 = marshal_to_view(&reencoded).unwrap_or_else(|e| panic!("{name} redecode: {e}"));
        assert_eq!(decoded2, decoded, "round-trip mismatch for {name}");
    }
}

#[test]
fn marshal_object_link_and_implicit_event_command() {
    let fx = load_fixture();
    let link_bytes = b64_dec(fx["objectLinkCase"]["bytesB64"].as_str().unwrap());
    let exp = &fx["objectLinkCase"]["expectedView"];
    assert_eq!(&marshal_to_view(&link_bytes).unwrap(), exp);

    // Implicit RPG::EventCommand when {code, indent, parameters} lacks __c
    let cmd = json!({ "code": 401, "indent": 0, "parameters": ["Halo!"] });
    let bin = view_to_marshal(&cmd).unwrap();
    let back = marshal_to_view(&bin).unwrap();
    assert_eq!(back["__c"], "RPG::EventCommand");
    assert_eq!(back["code"], 401);
    assert_eq!(back["parameters"][0], "Halo!");
}

#[test]
fn marshal_invalid_and_deep_inputs_return_errors() {
    // Wrong version header
    assert!(marshal_to_view(&[4, 7, 0x30]).is_err());
    // Truncated header
    assert!(marshal_to_view(&[4]).is_err());
    // Truncated array
    assert!(marshal_to_view(&[4, 8, 0x5b, 0x07, 0x30]).is_err());
    // Invalid symbol link index
    assert!(marshal_to_view(&[4, 8, 0x3b, 0x0a]).is_err());
    // Invalid object link index
    assert!(marshal_to_view(&[4, 8, 0x40, 0x0a]).is_err());
    // Unsupported type tag
    assert!(marshal_to_view(&[4, 8, 0x3f]).is_err());

    // Deeply nested arrays exceeding recursion limit (256)
    let mut deep = vec![4u8, 8u8];
    for _ in 0..300 {
        deep.extend_from_slice(&[0x5b, 0x06]); // Array of len 1
    }
    deep.push(0x30);
    assert!(marshal_to_view(&deep).is_err());
}
