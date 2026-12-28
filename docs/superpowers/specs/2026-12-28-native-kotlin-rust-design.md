# Desain: RPG Maker Translator Native Android (Rust + Kotlin)

Tanggal: 2026-12-28  
Status: Siap ditinjau & disetujui (builder check selesai)  
Referensi Web Saat Ini: `app.js` (3.909 baris), `lang-vocab.js` (224 baris), `app.css` (220 baris), `README.md`

---

## 1. Tujuan dan Latar Belakang

Mengubah aplikasi web PWA **RPG Maker Translator** menjadi aplikasi **Android full native** berbasis **Rust + Kotlin (Jetpack Compose)** yang dijembatani **UniFFI**.

Alasan utama:
- File game yang diterjemahkan pengguna umumnya **besar** (puluhan ribu baris teks dan/atau arsip `Game.rgss3a` / `.zip` besar) serta mencakup **MV, MZ, dan VX Ace**.
- Versi browser terbatas oleh memori tab, batas IndexedDB, CORS, *throttling* saat layar mati/background, serta tidak bisa mengakses folder game atau arsip besar secara streaming tanpa memuat seluruh data ke RAM.
- Build APK dilakukan melalui **GitHub Actions**, sedangkan pengujian inti Rust dapat dijalankan lokal di perangkat `aarch64` (`rustc 1.100.1`, `cargo 1.100.1`, `aarch64-linux-android-clang`, `lld`).

---

## 2. Goals, Non-Goals, dan Anti-Goals

### Goals (Fase 1)
1. **Dukungan engine penuh untuk MV, MZ, dan VX Ace** (impor, ekstraksi, patch, `diff_guard`, dan ekspor):
   - Folder `data/` / `Data/` (plus opsional `js/plugins.js`), `.zip` game, dan arsip terenkripsi `Game.rgss3a` (termasuk `Game.rgss3a` besar di dalam `.zip` lewat ekstraksi streaming ke file sementara di cache aplikasi).
   - Format keluaran: JSON (MV/MZ), `js/plugins.js` (bila ada parameter plugin), `.rvdata2` dengan verifikasi round-trip, serta rebuild `Game.rgss3a` secara streaming tanpa memuat isi file non-ubah ke RAM.
2. **Rust full engine (`rpgtl-core`) via UniFFI**:
   - Seluruh logika inti yang dibutuhkan Fase 1 (setara bagian inti `app.js`): konfigurasi global + per-proyek, SQLite storage, ZIP & CRC-32, Ruby Marshal 4.8 AST lossless, RGSS3A, ekstraksi & `scanGaps` / `scanScripts`, deteksi plugin message, masker & validasi kode escape, deteksi bahasa (`lang-vocab`), pemecahan baris/halaman & `<WordWrap>`, `diff_guard`, `build_patch`, glosarium/catatan karakter/kemiripan Dice, backup/restore kompatibel `rpgtl-backup` v1 (untuk proyek MV/MZ/VX Ace), klien HTTP LLM kompatibel OpenAI, toggle `fast` (OpenRouter `reasoning: { enabled: false }`), batching/retry/backoff/Retry-After/bisect/`glossFix`/`langFix`/cache/resume/estimasi biaya, *Periksa hasil* (scan ulang semua `done` → `error`), dan *Kembalikan ke teks asli* (reset kategori ke `pending`).
