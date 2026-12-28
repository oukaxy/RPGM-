# `rpgtl-core` (Rust Engine & UniFFI Facade) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the standalone Rust engine crate (`native/crates/rpgtl-core`) with full MV/MZ/VX Ace parity against `app.js`, SQLite WAL storage, streaming ZIP/RGSS3A/Ruby Marshal 4.8 I/O, LLM batch translation, web `rpgtl-backup` v1 compatibility, golden parity tests, and a UniFFI proc-macro API ready for Kotlin consumption.

**Architecture:** All heavy parsing, text/code safety, SQLite persistence, and LLM networking live inside one platform-agnostic Rust crate (`rpgtl-core`, compiled as `rlib` + `cdylib`) exposing coarse-grained, paginated UniFFI methods and two callback interfaces (`ProgressListener`, `TextMeasurer`). Existing web PWA files at the repository root remain untouched and serve as the golden fixture generator via `node` with `globalThis.__RPGTL_TEST__ = true`.

**Tech Stack:** Rust 1.100+ (`aarch64` local & `x86_64` CI), `uniffi` (proc-macros + `uniffi-bindgen` CLI), `rusqlite` (`bundled`), `reqwest` (`rustls-tls`, `json`, zero OpenSSL), `tokio` (`rt-multi-thread`, `sync`, `time`), `tokio-util` (`CancellationToken`), `zip` (or custom streaming Zip64), `flate2`, `serde`/`serde_json`, `regex`, `fancy-regex`, `sha2`, `base64`, `encoding_rs`, `thiserror`, `chrono`.

**Spec:** `docs/superpowers/specs/2026-12-28-native-kotlin-rust-design.md`

## Global Constraints

- Keep all root web PWA files (`index.html`, `app.js`, `app.css`, `lang-vocab.js`, `sw.js`, `manifest.json`, `vercel.json`, `worker.js`, `README.md`) completely untouched; all native code lives under `native/`.
- Zero C OpenSSL dependency: HTTP/TLS must use `rustls` (`reqwest` with `default-features = false, features = ["rustls-tls", "json", "gzip"]` or equivalent `rustls` webpki roots).
- Never skip `diff_guard` or Ruby Marshal `.rvdata2` round-trip verification during patch export.
- Never load full `Game.rgss3a` archives or full `entries` tables into RAM or return unpaginated entry vectors across UniFFI (page size = `50`).
- Never persist, log, or include `api_key` in SQLite, `patch-report.txt`, or `rpgtl-backup` v1 `.zip`.
- Use `fancy-regex` for patterns ported from `app.js` that require lookarounds or backreferences (`ESC`, `MASK`, `autoVal`, `nameInOrig`, `drawLits`, `LIT`, `numVals`, `wrapLines`, `splitN`, `fitLines`), and `regex` for plain DFA regexes and user Review search regexes.
- Per-project settings (`glossary`, `charNotes`, `style`, `pluginAllow`, wrap/pixel fields) live in `projects.project_config_json`; global provider/batch/default settings live in `settings`.
- Maintain a concise `native/crates/rpgtl-core/README.md` documenting crate modules, build/test commands, and UniFFI interface.

## Review Focus

1. **Truncated/corrupted `.rvdata2`, `Game.rgss3a`, or `.zip` inputs and zip-slip (`../`) paths in game or backup archives** → must return typed `RpgtlError` without panic or writing outside `cache_dir` (pinned in Tasks 4, 5, 8).
2. **Non-UTF-8 / ASCII-8BIT Ruby strings, shared object links (`0x40`), and duplicate flonums in `.rvdata2`** → must survive `marshal_to_view` → `view_to_marshal` round-trip losslessly (pinned in Task 5).
3. **Invalid regex syntax from Review search, malformed `extra_body` JSON, or non-HTTPS non-localhost `base_url`** → must return descriptive `RpgtlError` without panic or making an insecure request (pinned in Tasks 8, 9).
4. **LLM partial JSON, `<think>` tags, HTTP 429 `Retry-After` (seconds & HTTP-date), HTTP 400 rejecting `reasoning_effort`, `finish_reason: "length"` bisect, and mid-batch `CancelToken`** → must flush completed entries to SQLite, never lose progress, and obey adaptive rate limiting (pinned in Task 9).
5. **Restoring a web `rpgtl-backup` v1 with `langFile: true`, an existing project ID (`overwrite=false`), or alongside another project** → must reject `langFile: true`, return `RestorePreview` without mutating DB on collision, and apply `BACKUP_KEYS` solely to the restored project (pinned in Task 8).

---

## File Map

| File | Responsibility |
| --- | --- |
| `.gitignore` | Ignore `native/target`, `native/android/.gradle`, `build/`, local temp artifacts |
| `native/Cargo.toml` | Rust workspace manifest (`crates/rpgtl-core`) |
| `native/scripts/gen_vocab_assets.mjs` | One-shot Node extractor dumping exact wordlists from `lang-vocab.js` into `assets/vocab/*.txt` |
| `native/scripts/gen_fixtures.mjs` | Node script importing root `app.js` with `__RPGTL_TEST__ = true` to emit golden test fixtures |
| `native/crates/rpgtl-core/Cargo.toml` | Crate manifest (`rlib` + `cdylib`), `uniffi-bindgen` bin target |
| `native/crates/rpgtl-core/README.md` | Module overview, local test instructions, UniFFI binding generation notes |
| `native/crates/rpgtl-core/src/config.rs` | Constants (`PAGE_SIZE`, `LINE_WARN`, `CUT_MAX`, `CUT_RATIO`, `BACKUP_VERSION`, `DEFAULT_STYLE`, `DEFAULT_GLOBAL_CONFIG`, `DEFAULT_PROJECT_CONFIG`) |
| `native/crates/rpgtl-core/src/error.rs` | Typed `RpgtlError` enum (`#[derive(uniffi::Error)]`) + internal `LlmError` metadata (`status`, `fatal`, `retry_after_ms`, `split`, `no_retry`, `usage`) |
| `native/crates/rpgtl-core/src/vocab.rs` | Embedded vocab sets (`include_str!`), `lang_info`, `detect_lang`, `lang_allowed`, `en_has`, `english_words`, `foreign_words`, `stray`, `fix_kana`, `english_left`, `garbled`, `left_untranslated` |
| `native/crates/rpgtl-core/src/glossary.rs` | `parse_glossary`, `terms_for`, `gloss_missing`, `sim_norm`, `parse_notes`, `notes_for`, `similarity` (Dice bigram) |
| `native/crates/rpgtl-core/src/text.rs` | `mask_text`, `unmask_text`, `kw_lost`, `code_problem`, `code_diff`, `strip_escapes`, `vis_width`, `TextMeasurer`, `wrap_lines`, `split_pages`, `limit_for`, `cut_risk`, `label_limit`, `is_translatable`, `key_only`, `num_diff`, `len_off`, `has_long_line` |
| `native/crates/rpgtl-core/src/zip_io.rs` | Streaming `Read+Seek` Zip64 reader, streaming entry extraction to file, `write_zip_to_file`, `crc32` |
| `native/crates/rpgtl-core/src/rgss3a.rs` | Streaming `parse_rgss3a`, `rgss_xor`, `read_rgss3a_rvdata2`, `rebuild_rgss3a` (1 MB buffer, merged untouched spans) |
| `native/crates/rpgtl-core/src/marshal.rs` | Lossless Ruby Marshal 4.8 `marshal_to_view` & `view_to_marshal` |
| `native/crates/rpgtl-core/src/plugins.rs` | `parse_allow`, `auto_param`, `nested_leaves`, `set_deep`, `parse_plugins_js`, `build_plugins_js`, `detect_message_plugins` |
| `native/crates/rpgtl-core/src/extract.rs` | `normalize_data_path`, `db_cat`, `is_comment_text`, `read_multi`, `read_run`, `script_sentence`, `extract_file`, `scan_gaps`, `scan_scripts` |
| `native/crates/rpgtl-core/src/diff_guard.rs` | `diff_guard` (JSON whitelist comparison, 101/401 paging alignment, nested JSON, script/note masking) |
| `native/crates/rpgtl-core/src/patch.rs` | `apply_translations`, `fix_ace_cmds`, `build_patch`, `export_project_zip`, `export_rgss3a_rebuild` |
| `native/crates/rpgtl-core/src/storage.rs` | SQLite WAL schema, incremental `ImportSession`, paginated/streaming Review query/filter/edit/bulk-replace, `scan_done_entries`, `reset_categories`, storage stats |
| `native/crates/rpgtl-core/src/backup.rs` | `build_backup_v1`, `preview_restore_v1`, `restore_backup_v1` (strictly per-project `BACKUP_KEYS`, rejects `langFile: true`) |
| `native/crates/rpgtl-core/src/llm.rs` | `reqwest`+`rustls` client, `url_ok`, `max_tokens` auto-cap, `fast`, `REASONER` auto-effort + 400 fallback, `parse_retry_after`, `with_retry`, `parse_json_loose`, `build_messages` |
| `native/crates/rpgtl-core/src/translate.rs` | `cache_key`, `cache_ok`, `make_batches`, `auto_tune`, `estimate_cost`, `translate_batch` (bisect), `gloss_fix`, `lang_fix`, `run_translation`, `retranslate_entry`, `mark_retranslate` |
| `native/crates/rpgtl-core/src/lib.rs` | UniFFI `RpgtlEngine`, `ImportSessionHandle`, `TranslationHandle`, `ProgressListener`, `TextMeasurer`, DTOs |
| `native/crates/rpgtl-core/src/bin/uniffi-bindgen.rs` | CLI wrapper invoking `uniffi::uniffi_bindgen_main()` for CI Kotlin binding generation |

