# `native/android` — RPGM+ Native Android

Aplikasi Android native **RPGM+** berbasis **Kotlin + Jetpack Compose (Material 3)** sebagai UI tipis di atas mesin Rust **`rpgtl-core`** melalui **UniFFI 0.28**.

## Arsitektur

- `id.rpgtl.app` (`minSdk = 26`, `targetSdk = 35`, `compileSdk = 35`).
- ABI default: `arm64-v8a` (opsional `armeabi-v7a` via `-PextraAbis=armeabi-v7a`).
- **Seluruh logika domain** (ZIP, `Game.rgss3a`, Ruby Marshal 4.8, ekstraksi, masking, validasi, `diff_guard`, SQLite WAL, `rpgtl-backup` v1, dan HTTP LLM `rustls-tls`) hidup di `native/crates/rpgtl-core`.
- **Kotlin** hanya menangani integrasi platform Android:
  - SAF streaming (`ParcelFileDescriptor.detachFd()` untuk URI seekable, temp file otomatis untuk URI non-seekable).
  - Penyimpanan API key opsional dengan `AndroidKeyStore` (`AES/GCM/NoPadding`).
  - `TranslationService` (`foregroundServiceType="dataSync"`) dengan `PARTIAL_WAKE_LOCK` dan penanganan `onTimeout()` Android 15.
  - `AndroidTextMeasurer` (`Paint.measureText` + memo cache LRU 4.000 entri).
  - 5 tab Compose (`Proyek`, `Translate`, `Review`, `Ekspor`, `Pengaturan`) + layar penuh `FocusReview`.

## Build & Pengujian (GitHub Actions CI)

Perangkat pengembangan lokal (`aarch64` Android) tidak memasang JDK/Gradle/Android SDK. Kompilasi Kotlin, unit test JVM (`gradle testDebugUnitTest`), dan perakitan APK (`gradle assembleDebug` / `assembleRelease`) dijalankan di **GitHub Actions** (`.github/workflows/android-build.yml`, `ubuntu-latest`, JDK 17, Gradle 8.12, NDK `27.2.12479018`).

Alur build di CI:
1. `cargo test --manifest-path native/Cargo.toml`
2. Dari direktori `native/`: `cargo ndk -t arm64-v8a -o ./android/app/src/main/jniLibs build -p rpgtl-core --release`
3. `cargo build --manifest-path native/Cargo.toml -p rpgtl-core --lib --bin uniffi-bindgen --features bindgen`
4. Dari direktori `native/`: `./target/debug/uniffi-bindgen generate --library ./target/debug/librpgtl_core.so --language kotlin --out-dir ./android/app/build/generated/uniffi/kotlin`
5. Dari direktori `native/android/`: `gradle testDebugUnitTest assembleDebug`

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