3. **Kotlin + Jetpack Compose thin UI**:
   - 5 tab utama sesuai alur web: `Proyek`, `Translate`, `Review`, `Ekspor`, `Pengaturan`.
   - Pengaturan konten **per-proyek** (`glossary`, `charNotes`, `style`, `pluginAllow`, serta wrap/pixel settings), dengan nilai default global untuk proyek baru.
   - Tab `Translate`: tombol **Periksa hasil** (scan `done` → `error` untuk `stray`/`foreign`/`english`/`garbled`/`lenOff`/`numDiff`) dan **Kembalikan ke teks asli** (reset kategori terpilih ke `pending`).
   - Fitur Review inti: daftar terpaginasi (50/halaman), tampilan fokus satu teks (konteks 3 baris sebelumnya, glosarium cocok, teks mirip, edit manual, kotak *Sudah dicek*, tag *Cek nanti*, lewati/*skipped*, terapkan ke teks sama persis), badge `baris panjang` (`LINE_WARN = 48`), pencarian (longgar, persis, regex), filter status/kategori/masalah inti (`Error`, `Kode berubah`, `Mungkin terpotong`, `Kata asing PT/ES`, `Masih ada Jepang/aksara asing`, `Ada kata Inggris`, `Belum diterjemahkan`, `Belum dicek`, `Skipped`, `Tag: cek nanti`), ganti kata massal (aman terhadap kode escape), serta aksi massal (*Terjemah ulang sekarang* & *Tandai untuk diterjemah ulang*).
   - **Storage Access Framework (SAF)** untuk pilih folder/zip/`Game.rgss3a` dan simpan file patch/backup.
   - **Foreground Service (`dataSync`) + `PARTIAL_WAKE_LOCK` + notifikasi progres** agar proses terjemah tahan layar mati/pindah aplikasi, mendukung jeda/lanjut/batal, serta menangani `onTimeout()` Android 15 dengan jeda rapi.
   - Penyimpanan **API key** aman (memori saja secara default; bila *Ingat key* aktif, dienkripsi dengan **Android Keystore** AES-GCM).
   - Implementasi callback `TextMeasurer` memakai `android.graphics.Paint.measureText` untuk mode lebar piksel (memakai fallback font sistem Android sebagai perkiraan di Fase 1, sama seperti catatan `README.md` web).
4. **Kompatibilitas `rpgtl-backup` v1 (MV/MZ/VX Ace)**: dapat membuat dan memulihkan file `.zip` cadangan yang kompatibel dengan versi web (`manifest.json`, `entries.json`, `orig/{i}.txt`). Pemulihan menerapkan 4 `BACKUP_KEYS` (`glossary`, `style`, `charNotes`, `pluginAllow`) **hanya ke proyek yang dipulihkan**, tanpa menimpa pengaturan proyek lain. Backup berjenis `langFile: true` ditolak dengan pesan error yang jelas di Fase 1.
5. **Paritas terverifikasi**: *golden test* di Rust memakai fixture hasil output referensi `app.js` (`globalThis.__RPGTL_TEST__`).
6. **GitHub Actions CI**: kompilasi library Rust `aarch64-linux-android` via `cargo-ndk`, generate binding Kotlin UniFFI, jalankan `cargo test`, build APK debug/release, dan unggah artefak APK.

### Non-Goals (Ditunda ke Fase 2+)
- Proyek **File bahasa JSON** (`languages/en.json`, JSON datar gaya MTool), termasuk restore backup `langFile: true`.
- Mode **Terjemah lewat chat AI** (salin/tempel manual tanpa API).
- **Penjelajah Penyimpanan** penuh ala file manager (`#/penyimpanan`). Pada Fase 1 cukup ringkasan ukuran database/cache + tombol *Kosongkan cache* dan *Hapus proyek* di Pengaturan/Proyek.
- Workflow Review/Proyek lanjutan: `fillFromPristine` (pilih ulang file asli untuk isi kategori tertentu), `searchOrig` (pencarian fuzzy di seluruh `orig_files`), `FUNC_FILTERS` (13 filter tipe kode escape seperti `\V[n]`, `s[n]`, `if/else`, `$game...`), *Glosarium tidak dipakai*, *Terjemahan tidak konsisten (teks mirip)*, serta sub-filter bahasa `transLang` 6 mode lengkap (*Campuran*, *Dominan Inggris*, *Bahasa Indonesia bersih*).
- Muat file font `.ttf`/`.otf` kustom dari SAF/zip untuk pengukuran mode lebar piksel.
- Ekstraksi otomatis nama pembicara ke glosarium lewat LLM (input/edit glosarium dan catatan karakter manual tetap masuk Fase 1).
- Antarmuka desktop/CLI (arsitektur `rpgtl-core` tetap platform-agnostic agar mudah ditambah nanti, tapi tidak dibuat di Fase 1).

### Anti-Goals
- Merusak file game (`.json`, `.rvdata2`, `Game.rgss3a`, `js/plugins.js`): `diff_guard` dan verifikasi balik Marshal `.rvdata2` tidak boleh dilewati atau dinonaktifkan.
- Memuat seluruh `Game.rgss3a` besar atau seluruh tabel `entries` (puluhan ribu baris) ke RAM maupun mengirim array raksasa melewati batas UniFFI.
- Memutus kompatibilitas dengan file `rpgtl-backup` v1 untuk proyek MV/MZ/VX Ace dari versi web.
- Menimpa glosarium/gaya/catatan karakter proyek A saat mengedit atau memulihkan cadangan proyek B.
- Menyimpan atau mencatat API key di SQLite, log, laporan patch, atau file cadangan.
- Menghapus atau memodifikasi file web PWA di root repo (kode native hidup di folder `native/` agar versi web tetap utuh sebagai referensi dan alat pembuat fixture).

---

## 3. Batasan Teknis (Constraints)

- **Lingkungan lokal (`aarch64` Android)**: tersedia `rustc 1.100.1`, `cargo 1.100.1`, `aarch64-linux-android-clang`, dan `lld`, dengan RAM tersedia ~1,6 GB (total 7,6 GB). Tidak ada JDK, Gradle, atau Android SDK lokal.
- **CI**: APK dibangun di **GitHub Actions** (`ubuntu-latest`).
- **Tanpa dependensi C OpenSSL**: klien HTTP Rust wajib memakai TLS berbasis `rustls` (mis. `reqwest` dengan `rustls-tls` + `webpki-roots` / sertifikat Mozilla) agar cross-compile Android stabil.
- **Target Android**: `minSdk = 26` (Android 8.0), `targetSdk = 35`, ABI default `arm64-v8a` (opsi build ABI tambahan lewat flag/input workflow CI).
- **Android 14/15 Foreground Service**: wajib mendeklarasikan `foregroundServiceType="dataSync"`, izin `FOREGROUND_SERVICE` + `FOREGROUND_SERVICE_DATA_SYNC`, serta izin `POST_NOTIFICATIONS` (runtime Android 13+) dan `WAKE_LOCK`. Karena Android 15 (API 35) membatasi total durasi `dataSync` maksimal **6 jam per 24 jam**, `TranslationService` wajib mengimplementasikan `onTimeout()` untuk memicu `CancelToken`, menunggu flush ke SQLite, melepas `WakeLock`, dan mengirim notifikasi bahwa kuota waktu harian tercapai agar pengguna dapat melanjutkan nanti.
- **Re-select sumber `Game.rgss3a` saat ekspor**: sama seperti versi web, arsip mentah `Game.rgss3a` tidak diduplikasi ke database internal (hanya `Data/*.rvdata2` yang disimpan sebagai Marshal JSON view di `orig_files`). Saat membangun ulang `Game.rgss3a`, pengguna memilih ulang file `Game.rgss3a` asli lewat SAF (atau memakai persistable URI permission bila masih valid).

---

## 4. Pendekatan yang Dipertimbangkan

### Pembagian Rust vs Kotlin
1. **WebView / Capacitor hybrid** *(ditolak)*: cepat, tetapi tetap terbatas oleh WebView/IndexedDB/RAM untuk file besar dan bukan full native.
2. **Opsi B — Rust pure compute + Kotlin orchestration** *(ditolak)*: Room (SQLite) dan OkHttp ada di Kotlin, Rust hanya parsing/masking/diff_guard. Memudahkan HTTP/TLS Android, tetapi untuk proyek besar puluhan ribu teks terjadi overhead serialisasi bolak-balik Kotlin↔Rust dan engine Rust tidak mandiri.
3. **Opsi A — Rust Full Engine + Kotlin Thin UI via UniFFI** *(dipilih)*: parsing, SQLite, streaming I/O, batch scheduler, dan klien LLM seluruhnya satu atap di Rust; Kotlin fokus pada Compose UI, SAF, Foreground Service, Keystore, dan `Paint.measureText`. Paling hemat RAM untuk file besar, minim lalu lintas FFI, mudah dites langsung dengan `cargo test`, dan siap dipakai ulang untuk CLI/desktop di masa depan.

### Cakupan Fase 1
1. **Opsi 1 — MV/MZ saja dulu** *(ditolak)*: lebih cepat jadi, tetapi pengguna rutin menerjemahkan game VX Ace juga.
2. **Opsi 2 — MV/MZ + VX Ace langsung di Fase 1** *(dipilih)*: memasukkan parser/writer Ruby Marshal 4.8 dan streaming `Game.rgss3a` sejak awal agar langsung berguna untuk seluruh tipe game utama pengguna.

---

## 5. Arsitektur dan Struktur Repo

```text
RPGM+/
├── index.html, app.js, app.css, ...   # Web PWA lama (tetap utuh sebagai referensi)
├── docs/superpowers/specs/            # Dokumen desain
├── .github/workflows/
│   └── android-build.yml              # CI build Rust (.so) + UniFFI bindings + APK
└── native/
    ├── Cargo.toml                     # Workspace Rust
    ├── crates/
    │   └── rpgtl-core/                # Library (rlib + cdylib) + UniFFI schema/macros
    │       ├── Cargo.toml
    │       ├── README.md
    │       ├── assets/vocab/          # Kosakata diekstrak dari lang-vocab.js
    │       ├── src/
    │       │   ├── lib.rs             # Ekspor UniFFI + facade RpgtlEngine
    │       │   ├── config.rs          # Konstanta, DEFAULT_CONFIG, DEFAULT_STYLE
    │       │   ├── error.rs           # Error bertipe UniFFI (termasuk Fatal/Abort/Split)
    │       │   ├── storage.rs         # SQLite (WAL, schema, paginasi, batch insert, cache)
    │       │   ├── vocab.rs           # Deteksi bahasa ID/EN/JA/PT-ES (embed aset vocab)
    │       │   ├── text.rs            # Masker, kode escape, kwLost, visWidth, wrap/page, cutRisk, fixKana, numDiff, lenOff, keyOnly
    │       │   ├── marshal.rs         # Ruby Marshal 4.8 <-> View JSON lossless (.rvdata2)
    │       │   ├── rgss3a.rs          # Streaming parse, XOR, read & rebuild RGSS3A via Read+Seek+Write
    │       │   ├── zip_io.rs          # Streaming ZIP reader/writer + CRC-32
    │       │   ├── plugins.rs         # Parse/build js/plugins.js, detectMessagePlugins, parseAllow, autoParam, nestedLeaves
    │       │   ├── extract.rs         # extractFile, readMulti/readRun, scanGaps, scanScripts, similarity/Dice
    │       │   ├── diff_guard.rs      # diffGuard JSON & validasi round-trip rvdata2
    │       │   ├── patch.rs           # applyTranslations, fixAceCmds, buildPatch, exportProject
    │       │   ├── backup.rs          # buildBackup / restoreBackup kompatibel rpgtl-backup v1
    │       │   ├── glossary.rs        # parseGlossary, termsFor, glossMissing, parseNotes, notesFor
    │       │   ├── llm.rs             # Klien reqwest+rustls, reasoning suppression, max_tokens, parseJsonLoose, retry/Retry-After
    │       │   └── translate.rs       # makeBatches, autoTune, estimateCost, translateBatch/bisect, glossFix, langFix, runTranslation, retranslate/mark
    │       └── tests/
    │           ├── fixtures/          # Golden fixtures dari app.js (__RPGTL_TEST__)
    │           └── *.rs               # Unit & parity tests
    └── android/
        ├── README.md
        ├── build.gradle.kts / settings.gradle.kts / gradle/
        └── app/
            ├── build.gradle.kts
            └── src/main/
                ├── AndroidManifest.xml
                ├── res/
                └── kotlin/id/rpgtl/app/
                    ├── MainActivity.kt
                    ├── RpgtlApp.kt             # Init RpgtlEngine + Keystore + notification channel
                    ├── data/
                    │   ├── KeyVault.kt         # Android Keystore AES-GCM untuk API key opsional
                    │   ├── PrefsStore.kt       # Preferensi UI ringan (tanpa API key)
                    │   └── SafHelper.kt        # Picker folder/file, detach FD, temp staging, simpan hasil
                    ├── service/
                    │   ├── TranslationService.kt  # Foreground Service (dataSync) + WakeLock + notifikasi
                    │   └── AndroidTextMeasurer.kt # Callback TextMeasurer via Paint.measureText
                    └── ui/
                        ├── theme/              # Material 3 light/dark selaras app.css
                        ├── navigation/         # 5 tab bottom bar + layar fokus Review
                        ├── proyek/             # Impor folder/zip/rgss3a, diagnostik, cadangan/pemulihan
                        ├── translate/          # Kategori, estimasi biaya, status batch, pengingat cadangan
                        ├── review/             # Daftar paginasi, filter, fokus edit, ganti/aksi massal
                        ├── ekspor/             # Ekspor patch zip & rebuild Game.rgss3a + patch report
                        └── pengaturan/         # Provider/API key, batching, wrapping, glosarium, cache
```

---

## 6. Desain Inti `rpgtl-core` (Rust)

### 6.1 Skema SQLite (`rpgtl.db`)
Diaktifkan dengan `PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;`.

- `projects(id TEXT PRIMARY KEY, meta_json TEXT NOT NULL, project_config_json TEXT NOT NULL, updated_at INTEGER NOT NULL)`
  - `meta_json` menyimpan struktur proyek setara web (`engine`, `src`, `tgt`, `scriptsDiag`, `gaps`, `langSkip`, `msgPlugins`, `pluginsSeen`, `allow`, `paramNote`, `catV`, `files`, `broken`, `counts`, `total`, `keySkipped`).
  - `project_config_json` menyimpan pengaturan **per-proyek** (`glossary`, `charNotes`, `style`, `pluginAllow`, serta pengaturan wrapping/piksel `wrapWidth`, `wrapFace`, `wrapRows`, `wrapPx`, `wrapFont`, `wrapFontSize`, `wrapBox`, `wrapBoxFace`, `msgWrap`, `labelMax`). Proyek baru diinisialisasi dengan salinan nilai default global dari `settings`.
- `entries(id INTEGER PRIMARY KEY AUTOINCREMENT, project_id TEXT NOT NULL, file TEXT NOT NULL, category TEXT NOT NULL, status TEXT NOT NULL, hash TEXT NOT NULL, original TEXT NOT NULL, translation TEXT, speaker TEXT, error TEXT, reviewed INTEGER NOT NULL DEFAULT 0, check_later INTEGER NOT NULL DEFAULT 0, payload_json TEXT NOT NULL, FOREIGN KEY(project_id) REFERENCES projects(id) ON DELETE CASCADE)`
  - `payload_json` menyimpan metadata posisi (`path`, `index`, `run`, `meta`, dsb.) sehingga kolom panas tetap terindeks cepat untuk filter/paginasi tanpa deserialisasi JSON besar pada setiap scan.
  - Indeks: `(project_id, id)`, `(project_id, file)`, `(project_id, status)`, `(project_id, category)`, `(hash)`.
- `orig_files(project_id TEXT NOT NULL, path TEXT NOT NULL, text TEXT NOT NULL, PRIMARY KEY(project_id, path), FOREIGN KEY(project_id) REFERENCES projects(id) ON DELETE CASCADE)`
  - Untuk `.rvdata2`, kolom `text` menyimpan string JSON view hasil `marshal_to_view` — persis sama dengan `app.js` agar `build_patch` dan `rpgtl-backup` v1 kompatibel penuh.
- `cache(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL)`
  - Kunci SHA-256 memakai formula identik dengan web (hash sumber + parameter relevan).
- `settings(key TEXT PRIMARY KEY, value TEXT NOT NULL)`
  - Hanya konfigurasi global non-rahasia (`current_project`, `config_json` untuk provider/batching/harga/default proyek baru tanpa `apiKey`).

### 6.2 Strategi File Besar & I/O Streaming (SAF ↔ Rust)
- **ZIP / `Game.rgss3a` dari SAF**: Kotlin membuka `ParcelFileDescriptor` (`"r"`), memanggil `detachFd()`, lalu menyerahkan `fd: i32` ke Rust (`std::fs::File::from_raw_fd`). Bila URI tidak *seekable* (jarang, misalnya penyedia cloud), Kotlin menyalin stream ke file sementara di `cacheDir` dan menyerahkan path-nya.
- **`Game.rgss3a` di dalam `.zip`**: Rust mengekstrak entry `.rgss3a` secara streaming ke file sementara di `appCacheDir` (bukan `Vec<u8>` di RAM), lalu membuka file sementara tersebut dengan `rgss3a::parse` & `read_rvdata2` dan menghapusnya setelah impor selesai.
- **Folder `data/` / `Data/` (SAF)**: Kotlin menelusuri `DocumentsContract` child URIs, lalu meneruskan tiap file yang relevan (`data/*.json`, `Data/*.rvdata2`, `js/plugins.js`) melalui sesi impor incremental (`ImportSession` di UniFFI: `begin_import` → `add_file_fd` / `add_file_bytes` → `finish_import`). Dengan begitu tidak perlu menyalin seluruh folder ke memori sekaligus dan transaksi SQLite di-commit per file.
- **Ekspor patch `.zip` dan rebuild `Game.rgss3a`**:
  - Rust menulis langsung ke path output sementara di `cacheDir` (atau FD output seekable untuk `rebuild_rgss3a` yang menyalin blok terenkripsi non-ubah secara berurutan dengan buffer tetap 1 MB).
  - Kotlin kemudian menyalin/memindahkan hasil ke URI SAF pilihan pengguna (`ACTION_CREATE_DOCUMENT`) dan menghapus file sementara.
- **Pencarian & Filter Review (50k+ baris)**:
  - Query SQLite terindeks untuk filter berbasis status/kategori/reviewed/check_later dan paginasi 50 item.
  - Pencarian regex/longgar/persis serta filter berbasis komputasi (`code_diff`, `cut_risk`, `foreign_words`, `stray`, `english_left`, `left_untranslated`) dijalankan di thread background Rust secara streaming cursor SQLite (`rusqlite::Statement::query`) dan hanya mengembalikan 50 ID/ringkasan per halaman ke Kotlin. Tidak ada pengambilan seluruh tabel ke memori JVM.

### 6.3 Boundary UniFFI & Threading
- Satu instance global/owned `RpgtlEngine` diinisialisasi dengan `db_path: String` dan `cache_dir: String`.
- `RpgtlEngine` memiliki runtime `tokio` multi-thread internal (mis. 2 worker thread, cukup untuk I/O HTTP paralel tanpa membebani CPU/RAM HP).
- Operasi panjang bersifat non-blocking atau dipanggil dari `Dispatchers.IO` Kotlin dengan `CancelToken` (wrapping `CancellationToken` Tokio) + callback `ProgressListener` ter-throttle (maks ~4 pembaruan/detik atau saat batch selesai).
- Semua tipe return di UniFFI **dipaginasi/ringkas**:
  - `ProjectSummary`, `ProjectDetail` (diagnostik impor, `counts`, `gaps`, `scriptsDiag`)
  - `ImportReport`, `ImportSession`
  - `EntryFilter` + `EntryPage { items: Vec<EntrySummary>, total: u64, page: u32 }`
  - `EntryDetail` (termasuk konteks 3 baris, istilah glosarium cocok, teks mirip)
  - `TranslateConfig` (`api_key: String` hanya dikirim di memori saat `test_connection`, `start_translation`, atau `retranslate_entry`; tidak disimpan ke SQLite) dan `ProjectConfig` (pengaturan per-proyek)
  - `scan_done_entries(project_id)` (*Periksa hasil*) & `reset_categories(project_id, cats)` (*Kembalikan ke teks asli*)
  - `TranslationHandle` (`pause()` / `cancel()`, event via `ProgressListener`)
  - `TextMeasurer` callback trait (`measure_px(text: String, font: String, size: f32) -> f32`)
  - `ExportResult` / `BackupInfo` / `RestorePreview`

### 6.4 Perilaku Kunci yang Wajib Setara `app.js`
- **Ruby Marshal 4.8 (`marshal.rs`)**: representasi AST/view JSON lossless (`__c`, `__h: 'i'|'s'`, `__x` base64 untuk tipe biner/eksotis) identik dengan `app.js`, termasuk round-trip verification sebelum menerima output `.rvdata2` di `build_patch`.
- **RGSS3A (`rgss3a.rs`)**: header `RGSSAD\0\x03`, key transform `(key.wrapping_mul(9).wrapping_add(3))`, XOR simetris per 4-byte `(fk.wrapping_mul(7).wrapping_add(3))`, penggabungan rentang copy berurutan saat rebuild.
- **Masking & Validasi (`text.rs`)**: token `⟦n⟧`, `kwLost`, `codeProblem`, `stray` (membiarkan `・`, `ー`, dll. sesuai `app.js`), `fixKana`, `foreignWords`, `englishLeft`, `numDiff`, `lenOff`, `keyOnly`, `cutRisk` (`CUT_MAX`, `CUT_RATIO`), dan `LINE_WARN = 48` (badge `baris panjang`).
- **Wrap / Paging / Message Core**: `wrapLines`, `splitPages` (dialog saja, header Show Text disalin), serta `<WordWrap>` untuk `YEP_MessageCore` / `VisuMZ_1_MessageCore`. Mode karakter memakai `visWidth`; mode piksel memakai callback `TextMeasurer` dari Kotlin `Paint.measureText` (dengan fallback font sistem Android sebagai perkiraan di Fase 1).
- **Klien LLM & Batching (`llm.rs`, `translate.rs`)**:
  - Format request OpenAI-compatible *chat completions*, `extraBody` JSON merge, pembatasan `https://` (kecuali `localhost` / `127.0.0.1`).
  - `max_tokens` otomatis (6.000–20.000 saat `0`), deteksi `finish_reason: length` -> buang hasil & bisect batch.
  - Toggle `fast` (khusus OpenRouter: kirim `reasoning: { enabled: false }`).
  - Penekanan mode berpikir otomatis untuk model penalar (`gpt-oss`, `o1`, `o3`, `o4`, `deepseek-r1`, `qwq`, `magistral`, `reasoner`) dengan fallback otomatis bila provider menolak dengan HTTP 400 terkait reasoning/effort.
  - Retry dengan backoff eksponensial + `Retry-After`, konkurensi otomatis (`autoTune`), putaran perbaikan `glossFix` & `langFix` (level 0/1/2), serta pembuangan cache selektif saat *Tandai untuk diterjemah ulang*.
  - *Periksa hasil* (scan streaming seluruh entri `done` terhadap `stray`/`foreignWords`/`englishLeft`/`garbled`/`lenOff`/`numDiff` dan tandai `error`) serta *Kembalikan ke teks asli* (reset kategori terpilih ke `pending`).
- **Backup v1 (`backup.rs`)**: membaca/menulis format `rpgtl-backup` versi 1 (`manifest.json`, `entries.json`, `orig/{i}.txt`), validasi `SAFE_ID` dan `BAD_PATH`, tanpa `apiKey` maupun cache, serta mode konfirmasi bila ID proyek sudah ada (`RestorePreview`). Saat restore, 4 `BACKUP_KEYS` (`glossary`, `style`, `charNotes`, `pluginAllow`) ditulis ke `project_config_json` proyek tersebut saja (tidak menimpa proyek lain atau default global). Cadangan dengan `project.langFile === true` ditolak rapi di Fase 1 dengan pesan bahwa proyek *File bahasa JSON* belum didukung pada versi ini.

---

## 7. Desain Android (Kotlin + Jetpack Compose)

- **State & Arsitektur**: MVVM tipis per layar (`StateFlow`), injeksi `RpgtlEngine` tunggal dari `RpgtlApp`. Tidak ada logika bisnis berat atau duplikasi regex/masking di Kotlin.
- **Layar & Navigasi**:
  1. `Proyek`: daftar proyek, impor via SAF (folder `data`/`Data`, `.zip`, `Game.rgss3a`), ringkasan diagnostik (`engine`, `counts`, `gaps`, `scriptsDiag`, `msgPlugins`, `broken`), cadangan/pemulihan `rpgtl-backup` v1, hapus proyek.
  2. `Translate`: pilih bahasa target (`id`/`en`) & kategori, estimasi token/biaya, tombol Mulai/Jeda/Lanjutkan, tombol **Periksa hasil** & **Kembalikan ke teks asli** (konfirmasi dua ketukan), status proses (jumlah selesai, durasi, ETA 5 menit terakhir, batch aktif, token terpakai), kartu pengingat cadangan.
  3. `Review`: ringkasan kategori dengan persentase selesai, pencarian (longgar/persis/regex), sheet Filter (status, kategori, masalah inti, belum dicek), kartu hasil terpaginasi (50/halaman) dengan indikator garis warna status + badge `baris panjang` / *Mungkin terpotong* (tooltip), ganti kata massal, aksi massal hasil filter (konfirmasi dua ketukan), serta **Tampilan Fokus** layar penuh.
  4. `Ekspor`: buat patch `.zip`, pilih `Game.rgss3a` asli untuk rebuild VX Ace, tampilkan `patch-report.txt` & peringatan/problem `diff_guard`, simpan lewat SAF `CreateDocument` atau bagikan via `FileProvider`.
  5. `Pengaturan`: terbagi jelas antara **Global** (Base URL, API key + toggle *Ingat key di perangkat ini* -> Android Keystore, model, tes koneksi, `fast`, `extraBody`, temperature, `autoTune`/batch manual, timeout, `max_tokens`, harga token, `fixRounds`, default proyek baru, ringkasan pemakaian DB/cache + *Kosongkan cache* + *Hapus semua data*) dan **Proyek Aktif** (wrapping & mode piksel fallback font sistem, `<WordWrap>`, batas panjang label, gaya bahasa, catatan karakter, glosarium, daftar aman plugin).
- **Foreground Service (`TranslationService`)**:
  - `foregroundServiceType="dataSync"`, dimulai saat pengguna menekan *Mulai translate* / *Lanjutkan* / *Terjemah ulang sekarang*.
  - Memegang `PARTIAL_WAKE_LOCK` selama job aktif; menampilkan notifikasi persisten (progres teks, batch aktif, tombol *Jeda*).
  - Saat *Jeda*, *Stop*, atau **`onTimeout()` (batas 6 jam/24 jam Android 15)**: memicu `CancelToken`, menunggu batch selesai menulis baris yang sudah sukses ke SQLite, melepas `WakeLock`, menghentikan foreground service dengan status tersimpan, dan (khusus `onTimeout()`) mengirim notifikasi bahwa kuota harian `dataSync` tercapai sehingga pengguna dapat melanjutkan nanti.
  - Tidak ada polling sibuk: Rust mengirim pembaruan via `ProgressListener` yang diteruskan ke `StateFlow` (UI) dan notifikasi (throttle ≤ 1x/detik).
- **Keamanan API Key (`KeyVault`)**:
  - Secara default hanya berada di variabel memori proses (`StateFlow` di `RpgtlApp`).
  - Bila user mengaktifkan *Ingat key*, disimpan terenkripsi dengan master key `AES/GCM/NoPadding` di `AndroidKeyStore` (`SharedPreferences` hanya menyimpan ciphertext + IV Base64).

---

## 8. Strategi Pengujian & Paritas

1. **Golden Fixture Generation (sekali jalan via Node/JS terhadap `app.js`):**
   - Menjalankan skrip kecil yang mengimpor `app.js` dengan `globalThis.__RPGTL_TEST__ = true` untuk mengekspor input/output acuan ke `native/crates/rpgtl-core/tests/fixtures/`:
     - Sampel `.rvdata2` -> Marshal view JSON -> `.rvdata2` (round-trip)
     - Arsip sintetis `RGSSAD\x03` -> read -> rebuild -> verifikasi byte
     - File `Map001.json`, `CommonEvents.json`, `System.json`, database MV/MZ & VX Ace, `js/plugins.js` -> `extractFile`, `scanGaps`, `detectMessagePlugins`
     - Kasus uji `maskText`/`unmaskText`/`codeProblem`/`kwLost`/`fixKana`/`numDiff`/`lenOff`/`foreignWords`/`englishLeft`/`stray`/`langInfo`/`wrapLines`/`splitPages`/`cutRisk`/`diffGuard`/`buildPatch`/`buildBackup`/`restoreBackup`
2. **Rust Unit & Integration Tests (`cargo test`)**:
   - Bisa dijalankan **langsung di perangkat Android ini** (pakai `rustc 1.100.1` lokal) maupun di GitHub Actions.
   - Uji SQLite sementara (in-memory atau temp dir), mock HTTP server (`wiremock` / lokal TCP listener) untuk `llm.rs` & `translate.rs` (retry, `Retry-After`, `finish_reason: length` bisect, reasoning 400 fallback, `glossFix`, `langFix`, cache, cancel/resume), serta uji streaming RGSS3A berukuran besar (mis. >50 MB sintetis) untuk memastikan memori tetap rendah.
3. **Android Build Check (GitHub Actions)**:
   - Workflow `.github/workflows/android-build.yml`:
     1. Install Rust toolchain + target `aarch64-linux-android` + `cargo-ndk` + Android NDK/SDK + JDK 17.
     2. Jalankan `cargo test` (host `x86_64-unknown-linux-gnu`).
     3. Build `librpgtl_core.so` (`cargo ndk -t arm64-v8a -o android/app/src/main/jniLibs build --release`).
     4. Generate binding Kotlin UniFFI dari library hasil build (`uniffi-bindgen generate`) ke `android/app/src/main/java/...` atau source dir Gradle.
     5. Jalankan `./gradlew assembleDebug` (serta opsi `workflow_dispatch` untuk `armeabi-v7a` dan release signing via GitHub Secrets).
     6. Upload artifact APK.

---

## 9. Hal yang Diserahkan kepada Builder (Implementer)

Detail minor berikut bebas diputuskan saat perencanaan/implementasi tanpa mengubah arah desain:
- Nama package Android (usulan default: `id.rpgtl.app`) dan nama tampilan/ikon vektor adaptif berbasis ikon `RT` dari `manifest.json`.
- Versi tepat crate Rust (`uniffi`, `rusqlite`, `reqwest`, `rustls`, `zip`, `serde_json`, `regex`, `tokio`, `sha2`, `base64`, `encoding_rs`) dan versi Gradle/AGP/Compose BOM terbaru yang stabil & kompatibel satu sama lain.
- Pemilihan skema UniFFI: *proc-macro* (`#[uniffi::export]`) dibanding file `.udl` terpisah (proc-macro disarankan agar satu sumber kebenaran).
- Implementasi cache GitHub Actions (`Swatinem/rust-cache`, `gradle/actions/setup-gradle`) dan apakah release APK disign via keystore secrets atau debug APK dulu di push biasa.
- Detail token warna/tipografi Material 3 yang diselaraskan dengan `app.css` (mode terang & gelap otomatis).
