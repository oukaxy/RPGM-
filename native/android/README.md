# `native/android` — RPGM+ Native Android

Aplikasi Android native **RPGM+** berbasis **Kotlin + Jetpack Compose (Material 3)** sebagai UI tipis di atas mesin Rust **`rpgtl-core`** melalui **UniFFI 0.28**.

## Arsitektur

- `id.rpgtl.app` (`minSdk = 26`, `targetSdk = 35`, `compileSdk = 35`).
- ABI default: `arm64-v8a` (opsi `-PextraAbis=armeabi-v7a` mengaktifkan split APK per ABI agar ukuran per file tetap kecil).
- Build `release` mengaktifkan R8 (`isMinifyEnabled = true`), `isShrinkResources = true`, `resourceConfigurations` (`id`, `in`), `buildConfig = false`, dan 7 ikon vector lokal (tanpa `material-icons-extended` / `documentfile`).
- **Seluruh logika domain** (ZIP, `Game.rgss3a`, Ruby Marshal 4.8, ekstraksi, masking, validasi, `diff_guard`, SQLite WAL, `rpgtl-backup` v1, dan HTTP LLM `rustls-tls`) hidup di `native/crates/rpgtl-core`.
- **Kotlin** hanya menangani integrasi platform Android:
  - Inisialisasi engine, Keystore, dan pembersihan file sementara secara asinkron di `Dispatchers.IO` (UI menunggu `isReadyFlow`).
  - SAF streaming (`ParcelFileDescriptor.detachFd()` untuk URI seekable maupun `TempFile`, staging restore 64 KB di `saf-work/`).
  - Penyimpanan API key opsional dengan `AndroidKeyStore` (`AES/GCM/NoPadding`, `SecretKey` di-cache, simpan di-debounce 300ms).
  - `TranslationService` (`foregroundServiceType="dataSync"`) dengan kanal notifikasi lazy, `PendingIntent` di-cache, `PARTIAL_WAKE_LOCK`, dan `onTimeout()` Android 15 asinkron.
  - `AndroidTextMeasurer` (`Paint.measureText` + cache LRU dua tingkat: maks 24 font, 4.000 entri teks).
  - 5 tab Compose (`Proyek`, `Translate`, `Review`, `Ekspor`, `Pengaturan`) + layar penuh `FocusReview` dengan `collectAsStateWithLifecycle()` dan `queryEntriesWithPreview`.

## Build & Pengujian (GitHub Actions CI)

Perangkat pengembangan lokal (`aarch64` Android) tidak memasang JDK/Gradle/Android SDK. Kompilasi Kotlin, unit test JVM (`gradle testDebugUnitTest`), dan perakitan APK (`gradle assembleDebug` / `assembleRelease`) dijalankan di **GitHub Actions** (`.github/workflows/android-build.yml`, `ubuntu-latest`, JDK 17, Gradle 8.12, NDK `27.2.12479018`).

Alur build di CI:
1. Job paralel `rust-tests`: `cargo test --manifest-path native/Cargo.toml`
2. Job paralel `build-android-so`:
   - Prebuilt `cargo-ndk` `v4.1.2` (diunduh dari GitHub Releases resmi + cek SHA-256)
   - Dari direktori `native/`: `cargo ndk -t arm64-v8a -o ./android/app/src/main/jniLibs build -p rpgtl-core --release`
   - `cargo build --manifest-path native/Cargo.toml -p rpgtl-core --lib --bin uniffi-bindgen --features bindgen`
   - Dari direktori `native/`: `./target/debug/uniffi-bindgen generate --library ./target/debug/librpgtl_core.so --language kotlin --out-dir ./android/app/build/generated/uniffi/kotlin` (memakai `.so` debug host karena `.so` rilis di-strip simbolnya)
3. Job `gradle-apk`: menggabungkan `gradle testDebugUnitTest assembleDebug [assembleRelease]` dalam satu pemanggilan.

> Catatan penting: `cargo ndk` dan `uniffi-bindgen generate` memanggil `cargo metadata` secara internal sehingga **wajib** dijalankan dengan `working-directory: native`.

### Menjalankan via `workflow_dispatch`

Di tab **Actions → Build Android Native App → Run workflow**, tersedia dua opsi:
- `build_armeabi_v7a` (default `false`): menambahkan build `armeabi-v7a` (ARM 32-bit) selain `arm64-v8a`.
- `build_release` (default `false`): merakit `assembleRelease`. APK otomatis ditandatangani jika GitHub Secrets rilis dikonfigurasi.

### GitHub Secrets untuk Penandatanganan Rilis

Untuk menghasilkan release APK bertanda tangan, tambahkan Secrets berikut di **Settings → Secrets and variables → Actions**:
- `ANDROID_KEYSTORE_B64`: isi file `.jks`/`.keystore` yang di-encode Base64 satu baris.
- `ANDROID_KEYSTORE_PASSWORD`: password keystore.
- `ANDROID_KEY_ALIAS`: nama alias kunci.
- `ANDROID_KEY_PASSWORD`: password kunci alias.

Hasil APK tersedia sebagai artifact `rpgtl-android-apks`.