---

### Task 1: Workspace Scaffold, Git Init, Vocab Extraction & Golden Fixture Harness

**Files:**
- Create: `.gitignore`
- Create: `native/Cargo.toml`
- Create: `native/crates/rpgtl-core/Cargo.toml`
- Create: `native/crates/rpgtl-core/README.md`
- Create: `native/crates/rpgtl-core/src/lib.rs`
- Create: `native/crates/rpgtl-core/src/bin/uniffi-bindgen.rs`
- Create: `native/scripts/gen_vocab_assets.mjs`
- Create: `native/scripts/gen_fixtures.mjs`
- Create: `native/crates/rpgtl-core/assets/vocab/{id_w,id_x,id_ambig,en_w,en_skip,foreign_w}.txt`
- Create: `native/crates/rpgtl-core/tests/fixtures/{text_vocab,marshal,rgss3a,extract_patch,backup}.json`
- Test: `native/crates/rpgtl-core/tests/fixtures_smoke.rs`

**Interfaces:**
- Consumes: root `app.js` (with `globalThis.__RPGTL_TEST__ = true`), root `lang-vocab.js`
- Produces: Cargo workspace `native/`, `rpgtl-core` crate skeleton, 6 normalized vocab `.txt` files (1 lowercase word per line, sorted), and 5 JSON golden fixture files generated directly from `app.js`

- [ ] **Step 1: Initialize git repository (if missing) and create `.gitignore`**

Run: `git status || git init` in `/data/user/0/com.agy/files/RPGM+`.  
Create `.gitignore` ignoring `/native/target/`, `/native/android/.gradle/`, `/native/android/build/`, `/native/android/app/build/`, `/native/android/local.properties`, and `*.apk`.

- [ ] **Step 2: Create `native/scripts/gen_vocab_assets.mjs` and `native/scripts/gen_fixtures.mjs`**

`gen_vocab_assets.mjs` imports `../../lang-vocab.js` and writes sorted newline-delimited files into `native/crates/rpgtl-core/assets/vocab/`: `id_w.txt`, `id_x.txt`, `id_ambig.txt`, `en_w.txt`, `en_skip.txt`, `foreign_w.txt`.  
`gen_fixtures.mjs` sets `globalThis.__RPGTL_TEST__ = true`, dynamically imports `../../app.js`, and writes deterministic JSON fixtures:
- `text_vocab.json`: outputs of `langInfo`, `langAllowed`, `maskText`/`unmaskText`, `kwLost`, `codeProblem`, `visWidth`, `wrapLines`, `splitPages`, `cutRisk`, `labelLimit`, `isTranslatable`, `keyOnly`, `fixKana`, `foreignWords`, `englishWords`, `englishLeft`, `garbled`, `numDiff`, `lenOff`, `stray`, `leftUntranslated`, `similarity` across 40+ edge cases (including `\V[\V[1]]`, `\AA[F]`, `<WordWrap>`, `<名前>`, `・`, `10万`, `五割`, `Mais-kun`, `_OS`, `#{Scenario.Msg1}`).
- `marshal.json`: base64 input/output pairs for `marshalToView` and `viewToMarshal` covering `nil`, `true`, `false`, Fixnum boundaries (`0`, `122`, `123`, `-123`, `-124`, `100000`, `-100000`), Bignum, Float/flonum duplicates, UTF-8 string, ASCII-8BIT string (`__a`), raw binary string (`__s` + `__iv`), Symbol & symbol links, Object (`RPG::EventCommand`, `RPG::Map`), Array, Hash (`__h: "i"`, `__h: "s"`, `__ord`, `__hp`, `__hd`), UserDef (`__u` e.g. `Table`/`Tone`/`Color`), UserMarshal (`__U`), Regexp (`__re`), and object link (`0x40`).
- `rgss3a.json`: synthetic `RGSSAD\x03` archive (base64) with multiple files including `Data/System.rvdata2`, `Data/Actors.rvdata2`, and a non-data binary asset, plus decrypted bytes and expected rebuilt archive after replacing `Data/System.rvdata2`.
- `extract_patch.json`: synthetic MV `Map001.json`, `CommonEvents.json`, `System.json`, `Actors.json` (with `note` tag `<図鑑特徴:...>`), `Troops.json`, `js/plugins.js` (with `YEP_MessageCore`, nested JSON parameter, `ItemDrawScript` `drawTextEx`), VX Ace `Map001.rvdata2` JSON view, `script-teks`, `script-multi` (`#ml` & `#run`), plus expected `extractFile`, `scanGaps`, `detectMessagePlugins`, `applyTranslations`, `diffGuard` (clean + tampered), and `buildPatch` outputs.
- `backup.json`: exact `manifest.json` and `entries.json` structure produced for a sample project matching `BACKUP_VERSION = 1`.

Run: `node native/scripts/gen_vocab_assets.mjs && node native/scripts/gen_fixtures.mjs`  
Expected: All 6 vocab files and 5 fixture JSON files created with non-zero size and exit code 0.

