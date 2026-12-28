# RPGM+

Aplikasi **Android native** (`id.rpgtl.app`) untuk menerjemahkan game **RPG Maker MV, MZ, dan VX Ace** dengan LLM, menggunakan mesin inti **Rust** (`rpgtl-core`) dan UI **Kotlin / Jetpack Compose** via **UniFFI 0.28**.

## Fitur Utama

- **Engine yang didukung**:
  - **RPG Maker MV / MZ**: folder `data/`, file `.zip`, dan `js/plugins.js`.
  - **RPG Maker VX Ace**: folder `Data/` (`.rvdata2` lossless Ruby Marshal 4.8) dan arsip terenkripsi `Game.rgss3a` (streaming read & rebuild).
  - **File Bahasa JSON (`languages/*.json`)**: impor multi-file `.json` bersarang/datar dengan pelestarian urutan kunci, indentasi, `CRLF`, dan UTF-8 BOM.
- **Bahasa sumber**: Otomatis, Jepang (`ja`), China (`zh`), Inggris (`en`), dan Semua (`all`).
- **Terjemahan LLM paralel**: klien `reqwest` + `rustls-tls` (tanpa OpenSSL), dukungan OpenRouter (`cache_control` opsional), masking/unmasking kode escape, auto-bisect saat terpotong, retry adaptif 429, serta glosarium & catatan karakter.
- **Review & QA cepat**: paginasi SQLite WAL (50 item/halaman), filter isu (sisa kanji/kana, kata asing, baris panjang, belum diterjemahkan), bulk replace aman terhadap kode escape, dan pemindaian ulang entri `done`.
- **Ekspor aman**: verifikasi struktural `diff_guard`, word-wrap / `<WordWrap>`, ekspor `.zip` atau rebuild `Game.rgss3a`.
- **Cadangan & pemulihan (`rpgtl-backup` v1)**: kompatibel untuk proyek MV/MZ/VX Ace maupun `File bahasa`. API key tidak pernah disimpan ke cadangan.

## Struktur Repositori

- [`native/crates/rpgtl-core/`](native/crates/rpgtl-core/README.md) — mesin Rust (ekstraksi, Marshal 4.8, RGSS3A, patch, SQLite, LLM, UniFFI).
- `native/android/` — aplikasi Android Kotlin + Jetpack Compose (`id.rpgtl.app`).
- `.github/workflows/android-build.yml` — workflow GitHub Actions untuk membangun APK.

## Pengembangan & Build

### Pengujian Rust (lokal)

```bash
cargo test --manifest-path native/Cargo.toml
```

### Build APK (GitHub Actions)

Workflow `android-build.yml` di GitHub Actions akan:
1. Mengompilasi `rpgtl-core` untuk `arm64-v8a` / target Android.
2. Menghasilkan binding Kotlin UniFFI dari library hasil build.
3. Membangun APK Android menggunakan Gradle.

> Catatan: Aplikasi web PWA lama sudah dihapus dari branch `main` (tetap tersedia di riwayat Git jika sewaktu-waktu diperlukan sebagai referensi). Seluruh fixture dan aset kosakata pengujian tetap disimpan di `native/crates/rpgtl-core/tests/fixtures/` dan `native/crates/rpgtl-core/assets/vocab/`.
