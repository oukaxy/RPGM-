use rpgtl_core::{glossary, vocab};
use serde_json::Value;

fn load_fixture() -> Value {
    let path = format!("{}/tests/fixtures/text_vocab.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn lang_info_matches_app_js() {
    let fx = load_fixture();
    for case in fx["langInfo"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let exp = &case["expected"];
        let got = vocab::lang_info(input);
        assert_eq!(got.lang.as_deref(), exp["lang"].as_str(), "lang for {input:?}");
        assert_eq!(got.mixed, exp["mixed"].as_bool().unwrap(), "mixed for {input:?}");
        assert_eq!(got.sure, exp["sure"].as_bool().unwrap(), "sure for {input:?}");
        assert!((got.id - exp["id"].as_f64().unwrap()).abs() < 1e-9, "id for {input:?}: {} vs {}", got.id, exp["id"]);
        assert!((got.en - exp["en"].as_f64().unwrap()).abs() < 1e-9, "en for {input:?}: {} vs {}", got.en, exp["en"]);
    }
}

#[test]
fn lang_allowed_en_matches_app_js() {
    let fx = load_fixture();
    for case in fx["langAllowedEn"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let exp = case["expected"].as_bool().unwrap();
        assert_eq!(vocab::lang_allowed(input, "en", None), exp, "lang_allowed for {input:?}");
    }
}

#[test]
fn fix_kana_and_stray_match_app_js() {
    let fx = load_fixture();
    for case in fx["fixKana"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let exp = case["expected"].as_str().unwrap();
        assert_eq!(vocab::fix_kana(input), exp, "fix_kana for {input:?}");
    }
    for case in fx["stray"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let exp = case["expected"].as_bool().unwrap();
        assert_eq!(vocab::stray(input), exp, "stray for {input:?}");
    }
}

#[test]
fn foreign_english_garbled_and_left_untranslated_match_app_js() {
    let fx = load_fixture();
    for case in fx["foreignWords"].as_array().unwrap() {
        let tr = case["tr"].as_str().unwrap();
        let orig = case["orig"].as_str().unwrap();
        let exp: Vec<String> = serde_json::from_value(case["expected"].clone()).unwrap();
        assert_eq!(vocab::foreign_words(tr, orig), exp, "foreign_words({tr:?}, {orig:?})");
    }
    for case in fx["englishWords"].as_array().unwrap() {
        let tr = case["tr"].as_str().unwrap();
        let exp: Vec<String> = serde_json::from_value(case["expected"].clone()).unwrap();
        assert_eq!(vocab::english_words(tr), exp, "english_words({tr:?})");
    }
    for case in fx["englishLeft"].as_array().unwrap() {
        let tr = case["tr"].as_str().unwrap();
        let orig = case["orig"].as_str().unwrap();
        let exp: Vec<String> = serde_json::from_value(case["expected"].clone()).unwrap();
        assert_eq!(vocab::english_left(tr, "id", orig), exp, "english_left({tr:?}, {orig:?})");
    }
    for case in fx["garbled"].as_array().unwrap() {
        let tr = case["tr"].as_str().unwrap();
        let orig = case["orig"].as_str().unwrap();
        let exp: Vec<String> = serde_json::from_value(case["expected"].clone()).unwrap();
        assert_eq!(vocab::garbled(tr, orig), exp, "garbled({tr:?}, {orig:?})");
    }
    for case in fx["leftUntranslated"].as_array().unwrap() {
        let e = &case["entry"];
        let tgt = case["tgt"].as_str().unwrap();
        let exp = case["expected"].as_bool().unwrap();
        assert_eq!(
            vocab::left_untranslated(e["original"].as_str().unwrap(), e["translation"].as_str().unwrap(), tgt),
            exp,
            "left_untranslated({e:?})"
        );
    }
}

#[test]
fn glossary_notes_and_similarity_match_app_js() {
    let fx = load_fixture();
    let g = &fx["glossary"];
    let parsed = glossary::parse_glossary(g["text"].as_str().unwrap());
    let exp_parsed: Vec<(String, String)> = serde_json::from_value(g["parsed"].clone()).unwrap();
    assert_eq!(parsed, exp_parsed);

    let terms = glossary::terms_for(
        &glossary::parse_glossary("アリス = Alice\nポーション = Ramuan"),
        "アリスはポーションを買った",
    );
    let exp_terms: Vec<(String, String)> = serde_json::from_value(g["termsFor"].clone()).unwrap();
    assert_eq!(terms, exp_terms);

    let miss = glossary::gloss_missing(
        &glossary::parse_glossary("アリス = Alice\nポーション = Ramuan"),
        "アリスはポーションを買った",
        "Alice membeli obat",
    );
    let exp_miss: Vec<(String, String)> = serde_json::from_value(g["glossMissing"].clone()).unwrap();
    assert_eq!(miss, exp_miss);

    let notes = glossary::parse_notes("# note\nアリス: sopan, pakai saya/Anda\nバルト: kasar, pakai gue/lo");
    let exp_notes: Vec<(String, String)> = serde_json::from_value(g["notesParsed"].clone()).unwrap();
    assert_eq!(notes, exp_notes);

    for case in g["simNorm"].as_array().unwrap() {
        assert_eq!(glossary::sim_norm(case["input"].as_str().unwrap()), case["expected"].as_str().unwrap());
    }
    for case in fx["similarity"].as_array().unwrap() {
        let got = glossary::similarity(case["a"].as_str().unwrap(), case["b"].as_str().unwrap());
        let exp = case["expected"].as_f64().unwrap();
        assert!((got - exp).abs() < 1e-9, "similarity: {got} vs {exp}");
    }
}