- [ ] **Step 3: Create Cargo workspace and failing smoke test**

Create `native/Cargo.toml`, `native/crates/rpgtl-core/Cargo.toml` (crate-type `["rlib", "cdylib"]`, deps from Tech Stack, `rusqlite` with `bundled`, `reqwest` with `default-features = false, features = ["rustls-tls", "json", "gzip"]`), `native/crates/rpgtl-core/README.md`, `native/crates/rpgtl-core/src/bin/uniffi-bindgen.rs`, and minimal `src/lib.rs` with `uniffi::setup_scaffolding!()`.  
Write `native/crates/rpgtl-core/tests/fixtures_smoke.rs`:

```rust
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
```

- [ ] **Step 4: Run smoke test to verify it fails, then implement `vocab_asset_counts()` and pass**

Run: `cargo test --manifest-path native/Cargo.toml --test fixtures_smoke`  
Expected: FAIL (`vocab_asset_counts` not found).  
Implement `pub struct VocabCounts { pub id_w: usize, pub id_x: usize, pub id_ambig: usize, pub en_w: usize, pub en_skip: usize, pub foreign_w: usize }` and `pub fn vocab_asset_counts() -> VocabCounts` loading `assets/vocab/*.txt` via `include_str!`.  
Re-run: `cargo test --manifest-path native/Cargo.toml --test fixtures_smoke`  
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add .gitignore native/Cargo.toml native/Cargo.lock native/scripts/ native/crates/rpgtl-core/
git commit -m "chore: scaffold rpgtl-core workspace, vocab assets, and app.js golden fixtures"
```

---

### Task 2: Config, Errors, Vocab/Language Detection & Glossary (`config.rs`, `error.rs`, `vocab.rs`, `glossary.rs`)

**Files:**
- Create: `native/crates/rpgtl-core/src/config.rs`
- Create: `native/crates/rpgtl-core/src/error.rs`
- Create: `native/crates/rpgtl-core/src/vocab.rs`
- Create: `native/crates/rpgtl-core/src/glossary.rs`
- Modify: `native/crates/rpgtl-core/src/lib.rs`
- Test: `native/crates/rpgtl-core/tests/vocab_glossary.rs`

**Interfaces:**
- Consumes: `assets/vocab/*.txt` from Task 1
- Produces:
  - `config`: `PAGE_SIZE: u32 = 50`, `LINE_WARN: usize = 48`, `BACKUP_VERSION: u32 = 1`, `CUT_RATIO: f64 = 1.5`, `CUT_MAX` lookup (`label=20, system=20, actorname=16, speaker=20, choice=36, map=30`), `DEFAULT_STYLE`, `GlobalConfig`, `ProjectConfig`, `EffectiveConfig` (`eff_cfg(msg_plugins, project_cfg)`)
  - `error`: `RpgtlError` (`Io`, `Db`, `InvalidInput`, `InvalidRegex`, `Zip`, `Rgss3a`, `Marshal`, `DiffGuard`, `Backup`, `UnsupportedBackup`, `LlmFatal`, `LlmTransient`, `Cancelled`) and internal `LlmErrDetail`
  - `vocab`: `LangInfo`, `lang_info(&str) -> LangInfo`, `detect_lang(&str) -> Option<&'static str>`, `lang_allowed(&str, &str, Option<&mut LangSkipStats>) -> bool`, `en_has(&str) -> bool`, `english_words(&str) -> Vec<String>`, `english_left(&str, &str, &str) -> Vec<String>`, `foreign_words(&str, &str) -> Vec<String>`, `stray(&str) -> bool`, `fix_kana(&str) -> String`, `garbled(&str, &str) -> Vec<String>`, `left_untranslated(&str, &str, &str) -> bool`, `is_ja(&str) -> bool`
  - `glossary`: `parse_glossary(&str) -> Vec<(String, String)>`, `terms_for(&[(String, String)], &str) -> Vec<(String, String)>`, `gloss_missing(&[(String, String)], &str, &str) -> Vec<(String, String)>`, `sim_norm(&str) -> String`, `parse_notes(&str) -> Vec<(String, String)>`, `notes_for(&[(String, String)], &str) -> Vec<(String, String)>`, `similarity(&str, &str) -> f64`

- [ ] **Step 1: Write failing parity tests in `tests/vocab_glossary.rs`**

Load `tests/fixtures/text_vocab.json` and assert exact parity for:
- `lang_info` (`lang`, `mixed`, `sure`, `id`, `en` within `1e-9`) and `lang_allowed`
- `fix_kana` (short kana cries convert to romaji; kanji or long diverse kana sentences stay untouched)
- `stray` (`・` U+30FB, `ー` U+30FC allowed; kanji/kana/Cyrillic/Arabic/Hangul flagged)
- `foreign_words` (`Mais-kun` ignored via `name_in_orig`; accented words absent in source flagged)
- `english_words`, `english_left` (mid-sentence capitalized names in `orig` ignored), `garbled` (`_OS`, `ALLCAPS5+`), `left_untranslated`
- `parse_glossary`, `terms_for`, `gloss_missing`, `sim_norm`, `parse_notes`, `notes_for`, `similarity`

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path native/Cargo.toml --test vocab_glossary`  
Expected: FAIL (modules do not exist).

- [ ] **Step 3: Implement `config.rs`, `error.rs`, `vocab.rs`, and `glossary.rs`**

- `config.rs`: split `DEFAULT_CONFIG` (`app.js:2021-2025`) cleanly into `GlobalConfig` (provider/batch/timeout/prices/`fast`/`auto`/`fix_rounds` + `defaults: ProjectConfig`, **no** `api_key` field) and `ProjectConfig` (`glossary`, `char_notes`, `style`, `plugin_allow`, `wrap_width=48`, `wrap_face=38`, `wrap_rows=4`, `wrap_px=false`, `wrap_font="Arial"`, `wrap_font_size=28.0`, `wrap_box=780.0`, `wrap_box_face=612.0`, `msg_wrap="tag"`, `label_max=true`).
- `vocab.rs`: store all 6 wordlists in `OnceLock<HashSet<&'static str>>`; port exact stemming in `en_has` (`'s`, `ies`, `ing`, `ed`, `es`, `s`, `ly`, `est`, `er` with double-consonant `un`), exact `kana_run` / `fix_kana` table, `name_in_orig` via `fancy-regex`, and `ESC`-stripping helper.
- `glossary.rs`: port `parseGlossary` (`=` / `:` / tab splitting, skipping `#` comments), `parseNotes`, `simNorm` (`\d+` -> `#`), and Dice bigram `similarity`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test --manifest-path native/Cargo.toml --test vocab_glossary`  
Expected: PASS (0 failures).

- [ ] **Step 5: Commit**

```bash
git add native/crates/rpgtl-core/src/ native/crates/rpgtl-core/tests/vocab_glossary.rs
git commit -m "feat(core): implement config, errors, vocab language detection, and glossary"
```

---

### Task 3: Escape Masking, Code Validation, Line Wrapping & Cut Risk (`text.rs`)

**Files:**
- Create: `native/crates/rpgtl-core/src/text.rs`
- Modify: `native/crates/rpgtl-core/src/lib.rs`
- Test: `native/crates/rpgtl-core/tests/text_parity.rs`

**Interfaces:**
- Consumes: `config::{CUT_MAX, CUT_RATIO, LINE_WARN, ProjectConfig}`, `vocab::{detect_lang, is_ja}`
- Produces:
  - `MaskedText { pub text: String, pub tokens: Vec<String>, pub lead: String, pub trail: String }`
  - `TextMeasurer` trait: `fn measure_px(&self, text: String, font: String, size: f32) -> f32`
  - `WrapSpec`, `LineLimit { pub line: usize, pub lines: usize, pub box_w: f64, pub px: bool, pub wrap: bool, pub page: bool }`
  - `strip_escapes(&str) -> String`, `mask_text(&str) -> MaskedText`, `unmask_text(&str, &MaskedText) -> (bool, String)`
  - `kw_lost(&str, &str) -> bool`, `code_problem(&str, &str) -> Option<&'static str>`, `code_diff(&str, &str, &str) -> bool`
  - `vis_width(&str) -> usize`, `measure_line_px(&str, &dyn TextMeasurer, &str, f32) -> f64`
  - `wrap_lines(&str, f64, &dyn Fn(&str) -> f64) -> Option<Vec<String>>`, `split_pages(&[String], usize) -> Vec<Vec<String>>`
  - `limit_for(kind, category, path_json, has_face, &ProjectConfig, Option<&dyn TextMeasurer>) -> Option<LineLimit>`
  - `cut_risk(kind, category, path_json, has_face, orig, trans, status, &ProjectConfig, Option<&dyn TextMeasurer>) -> Option<String>`
  - `label_limit(kind, category, orig, &ProjectConfig) -> usize`, `has_long_line(&str) -> bool`
  - `is_translatable(&str, &str) -> bool`, `key_only(&str) -> bool`, `num_diff(&str, &str) -> bool`, `len_off(&str, &str) -> bool`

- [ ] **Step 1: Write failing parity tests in `tests/text_parity.rs`**

Assert exact parity against `tests/fixtures/text_vocab.json` for `mask_text`/`unmask_text` (including leading/trailing escapes, nested `\V[\V[1]]`, `\AA[F]`, all-escape string), `kw_lost`, `code_problem` (including `<名前>` -> `<Nama>` allowed), `code_diff`, `vis_width`, `wrap_lines`, `split_pages` (sentence-ending preference), `cut_risk`, `label_limit`, `is_translatable`, `key_only`, `num_diff` (`10万` == `100.000`, `五割` == `50`, `"Four"` -> `"4"`, `"Level 8"` -> `"Level 9"` flagged), `len_off`, `has_long_line` (`> 48`), plus a mock `TextMeasurer` test verifying pixel mode (`\N[1]` -> `"0000"`, `\I[5]` -> `+36px`, fallback to `vis_width` when `None`).

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path native/Cargo.toml --test text_parity`  
Expected: FAIL.

- [ ] **Step 3: Implement `src/text.rs`**

Port exact regexes `ESC`, `MASK`, `ESC_LEAD`, `ESC_TRAIL`, `CODE_WORDS`, `CODEY`, `JA_ANGLE`, `ANGLE_TAG`, `NUM_RE`, `NUM_WORDS`, `NUM_UNIT`, `KANJI_D` from `app.js:146-397` & `2314-2349` using `fancy-regex` where lookarounds are needed (cached in `OnceLock`). Implement `measure_line_px` substituting `\I[n]` (`+36.0` per icon) and `\N/\V/\P[n]` (`"0000"`).

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test --manifest-path native/Cargo.toml --test text_parity`  
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add native/crates/rpgtl-core/src/text.rs native/crates/rpgtl-core/src/lib.rs native/crates/rpgtl-core/tests/text_parity.rs
git commit -m "feat(core): implement escape masking, code audit, wrapping, and numeric checks"
```

---

### Task 4: Streaming ZIP (`zip_io.rs`) & Encrypted `Game.rgss3a` (`rgss3a.rs`)

**Files:**
- Create: `native/crates/rpgtl-core/src/zip_io.rs`
- Create: `native/crates/rpgtl-core/src/rgss3a.rs`
- Modify: `native/crates/rpgtl-core/src/lib.rs`
- Test: `native/crates/rpgtl-core/tests/archive_io.rs`

**Interfaces:**
- Consumes: `error::RpgtlError`
- Produces:
  - `zip_io`: `ZipEntryMeta { pub name: String, pub compressed_size: u64, pub uncompressed_size: u64 }`, `crc32(&[u8]) -> u32`, `ZipStreamReader<R: Read + Seek>` (`open`, `entries`, `read_entry_bytes`, `extract_entry_to_file`), `write_zip_to_file(path: &Path, entries: &[(String, Vec<u8>)], compress: bool) -> Result<(), RpgtlError>`, `sanitize_zip_path(&str) -> Result<String, RpgtlError>`
  - `rgss3a`: `RgssEntry { pub name_raw: Vec<u8>, pub name: String, pub offset: u64, pub len: u32, pub fk: u32 }`, `RgssHeader { pub head: [u8; 12], pub key: u32, pub entries: Vec<RgssEntry> }`, `rgss_xor(&mut [u8], fk: u32)`, `parse_rgss3a<R: Read + Seek>(&mut R) -> Result<RgssHeader, RpgtlError>`, `read_rgss3a_entry<R: Read + Seek>(&mut R, &RgssEntry) -> Result<Vec<u8>, RpgtlError>`, `rebuild_rgss3a<R: Read + Seek, W: Write>(src: &mut R, dst: &mut W, replacements: &HashMap<String, Vec<u8>>) -> Result<RgssRebuildReport, RpgtlError>`

- [ ] **Step 1: Write failing tests in `tests/archive_io.rs`**

Cover:
1. Golden parity with `tests/fixtures/rgss3a.json` (`parse_rgss3a`, decrypt `Data/System.rvdata2`, `rebuild_rgss3a` byte-for-byte match).
2. Streaming ZIP round-trip (Store & Deflate, UTF-8 & Windows-1252 filenames, streaming extract to temp file).
3. **Review Focus #1**: truncated `.rgss3a`, bad magic header, out-of-bounds entry offset, truncated `.zip`, encrypted ZIP entry, and zip-slip entry `../../evil.txt` all return typed `RpgtlError` without panic.
4. Large synthetic streaming test: create a 60 MB temporary `Game.rgss3a` on disk with 10 untouched dummy assets + 1 `Data/System.rvdata2`, run `rebuild_rgss3a` replacing only `Data/System.rvdata2`, verify rebuilt archive parses cleanly and untouched asset checksum matches.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path native/Cargo.toml --test archive_io`  
Expected: FAIL.

- [ ] **Step 3: Implement `src/zip_io.rs` and `src/rgss3a.rs`**

- `zip_io.rs`: wrap `zip::ZipArchive` + `zip::ZipWriter` with `flate2`, validating against `BAD_PATH` (`..`, absolute paths, drive letters, NUL bytes) in `sanitize_zip_path`, and streaming via `std::io::copy` into `BufWriter<File>`.
- `rgss3a.rs`: port exact `app.js:672-743` key schedule (`key = seed.wrapping_mul(9).wrapping_add(3)` and `fk = fk.wrapping_mul(7).wrapping_add(3)`), strict bounds validation (`offset + len <= file_len`, `nl <= 1024`), and streaming `rebuild_rgss3a` merging contiguous untouched byte runs copied in fixed `1 MiB` chunks.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test --manifest-path native/Cargo.toml --test archive_io`  
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add native/crates/rpgtl-core/src/zip_io.rs native/crates/rpgtl-core/src/rgss3a.rs native/crates/rpgtl-core/src/lib.rs native/crates/rpgtl-core/tests/archive_io.rs
git commit -m "feat(core): add streaming ZIP and encrypted RGSS3A reader/rebuilder"
```

---

### Task 5: Lossless Ruby Marshal 4.8 Reader & Writer (`marshal.rs`)

**Files:**
- Create: `native/crates/rpgtl-core/src/marshal.rs`
- Modify: `native/crates/rpgtl-core/src/lib.rs`
- Test: `native/crates/rpgtl-core/tests/marshal_parity.rs`

**Interfaces:**
- Consumes: `error::RpgtlError`
- Produces:
  - `marshal_to_view(bytes: &[u8]) -> Result<serde_json::Value, RpgtlError>`
  - `view_to_marshal(root: &serde_json::Value) -> Result<Vec<u8>, RpgtlError>`

- [ ] **Step 1: Write failing parity & edge-case tests in `tests/marshal_parity.rs`**

Cover:
1. All golden cases from `tests/fixtures/marshal.json`: `marshal_to_view(input_bytes) == expected_json` and `marshal_to_view(&view_to_marshal(&expected_json)?) == expected_json`.
2. **Review Focus #2**: explicit tests for ASCII-8BIT strings (`__a`), Shift-JIS / invalid UTF-8 raw bytes (`__s` + `__iv`), object links (`0x40`) referencing earlier string/object/array, duplicate flonums (`__f` deduplication matching `isFlonum`), hash insertion order (`__ord`), non-string/int keys (`__hp`), hash defaults (`__hd`), and implicit `RPG::EventCommand` when `{code, indent, parameters}` lacks `__c`.
3. **Review Focus #1**: invalid version header (`[4, 7]`), truncated integer/string/array, out-of-bounds symbol/object link index, unsupported Marshal type byte, and deep nesting guard (prevent stack overflow on malicious input) all return `Err(RpgtlError::Marshal(_))`.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path native/Cargo.toml --test marshal_parity`  
Expected: FAIL.

- [ ] **Step 3: Implement `src/marshal.rs`**

Port `marshalToView` (`app.js:463-560`) and `viewToMarshal` (`app.js:571-660`) preserving key insertion order (enable `serde_json`'s `preserve_order` feature so object keys and `__ord` match JS `Object.keys` order!). Include a recursion depth limit (e.g. `256`) and exact `is_flonum` IEEE-754 bit check + arbitrary-precision decimal Bignum encoding/decoding (small helper or `num-bigint`).

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test --manifest-path native/Cargo.toml --test marshal_parity`  
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add native/crates/rpgtl-core/Cargo.toml native/crates/rpgtl-core/src/marshal.rs native/crates/rpgtl-core/src/lib.rs native/crates/rpgtl-core/tests/marshal_parity.rs
git commit -m "feat(core): implement lossless Ruby Marshal 4.8 reader and writer"
```

---

### Task 6: Plugins Parser (`plugins.rs`), Extractor (`extract.rs`) & Diagnostics

**Files:**
- Create: `native/crates/rpgtl-core/src/plugins.rs`
- Create: `native/crates/rpgtl-core/src/extract.rs`
- Modify: `native/crates/rpgtl-core/src/lib.rs`
- Test: `native/crates/rpgtl-core/tests/extract_parity.rs`

**Interfaces:**
- Consumes: `vocab::{detect_lang, is_ja, lang_allowed}`, `text::{is_translatable, key_only, strip_escapes}`, `marshal::marshal_to_view`
- Produces:
  - `plugins`: `PluginAllow { pub mz: Vec<String>, pub mv: Vec<String>, pub param: Vec<String>, pub auto: bool, pub skip: Vec<String> }`, `PluginsJs { pub pre: String, pub post: String, pub arr: serde_json::Value }`, `NestedLeaf { pub path: Vec<serde_json::Value>, pub text: String, pub quoted: bool }`, `parse_allow(&str) -> PluginAllow`, `detect_message_plugins(&str) -> Vec<String>`, `is_ww_plugin(&str) -> bool`, `parse_plugins_js(&str) -> Option<PluginsJs>`, `build_plugins_js(&PluginsJs, &serde_json::Value) -> String`, `norm_plugins_path(&str) -> String`, `auto_param(&str, &str, &str) -> bool`, `nested_leaves(&str, &[serde_json::Value], &str, usize, Option<&str>) -> Vec<NestedLeaf>`, `set_deep(&mut serde_json::Value, &[serde_json::Value], &str, &str, bool) -> Result<(), RpgtlError>`, `draw_lits(&str)`
  - `extract`: `ExtractedEntry`, `ExtractOptions`, `GapGroup { pub n: u32, pub samples: Vec<String> }`, `ScriptsDiag`, `MultiScript`, `VarRun`, `normalize_data_path(&str) -> Option<String>`, `db_cat(&str, &str) -> String`, `is_comment_text(&str, &str) -> Option<&'static str>`, `read_multi`, `read_run`, `script_sentence`, `extract_file(&str, &serde_json::Value, &ExtractOptions) -> Vec<ExtractedEntry>`, `scan_gaps(&str, &serde_json::Value, &HashSet<String>) -> Vec<(String, GapGroup)>`, `scan_scripts(&[u8]) -> Result<ScriptsDiag, RpgtlError>`

- [ ] **Step 1: Write failing parity tests in `tests/extract_parity.rs`**

Compare against `tests/fixtures/extract_patch.json` for:
- `detect_message_plugins`, `parse_allow`, `parse_plugins_js` / `build_plugins_js`, `nested_leaves` (4-level JSON nesting, `quoted: true`, `ItemDrawScript` `drawText`/`drawTextEx` `#d` literals), `set_deep` round-trip
- `normalize_data_path` (MV `www/data/`, MZ `data/`, VX Ace `Data/Map001.rvdata2`, rejecting non-data files)
- `extract_file` on MV/MZ Map, CommonEvents, System, Troops, Actors (with `<図鑑特徴:...>` note-tag), `js/plugins.js` (`param auto`), VX Ace Map, `script-teks`, `script-multi` (`#ml` and `#run`), `keyOnly` skipping, and `langAllowed` strict English filtering
- `scan_gaps` and `scan_scripts` (zlib-compressed Ruby scripts in synthetic `Scripts.rvdata2`, ignoring `#` and `=begin/=end` comments)

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path native/Cargo.toml --test extract_parity`  
Expected: FAIL.

- [ ] **Step 3: Implement `src/plugins.rs` and `src/extract.rs`**

Port exact rules from `app.js:121-160`, `663-670`, `775-1162` including `DB_FIELDS`, `NOTE_TAGS = ["図鑑特徴"]`, `SYS_LISTS` / `SYS_LISTS_ACE`, `NAME_CODES = [320, 324, 325]`, `is_cmd_map`, `read_multi`, `read_run`, `decode_js_lit`/`encode_js_lit`, and `flate2::read::ZlibDecoder` inside `scan_scripts`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test --manifest-path native/Cargo.toml --test extract_parity`  
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add native/crates/rpgtl-core/src/plugins.rs native/crates/rpgtl-core/src/extract.rs native/crates/rpgtl-core/src/lib.rs native/crates/rpgtl-core/tests/extract_parity.rs
git commit -m "feat(core): implement plugin parser, text extractor, and import diagnostics"
```

---

### Task 7: Patch Applier, Diff Guard & Exporter (`diff_guard.rs`, `patch.rs`)

**Files:**
- Create: `native/crates/rpgtl-core/src/diff_guard.rs`
- Create: `native/crates/rpgtl-core/src/patch.rs`
- Modify: `native/crates/rpgtl-core/src/lib.rs`
- Test: `native/crates/rpgtl-core/tests/patch_diff_guard.rs`

**Interfaces:**
- Consumes: `text::{wrap_lines, split_pages, TextMeasurer}`, `marshal::{marshal_to_view, view_to_marshal}`, `plugins::{parse_plugins_js, build_plugins_js, set_deep, draw_lits, is_ww_plugin}`, `extract::{extract_file, read_multi, read_run}`, `zip_io::write_zip_to_file`, `rgss3a::rebuild_rgss3a`
- Produces:
  - `diff_guard`: `diff_guard(orig: &Value, next: &Value, file: &str, allow: Option<&PluginAllow>, src: &str) -> Vec<String>`
  - `patch`: `PatchEntry`, `PatchFile { pub path: String, pub text: String }`, `PatchWrapOpts`, `PatchStat`, `PatchBuildResult { pub ok: bool, pub empty: bool, pub problems: Vec<String>, pub warnings: Vec<String>, pub files: Vec<(String, Vec<u8>)>, pub report: String, pub stat: PatchStat }`, `apply_translations`, `fix_ace_cmds`, `build_patch`, `export_patch_zip(out_zip: &Path, result: &PatchBuildResult) -> Result<(), RpgtlError>`, `export_rgss3a_patch(orig_rgss3a: &mut (impl Read + Seek), out_rgss3a: &mut impl Write, result: &PatchBuildResult) -> Result<RgssRebuildReport, RpgtlError>`

- [ ] **Step 1: Write failing parity & security tests in `tests/patch_diff_guard.rs`**

Cover:
1. Golden parity with `tests/fixtures/extract_patch.json` for `apply_translations`, `diff_guard` (passes on valid patch, rejects mutated non-whitelist key, mutated command indent, empty dialog block, mutated script outside quotes, mutated `drawTextEx` code outside literal), and `build_patch` (MV JSON, `js/plugins.js`, `<WordWrap>` with `YEP_MessageCore`, dialog paging into multiple `101`/`401` boxes, `sync402`, VX Ace `.rvdata2` with `fix_ace_cmds` + Marshal round-trip verification).
2. Mismatch resilience: when one entry's original text no longer matches its position, `build_patch` drops only that entry into `warnings` (`stat.mismatch += 1`) and still applies the remaining valid entries cleanly.
3. End-to-end `export_patch_zip` (includes `patch-report.txt`) and `export_rgss3a_patch` (rebuilds archive and verifies replaced `.rvdata2` decrypts and decodes back to the translated text).

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path native/Cargo.toml --test patch_diff_guard`  
Expected: FAIL.

- [ ] **Step 3: Implement `src/diff_guard.rs` and `src/patch.rs`**

Port `applyTranslations` (`app.js:1227-1362`), `diffGuard` (`app.js:1389-1507` including memoized `go(r, j, left)` alignment for paged `101`/`401` boxes and `402` dynamic allowlist), `fixAceCmds`, `buildPatch`, and `patch-report.txt` format (`app.js:1509-1575`). Ensure `.rvdata2` export runs `fix_ace_cmds` → `view_to_marshal` → `marshal_to_view` equality check before accepting output.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test --manifest-path native/Cargo.toml --test patch_diff_guard`  
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add native/crates/rpgtl-core/src/diff_guard.rs native/crates/rpgtl-core/src/patch.rs native/crates/rpgtl-core/src/lib.rs native/crates/rpgtl-core/tests/patch_diff_guard.rs
git commit -m "feat(core): implement patch applier, diff_guard, and rvdata2/rgss3a exporter"
```

---

### Task 8: SQLite Storage (`storage.rs`) & Web-Compatible Backup v1 (`backup.rs`)

**Files:**
- Create: `native/crates/rpgtl-core/src/storage.rs`
- Create: `native/crates/rpgtl-core/src/backup.rs`
- Modify: `native/crates/rpgtl-core/src/lib.rs`
- Test: `native/crates/rpgtl-core/tests/storage_backup.rs`

**Interfaces:**
- Consumes: `config::{GlobalConfig, ProjectConfig, PAGE_SIZE, BACKUP_VERSION}`, `error::RpgtlError`, `vocab::*`, `text::*`, `glossary::*`, `zip_io::*`, `rgss3a::*`, `marshal::marshal_to_view`, `extract::*`, `plugins::*`
- Produces:
  - `storage`: `Storage` (SQLite WAL connection pool/mutex), `ProjectRecord`, `EntryRecord`, `EntryFilter`, `EntryPage`, `EntryDetail`, `FilterActionPreview { pub total: u64, pub edited_count: u64, pub est_tokens_in: u64, pub est_tokens_out: u64 }`, `NeighborDirection` (`Prev`, `Next`, `NextError`), `SearchMode` (`Loose`, `Exact`, `Regex`), `ReviewIssueFilter`, `StorageStats`, `BulkReplaceResult`
  - Methods on `Storage`: `open(db_path: &Path)`, `list_projects`, `get_project`, `set_current_project`, `set_project_target(project_id, tgt: &str)`, `delete_project`, `load_global_config`, `save_global_config`, `load_project_config`, `save_project_config`, `import_from_sources` / `ImportSession` (`begin`, `add_file_bytes`, `add_zip_file`, `add_rgss3a_file`, `finish`), `query_entries_page(&EntryFilter, page: u32, measurer: Option<&dyn TextMeasurer>) -> Result<EntryPage>`, `collect_filtered_ids(&EntryFilter, measurer) -> Result<Vec<i64>>`, `get_neighbor_entry_id(project_id, &EntryFilter, current_entry_id: i64, dir: NeighborDirection, measurer) -> Result<Option<i64>>`, `preview_filtered_action(project_id, &EntryFilter, measurer) -> Result<FilterActionPreview>`, `get_entry_detail(project_id, entry_id)`, `update_entry_manual`, `count_same_original(project_id, entry_id, draft_translation) -> Result<SameOriginalCount>`, `apply_to_same_original`, `set_entry_flags(reviewed, check_later, skipped)`, `bulk_replace_respecting_escapes`, `scan_done_entries(project_id)` (*Periksa hasil*), `reset_categories(project_id, cats)` (*Kembalikan ke teks asli*), `cache_get_many`, `cache_put_many`, `cache_delete_many`, `clear_cache`, `reset_all`, `storage_stats`
  - `backup`: `RestorePreview`, `RestoreResult`, `build_backup_v1(storage, project_id, out_zip: &Path)`, `preview_restore_v1(storage, zip_path: &Path) -> Result<RestorePreview>`, `restore_backup_v1(storage, zip_path: &Path, overwrite: bool) -> Result<RestoreResult>`

- [ ] **Step 1: Write failing tests in `tests/storage_backup.rs`**

Cover:
1. Schema creation (`WAL`, `foreign_keys = ON`, `ON DELETE CASCADE` deletes `entries` & `orig_files` when project is deleted).
2. Incremental import of MV JSON folder, `.zip` containing embedded `Game.rgss3a` (streamed via temp file, temp file deleted afterward), and direct `Game.rgss3a`.
3. Per-project settings isolation: new project inherits global defaults; editing `glossary`/`style`/`wrap_width` on Project A never mutates Project B.
4. Paginated streaming Review queries (`PAGE_SIZE = 50`) across 120 entries: status, category, `baris_panjang`, `cut_risk`, `code_diff`, `foreign`, `stray`, `english_left`, `left_untranslated`, `unchecked`, `skipped`, `check_later`, plus `Loose`/`Exact`/`Regex` search, `get_neighbor_entry_id` (`Prev`/`Next`/`NextError` across page boundaries), and `preview_filtered_action`.
5. **Review Focus #3**: invalid user regex in `SearchMode::Regex` returns `Err(RpgtlError::InvalidRegex(_))` without panic.
6. `bulk_replace_respecting_escapes` replaces prose word while leaving `\C[2]` / `\N[1]` untouched; `apply_to_same_original` updates matching `original` + `speaker` while skipping `skipped` entries; `scan_done_entries` marks broken `done` entries as `error` without touching `edited`; `reset_categories` resets checked categories to `pending`.
7. **Review Focus #5 & #1**: `build_backup_v1` matches `tests/fixtures/backup.json` (`app: "rpgtl-backup"`, `version: 1`, no `apiKey`, no cache); `preview_restore_v1` on existing ID returns `already_exists = true` without mutating DB; `restore_backup_v1` applies `BACKUP_KEYS` ONLY to restored project (Project B unchanged); backup with `project.langFile = true` returns `Err(RpgtlError::UnsupportedBackup(_))`; backup with `BAD_PATH` (`../x`) or invalid `SAFE_ID` fails cleanly with zero DB mutation.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path native/Cargo.toml --test storage_backup`  
Expected: FAIL.

- [ ] **Step 3: Implement `src/storage.rs` and `src/backup.rs`**

- `storage.rs`: create exact schema from Spec §6.1 (`projects`, `entries`, `orig_files`, `cache`, `settings` + indexes); wrap per-file import inserts in SQLite transactions; stream Review cursor via `stmt.query` without allocating full entry vectors; implement `bulk_replace_respecting_escapes` by splitting on `MASK` spans and running replacement only on non-escape segments.
- `backup.rs`: validate `manifest.json`, `SAFE_ID`, `BAD_PATH`, `entries.len() == m.entries`, and `!project.lang_file` **before** opening the SQLite write transaction.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test --manifest-path native/Cargo.toml --test storage_backup`  
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add native/crates/rpgtl-core/src/storage.rs native/crates/rpgtl-core/src/backup.rs native/crates/rpgtl-core/src/lib.rs native/crates/rpgtl-core/tests/storage_backup.rs
git commit -m "feat(core): add SQLite WAL storage, streaming review queries, and rpgtl-backup v1"
```

---

### Task 9: LLM HTTP Client (`llm.rs`) & Batch Translation Engine (`translate.rs`)

**Files:**
- Create: `native/crates/rpgtl-core/src/llm.rs`
- Create: `native/crates/rpgtl-core/src/translate.rs`
- Modify: `native/crates/rpgtl-core/src/lib.rs`
- Test: `native/crates/rpgtl-core/tests/translate_engine.rs`

**Interfaces:**
- Consumes: `config::*`, `error::*`, `vocab::*`, `text::*`, `glossary::*`, `storage::*`
- Produces:
  - `llm`: `ChatMessage`, `TokenUsage`, `LlmResponse`, `LlmClient` (holds `reqwest::Client` with `rustls-tls`, `cap_boost: AtomicU64`, `no_effort: AtomicBool`), `url_ok(&str) -> bool`, `parse_retry_after(&str) -> Option<u64>`, `parse_json_loose(&str) -> Option<serde_json::Value>`, `build_messages`, `test_connection(&LlmClient, &GlobalConfig, api_key: &str) -> Result<TestConnResult, RpgtlError>`
  - `translate`: `CostEstimate`, `TranslationProgress`, `BatchProgress`, `TranslationSummary`, `cache_key(src, tgt, model, orig, terms, notes) -> String`, `cache_ok(&str, &str, &str) -> bool`, `make_batches`, `auto_tune`, `estimate_cost`, `run_translation(storage, client, project_id, api_key, opts, cancel_token, progress_cb, measurer) -> Result<TranslationSummary, RpgtlError>`, `retranslate_entry`, `mark_retranslate`

- [ ] **Step 1: Write failing tests with local mock HTTP server in `tests/translate_engine.rs`**

Spin up a lightweight `tokio::net::TcpListener` HTTP mock server on `127.0.0.1:0` and test:
1. **Review Focus #3**: `url_ok` rejects `http://example.com` and accepts `https://openrouter.ai/api/v1`, `http://localhost:11434/v1`, `http://127.0.0.1:8080/v1`; invalid `extra_body` JSON returns `LlmFatal` without making a request; empty `api_key` returns `LlmFatal`.
2. **Review Focus #4**:
   - `<think>reasoning...</think>{"0":"Halo"}` stripped and parsed cleanly; fenced ` ```json ` parsed via `parse_json_loose`.
   - `fast = true` sends `{"reasoning":{"enabled":false}}` ONLY when host is `openrouter.ai`.
   - Model `deepseek-r1` on non-OpenRouter sends `reasoning_effort: "low"`; when mock replies HTTP 400 with `"unknown field reasoning_effort"`, client flips `no_effort = true` and retries immediately without that field.
   - HTTP 429 with `Retry-After: 0` (and HTTP-date parser unit test) backs off shared rate-limit gate, lowers concurrency, and recovers after 2 successful batches.
   - `finish_reason: "length"` raises `cap_boost`, discards truncated payload, bisects batch into halves, and still records token usage.
   - `gloss_fix` and `lang_fix` (`fix_rounds = 1` vs `0`) re-query missed terms / leftover English and keep the strictly better score.
   - Mid-run `CancellationToken::cancel()` stops cleanly, flushes already-finished batch entries to SQLite, returns `stopped = true`, and a subsequent `run_translation` resumes only remaining `pending`/`error` entries (hitting SQLite cache for duplicates).
3. `cache_key` matches exact SHA-256 formula from `app.js:1864`; `mark_retranslate` clears only targeted cache keys and sets `status = "error"`, `reviewed = false`.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path native/Cargo.toml --test translate_engine`  
Expected: FAIL.

- [ ] **Step 3: Implement `src/llm.rs` and `src/translate.rs`**

Port exact prompt wording (`buildMessages`, `app.js:2229-2250`), `auto_cap` (`min(16000, round(max(6000, ceil(last_len / 1.5) + 4000) * cap_boost))`), `REASONER` regex, `with_retry`, bisect budget (`12`), adaptive concurrency + shared 429 gate, `auto_tune`, `estimate_cost`, `gloss_fix`, `lang_fix`, `retranslate_entry`, and `mark_retranslate`. Throttle progress callbacks (max 4/sec or on batch completion) and compute 5-minute rolling ETA from completed batch timestamps.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test --manifest-path native/Cargo.toml --test translate_engine`  
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add native/crates/rpgtl-core/src/llm.rs native/crates/rpgtl-core/src/translate.rs native/crates/rpgtl-core/src/lib.rs native/crates/rpgtl-core/tests/translate_engine.rs
git commit -m "feat(core): implement rustls LLM client and resumable batch translation engine"
```

---

### Task 10: UniFFI Facade (`lib.rs`), Unix FD Streaming & Bindgen Verification

**Files:**
- Modify: `native/crates/rpgtl-core/src/lib.rs`
- Modify: `native/crates/rpgtl-core/README.md`
- Test: `native/crates/rpgtl-core/tests/uniffi_facade.rs`

**Interfaces:**
- Consumes: all internal modules from Tasks 2–9
- Produces (public UniFFI contract consumed by Plan 2 Android app):
  - `#[uniffi::export(callback_interface)] pub trait ProgressListener: Send + Sync { fn on_progress(&self, p: TranslationProgress); fn on_complete(&self, summary: TranslationSummary); fn on_error(&self, message: String, fatal: bool); }`
  - `#[uniffi::export(callback_interface)] pub trait ImportProgressListener: Send + Sync { fn on_step(&self, message: String, current: u32, total: u32); }`
  - `#[uniffi::export(callback_interface)] pub trait TextMeasurer: Send + Sync { fn measure_px(&self, text: String, font: String, size: f32) -> f32; }`
  - `#[derive(uniffi::Object)] pub struct RpgtlEngine`
    - `#[uniffi::constructor] pub fn new(db_path: String, cache_dir: String) -> Result<Arc<Self>, RpgtlError>`
    - Projects & Import: `list_projects()`, `get_project(id)`, `set_current_project(id)`, `set_project_target(project_id, tgt: String)`, `delete_project(id)`, `begin_import(src: String, allow_text: String) -> Result<Arc<ImportSessionHandle>, RpgtlError>`, `import_zip_path(path, src, allow_text, listener)`, `import_zip_fd(fd: i32, src, allow_text, listener)`, `import_rgss3a_path(path, src, allow_text, listener)`, `import_rgss3a_fd(fd: i32, src, allow_text, listener)`
    - `#[derive(uniffi::Object)] pub struct ImportSessionHandle`: `add_file_bytes(rel_path: String, data: Vec<u8>)`, `add_file_fd(rel_path: String, fd: i32)`, `finish(listener) -> Result<ProjectDetail, RpgtlError>`
    - Config: `load_global_config()`, `save_global_config(cfg)`, `load_project_config(project_id)`, `save_project_config(project_id, cfg)`, `test_connection(cfg, api_key)`
    - Translation: `estimate_cost(project_id, cats: Option<Vec<String>>)`, `start_translation(project_id, api_key, cats: Option<Vec<String>>, listener, measurer: Option<Box<dyn TextMeasurer>>) -> Result<Arc<TranslationHandle>, RpgtlError>`, `start_translation_filtered(project_id, api_key, filter: EntryFilter, listener, measurer: Option<Box<dyn TextMeasurer>>) -> Result<Arc<TranslationHandle>, RpgtlError>`, `retranslate_entry(project_id, entry_id, api_key, measurer)`, `mark_retranslate_filtered(project_id, filter: EntryFilter, measurer)`, `scan_done_entries(project_id)`, `reset_categories(project_id, cats)`
    - `#[derive(uniffi::Object)] pub struct TranslationHandle`: `pause()`, `cancel()`, `await_finish() -> Result<TranslationSummary, RpgtlError>`
    - Review: `query_entries(project_id, filter, page: u32, measurer)`, `get_neighbor_entry_id(project_id, filter, current_entry_id: i64, dir: NeighborDirection, measurer)`, `preview_filtered_action(project_id, filter, measurer)`, `get_entry_detail(project_id, entry_id)`, `save_entry_edit(project_id, entry_id, translation, reviewed)`, `set_entry_flags(project_id, entry_id, reviewed, check_later, skipped)`, `count_same_original(project_id, entry_id, draft_translation)`, `apply_to_same_original(project_id, entry_id, translation, reviewed)`, `bulk_replace(project_id, filter, find, replace, case_sensitive, measurer)`
    - Export & Backup: `export_patch_zip(project_id, model, out_zip_path, measurer)`, `export_rgss3a_rebuild_path(project_id, model, orig_rgss3a_path, out_rgss3a_path, measurer)`, `export_rgss3a_rebuild_fd(project_id, model, orig_rgss3a_fd: i32, out_rgss3a_path, measurer)`, `build_backup(project_id, out_zip_path)`, `preview_restore(zip_path)`, `restore_backup(zip_path, overwrite: bool)`
    - Storage: `storage_stats()`, `clear_cache()`, `reset_all()`

- [ ] **Step 1: Write failing end-to-end UniFFI facade test in `tests/uniffi_facade.rs`**

Exercise the full lifecycle exclusively through `RpgtlEngine`:
1. `RpgtlEngine::new(temp_db, temp_cache)`
2. `import_rgss3a_fd` (via `OwnedFd::into_raw_fd()` on Linux/Android) + `begin_import`/`add_file_bytes`/`finish` for MV project
3. `set_project_target` → `estimate_cost` → `start_translation` (against mock `127.0.0.1` server) → `await_finish` → verify `ProgressListener` callbacks fired
4. `query_entries` → `get_neighbor_entry_id` → `preview_filtered_action` → `get_entry_detail` → `save_entry_edit` → `bulk_replace` → `mark_retranslate_filtered` → `start_translation_filtered`
5. `export_patch_zip` + `export_rgss3a_rebuild_fd` → verify output files exist and pass round-trip
6. `build_backup` → `delete_project` → `restore_backup` → verify project & per-project config restored intact

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path native/Cargo.toml --test uniffi_facade`  
Expected: FAIL.

- [ ] **Step 3: Implement `RpgtlEngine` UniFFI facade in `src/lib.rs` and update `README.md`**

- Own a 2-worker `tokio::runtime::Runtime` inside `RpgtlEngine`.
- On `#[cfg(unix)]`, convert `fd: i32` via `unsafe { std::fs::File::from_raw_fd(fd) }` inside `import_zip_fd`, `import_rgss3a_fd`, `add_file_fd`, and `export_rgss3a_rebuild_fd` (so Kotlin `ParcelFileDescriptor.detachFd()` transfers ownership cleanly with zero double-close).
- Ensure `RpgtlEngine` drops cleanly without leaking background tasks or temp files in `cache_dir`.
- Update `native/crates/rpgtl-core/README.md` with the final module map, `cargo test` commands, and `uniffi-bindgen` invocation.

- [ ] **Step 4: Run full workspace test suite & UniFFI Kotlin bindgen smoke check**

Run: `cargo test --manifest-path native/Cargo.toml`  
Expected: ALL test targets PASS.  
Run: `cargo build --manifest-path native/Cargo.toml --lib --bin uniffi-bindgen && native/target/debug/uniffi-bindgen generate --library native/target/debug/librpgtl_core.so --language kotlin --out-dir /tmp/rpgtl-bindings-check && ls -la /tmp/rpgtl-bindings-check`  
*(Note: if `/tmp` is inconvenient, use `native/target/bindings-check` and remove it right after.)*  
Expected: Clean `.kt` UniFFI bindings generated with exit code 0 and zero warnings/errors.

- [ ] **Step 5: Commit**

```bash
git add native/crates/rpgtl-core/
git commit -m "feat(core): expose complete RpgtlEngine UniFFI facade and verify Kotlin bindgen"
```
