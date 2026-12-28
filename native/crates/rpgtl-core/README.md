# `rpgtl-core`

Inti mesin Rust untuk **RPG Maker Translator Native Android** (MV, MZ, dan VX Ace), diekspos ke Kotlin melalui **UniFFI 0.28** proc-macros (`RpgtlEngine`, `ImportSessionHandle`, `TranslationHandle`).

## Modul

| Modul | Tanggung jawab |
| --- | --- |
| `config.rs` | Konstanta global (`PAGE_SIZE = 50`, `LINE_WARN = 48`, `BACKUP_VERSION = 1`, `BACKUP_KEYS`), `GlobalConfig`, `ProjectConfig`, `eff_cfg`, `ui_msg` |
| `error.rs` | `RpgtlError` (`uniffi::Error`) dan `LlmErrDetail` |
| `vocab.rs` | Deteksi bahasa (`ja`/`zh`/`en`/`id`), `ESC_PATTERN` & `ESC_FAST_PATTERN` (termasuk `\#`), `stray`, `foreign_words`, `english_left`, `garbled`, `left_untranslated`, `fix_kana` |
| `glossary.rs` | `parse_glossary` (split `=`), `parse_notes`, pencocokan istilah, `sim_norm`, `similarity` |
| `text.rs` | Masking/unmasking (`mask_text`, `unmask_text`, `unmask_full`), `code_problem`, `code_diff`, `cut_risk`, `has_long_line`, `wrap_lines`, `split_pages`, trait `TextMeasurer` |
| `zip_io.rs` | Pembaca ZIP streaming (`ZipStreamReader`), sanitasi path, dan penulis ZIP deflate |
| `rgss3a.rs` | Parser dan rebuild streaming arsip VX Ace `Game.rgss3a` (XOR simetris) |
| `marshal.rs` | Codec lossless Ruby Marshal 4.8 (`marshal_to_view` / `view_to_marshal`) dengan `MAX_DEPTH = 64` dan pelestarian urutan hash `__ord` |
| `plugins.rs` | Deteksi plugin message (`YEP_MessageCore`, `VisuMZ_1_MessageCore`), parser/builder `js/plugins.js`, dan aturan `pluginAllow` |
| `extract.rs` | Ekstraksi teks MV/MZ JSON, file bahasa `languages/*.json` (`lang:*`), dan VX Ace `.rvdata2`, pemindaian gap dan `Scripts.rvdata2` |
| `diff_guard.rs` | Verifikasi struktural patch sebelum ekspor agar tidak merusak struktur data game |
| `patch.rs` | Penerapan terjemahan, word-wrap / `<WordWrap>`, preservasi format `fmt_lang` & BOM, verifikasi round-trip `.rvdata2`, ekspor `.zip` & rebuild `Game.rgss3a` |
| `storage.rs` | SQLite WAL (`rusqlite` bundled), `ImportSession` inkremental (termasuk `begin_import_lang`), kueri Review streaming (halaman 50 item), `bulk_replace_respecting_escapes`, `scan_done_entries`, `reset_categories`, cache terjemahan |
| `backup.rs` | Ekspor, pratinjau, dan pemulihan `rpgtl-backup` v1 (termasuk proyek `langFile: true` beserta metadata `bom`, memvalidasi `SAFE_ID` dan `BAD_PATH`) |
| `llm.rs` | Klien HTTP `reqwest` + `rustls-tls` (tanpa OpenSSL), validasi `url_ok`, strip `<think>`, `parse_json_loose`, `Retry-After`, fallback `reasoning_effort`, toggle `fast` OpenRouter |
| `translate.rs` | Mesin terjemahan batch resumable, `auto_tune`, `estimate_cost`, `cache_key` SHA-256, bisect `length`, gerbang 429 adaptif, `gloss_fix`, `lang_fix`, `retranslate_entry`, `mark_retranslate` |
| `lib.rs` | Facade UniFFI: `RpgtlEngine` (termasuk `begin_import_lang`), `ImportSessionHandle`, `TranslationHandle`, `ProgressListener`, `ImportProgressListener`, `TextMeasurer`, streaming Unix FD (`from_raw_fd`) |

## Pengembangan & Pengujian

```bash
# Jalankan seluruh pengujian Rust (termasuk mock HTTP server & facade UniFFI):
cargo test --manifest-path native/Cargo.toml

# Generate binding Kotlin UniFFI (untuk Android/CI):
cargo build --manifest-path native/Cargo.toml -p rpgtl-core --lib --bin uniffi-bindgen --features bindgen
# Wajib dijalankan dari direktori native/ (uniffi-bindgen memanggil cargo metadata):
(cd native && ./target/debug/uniffi-bindgen generate \
  --library ./target/debug/librpgtl_core.so \
  --language kotlin \
  --out-dir ./android/app/build/generated/uniffi/kotlin)
```

> Catatan: binary `uniffi-bindgen` berada di balik feature Cargo `bindgen` (`--features bindgen`) agar build `.so` Android tidak menarik `uniffi/cli`.
