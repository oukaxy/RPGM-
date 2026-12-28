use rpgtl_core::config::ProjectConfig;
use rpgtl_core::text::{self, TextMeasurer};
use serde_json::Value;

fn load_fixture() -> Value {
    let path = format!("{}/tests/fixtures/text_vocab.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

struct MockMeasurer;
impl TextMeasurer for MockMeasurer {
    fn measure_px(&self, text: String, _font: String, _size: f32) -> f32 {
        (text.chars().count() as f32) * 10.0
    }
}

#[test]
fn mask_and_unmask_match_app_js() {
    let fx = load_fixture();
    for case in fx["maskUnmask"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let m = text::mask_text(input);
        assert_eq!(m.text, case["masked"].as_str().unwrap(), "masked for {input:?}");
        let exp_tokens: Vec<String> = serde_json::from_value(case["tokens"].clone()).unwrap();
        assert_eq!(m.tokens, exp_tokens, "tokens for {input:?}");
        assert_eq!(m.lead, case["lead"].as_str().unwrap(), "lead for {input:?}");
        assert_eq!(m.trail, case["trail"].as_str().unwrap(), "trail for {input:?}");
        let (ok, un) = text::unmask_full(&m.text, &m);
        assert_eq!(ok, case["unmasked"]["ok"].as_bool().unwrap(), "unmask ok for {input:?}");
        assert_eq!(un, case["unmasked"]["text"].as_str().unwrap(), "unmask text for {input:?}");
    }
    let m = text::mask_text("A \\C[2]B\\C[0]");
    assert!(!text::unmask_text("A", &m.tokens).0, "missing token must fail");
    assert!(!text::unmask_text("A ⟦0⟧ ⟦0⟧", &m.tokens).0, "duplicate token must fail");
    assert!(!text::unmask_text("A ⟦9⟧", &m.tokens).0, "unknown token must fail");
}

#[test]
fn kw_lost_and_code_problem_and_code_diff_match_app_js() {
    let fx = load_fixture();
    for case in fx["kwLost"].as_array().unwrap() {
        let o = case["orig"].as_str().unwrap();
        let t = case["tr"].as_str().unwrap();
        assert_eq!(text::kw_lost(o, t), case["expected"].as_bool().unwrap(), "kw_lost({o:?}, {t:?})");
    }
    for case in fx["codeProblem"].as_array().unwrap() {
        let o = case["orig"].as_str().unwrap();
        let t = case["tr"].as_str().unwrap();
        let exp = case["expected"].as_str().unwrap();
        let got = text::code_problem(o, t).unwrap_or("");
        assert_eq!(got.is_empty(), exp.is_empty(), "code_problem({o:?}, {t:?}): got={got:?} exp={exp:?}");
    }
    assert!(text::code_diff("Hello \\C[2]world\\C[0]", "Halo world", "done"));
    assert!(!text::code_diff("Hello \\C[2]world\\C[0]", "Halo \\C[2]dunia\\C[0]", "done"));
    assert!(!text::code_diff("<名前>こんにちは", "<Nama>Halo", "done"));
    assert!(!text::code_diff("Hello \\C[2]world", "Halo", "skipped"));
}

#[test]
fn width_wrap_pages_cut_risk_and_label_limit_match_app_js() {
    let fx = load_fixture();
    for case in fx["visWidth"].as_array().unwrap() {
        assert_eq!(
            text::vis_width(case["input"].as_str().unwrap()),
            case["expected"].as_u64().unwrap() as usize,
            "vis_width({:?})",
            case["input"]
        );
    }
    for case in fx["wrapLines"].as_array().unwrap() {
        let t = case["text"].as_str().unwrap();
        let w = case["width"].as_f64().unwrap();
        let got = text::wrap_lines(t, w, &|l| text::vis_width(l) as f64);
        let exp: Option<Vec<String>> = serde_json::from_value(case["expected"].clone()).unwrap();
        assert_eq!(got, exp, "wrap_lines({t:?}, {w})");
    }
    for case in fx["splitPages"].as_array().unwrap() {
        let lines: Vec<String> = serde_json::from_value(case["lines"].clone()).unwrap();
        let rows = case["rows"].as_u64().unwrap() as usize;
        let exp: Vec<Vec<String>> = serde_json::from_value(case["expected"].clone()).unwrap();
        assert_eq!(text::split_pages(&lines, rows), exp, "split_pages({lines:?}, {rows})");
    }
    for case in fx["cutRisk"].as_array().unwrap() {
        let e = &case["entry"];
        let c = &case["cfg"];
        let cfg = ProjectConfig {
            wrap_width: c["wrapWidth"].as_u64().unwrap_or(48) as u32,
            wrap_face: c["wrapFace"].as_u64().unwrap_or(38) as u32,
            wrap_rows: c["wrapRows"].as_u64().unwrap_or(4) as u32,
            ..ProjectConfig::default()
        };
        let got = text::cut_risk(
            e["kind"].as_str().unwrap(),
            e["category"].as_str().unwrap(),
            e["path"].as_str().unwrap(),
            e["meta"]["face"].as_bool().unwrap_or(false),
            e["original"].as_str().unwrap(),
            e["translation"].as_str().unwrap(),
            e["status"].as_str().unwrap(),
            &cfg,
            None,
        )
        .unwrap_or_default();
        assert_eq!(got, case["expected"].as_str().unwrap(), "cut_risk for {e:?}");
    }
    for case in fx["labelLimit"].as_array().unwrap() {
        let e = &case["entry"];
        let cfg = ProjectConfig {
            label_max: case["cfg"]["labelMax"].as_bool().unwrap_or(true),
            ..ProjectConfig::default()
        };
        let got = text::label_limit(
            e["kind"].as_str().unwrap(),
            e["category"].as_str().unwrap(),
            e["original"].as_str().unwrap(),
            &cfg,
        );
        assert_eq!(got, case["expected"].as_u64().unwrap() as usize, "label_limit for {e:?}");
    }
}

#[test]
fn translatable_key_only_num_diff_len_off_and_px_measurer() {
    let fx = load_fixture();
    for case in fx["isTranslatable"].as_array().unwrap() {
        assert_eq!(
            text::is_translatable(case["input"].as_str().unwrap(), case["src"].as_str().unwrap()),
            case["expected"].as_bool().unwrap(),
            "is_translatable({case:?})"
        );
    }
    for case in fx["keyOnly"].as_array().unwrap() {
        assert_eq!(
            text::key_only(case["input"].as_str().unwrap()),
            case["expected"].as_bool().unwrap(),
            "key_only({:?})",
            case["input"]
        );
    }
    for case in fx["numDiff"].as_array().unwrap() {
        assert_eq!(
            text::num_diff(case["orig"].as_str().unwrap(), case["tr"].as_str().unwrap()),
            case["expected"].as_bool().unwrap(),
            "num_diff({case:?})"
        );
    }
    for case in fx["lenOff"].as_array().unwrap() {
        assert_eq!(
            text::len_off(case["tr"].as_str().unwrap(), case["orig"].as_str().unwrap()),
            case["expected"].as_bool().unwrap(),
            "len_off({case:?})"
        );
    }
    assert!(text::has_long_line(&"a".repeat(49)));
    assert!(!text::has_long_line(&"a".repeat(48)));

    let mm = MockMeasurer;
    assert_eq!(text::measure_line_px("ab\\N[1]\\I[5]!", &mm, "Arial", 28.0), 106.0);
    let px_cfg = ProjectConfig {
        wrap_px: true,
        wrap_box: 200.0,
        wrap_box_face: 150.0,
        ..ProjectConfig::default()
    };
    let lim_px = text::limit_for("block", "dialog", "[]", true, &px_cfg, Some(&mm)).unwrap();
    assert!(lim_px.px);
    assert_eq!(lim_px.box_w, 150.0);
    let lim_fb = text::limit_for("block", "dialog", "[]", true, &px_cfg, None).unwrap();
    assert!(!lim_fb.px);
}

#[test]
fn kanji_counter_numerals_and_zh_translatable() {
    assert!(!text::num_diff(
        "两件套效果：幸运+15\n三件套效果：幸运+25",
        "Efek set 2 bagian: Keberuntungan +15\nEfek set 3 bagian: Keberuntungan +25"
    ));
    assert!(!text::num_diff("二回攻撃で100ダメージ", "2 serangan memberi 100 damage"));
    assert!(!text::num_diff("兩百個物品+5", "200 item +5"));
    assert!(text::num_diff(
        "两件套效果：幸运+15",
        "Efek set 2 bagian: Keberuntungan +16"
    ));
    assert!(text::is_translatable("两件套效果", "zh"));
    assert!(!text::is_translatable("PluginKey_01", "zh"));
}

#[test]
fn replace_esc_and_num_diff_never_panic_on_backtrack_inputs() {
    let nasty = format!("func({}{})", "a".repeat(5000), "s[1]");
    let _ = rpgtl_core::vocab::replace_esc(&nasty, "");
    let nested = format!("calc({}\\V[1])", "x(y)".repeat(300));
    let _ = rpgtl_core::vocab::replace_esc(&nested, "");
    let long_num = format!("{},000", "1".repeat(500));
    let _ = text::num_diff(&long_num, &long_num);
    let m_lead = text::mask_text(r"\#Dahulu kala");
    assert_eq!(m_lead.lead, r"\#", "expected leading \\# stripped to lead, got {m_lead:?}");
    assert_eq!(m_lead.text, "Dahulu kala");
    let m_mid = text::mask_text(r"Bab 1: \#Dahulu kala");
    assert!(m_mid.tokens.iter().any(|t| t == r"\#"), "expected inline \\# token, got {m_mid:?}");
    assert_eq!(text::unmask_full(&m_mid.text, &m_mid), (true, r"Bab 1: \#Dahulu kala".to_string()));
}


