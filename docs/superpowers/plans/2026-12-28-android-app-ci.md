# Android App (Kotlin + Jetpack Compose) & GitHub Actions CI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the thin native Android app (`native/android/`, Kotlin + Jetpack Compose) wired to Plan 1's `rpgtl-core` UniFFI engine—with SAF streaming I/O, Android Keystore API key vault, Android 14/15 `dataSync` Foreground Service (`onTimeout()`-safe), and 5 Compose screens—plus the GitHub Actions workflow (`.github/workflows/android-build.yml`) that compiles the Rust `.so`, generates UniFFI Kotlin bindings, and builds the APK.

**Architecture:** Kotlin owns strictly Android platform integration and Compose UI (`StateFlow` MVVM): `RpgtlApp` instantiates one `RpgtlEngine` backed by internal SQLite (`filesDir/rpgtl.db`) and `cacheDir`. Heavy I/O passes detached Unix file descriptors from SAF (`ParcelFileDescriptor.detachFd()`) straight into Rust (falling back to a temp copy only for non-seekable URIs). Active translation runs inside `TranslationService` (`foregroundServiceType="dataSync"`) so jobs survive screen-off and activity recreation.

**Tech Stack:** Kotlin 2.x, Android Gradle Plugin 8.x, Jetpack Compose + Material 3 BOM, Navigation Compose, Coroutines/StateFlow, JNA (required by UniFFI Kotlin bindings), `AndroidKeyStore` (`AES/GCM/NoPadding`), GitHub Actions (`ubuntu-latest`, `cargo-ndk`, JDK 17).

**Spec:** `docs/superpowers/specs/2026-12-28-native-kotlin-rust-design.md`  
**Prerequisite Plan:** `docs/superpowers/plans/2026-12-28-rpgtl-core-rust.md` (must be completed first; provides `RpgtlEngine` UniFFI contract).

## Global Constraints

- `minSdk = 26` (Android 8.0), `targetSdk = 35`, default ABI `arm64-v8a` (optional `armeabi-v7a` via CI `workflow_dispatch` input), package `id.rpgtl.app`.
- No JDK/Gradle/Android SDK is installed on the local `aarch64` Android dev device; all Kotlin compilation, JVM unit tests (`./gradlew testDebugUnitTest`), and APK builds (`./gradlew assembleDebug`) are executed and verified in **GitHub Actions** (`ubuntu-latest`).
- Zero business logic duplication in Kotlin: no regex escape masking, Marshal parsing, language heuristics, or SQLite queries in Kotlin—every domain operation delegates to `RpgtlEngine`.
- `api_key` stays in process memory (`StateFlow`) unless the user enables *Ingat key di perangkat ini*, in which case `KeyVault` encrypts it with `AndroidKeyStore` AES-GCM; never pass `api_key` into `PrefsStore`, `Log.*`, or crash messages.
- `TranslationService` MUST declare `android:foregroundServiceType="dataSync"`, hold `PARTIAL_WAKE_LOCK` only while actively translating, throttle notification updates to `<= 1/sec`, and handle Android 15 `onTimeout(startId, fgsType)` by cancelling `TranslationHandle`, waiting for SQLite flush, releasing wake lock, posting a quota-reached notification, and calling `stopSelf()`.
- Keep all root web PWA files untouched; maintain `native/android/README.md`.

## Review Focus

1. **Non-seekable SAF URI (cloud provider / Downloads pipe FD)** → `SafHelper` probes seekability (`Os.lseek(fd, 0, SEEK_CUR)`), streams non-seekable input into a temp file in `cacheDir`, passes the path to Rust, and always deletes temp files in `finally` (pinned in Task 2).
2. **Android 15 `dataSync` 6-hour/24-hour timeout (`onTimeout`) and screen rotation / Activity destruction mid-translation** → `TranslationService` cancels `TranslationHandle`, waits for SQLite flush, releases `PARTIAL_WAKE_LOCK`, posts a resume-later notification, and re-created `ViewModel` re-attaches to `TranslationService` `StateFlow` without restarting or duplicating jobs (pinned in Task 3).
3. **Android 13+ `POST_NOTIFICATIONS` denied or `AndroidKeyStore` key invalidated after lockscreen reset** → `TranslationService` catches `SecurityException` on optional user notifications without crashing foreground translation; `KeyVault` catches `GeneralSecurityException`, clears unreadable ciphertext, and falls back to empty key with an inline UI warning (pinned in Tasks 2, 3).
4. **Switching or deleting an actively translating project, or editing per-project vs global settings** → `ProyekScreen` disables delete/switch on the active translating project while running (prompting pause first), and `PengaturanScreen` clearly splits **Global** vs **Proyek Aktif** persistence (pinned in Task 4).
5. **Accidental mass retranslate / reset categories / backup overwrite, or invalid regex in Review search** → enforces a 5-second two-tap confirmation state machine and surfaces `RpgtlException.InvalidRegex` inline without resetting current filters (pinned in Tasks 4, 5).

---

## File Map

| File | Responsibility |
| --- | --- |
| `native/android/README.md` | Android module architecture, UniFFI binding flow, and CI build instructions |
| `native/android/settings.gradle.kts`, `build.gradle.kts`, `gradle.properties` | Root Gradle configuration (Gradle 8.12 provisioned by CI `setup-gradle`) |
| `native/android/app/build.gradle.kts` | App module config (`id.rpgtl.app`, `minSdk=26`, `targetSdk=35`, Compose BOM, JNA, JUnit/Coroutines tests, UniFFI generated source dir) |
| `native/android/app/src/main/AndroidManifest.xml` | Permissions (`INTERNET`, `WAKE_LOCK`, `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC`, `POST_NOTIFICATIONS`), `TranslationService` (`dataSync`), `FileProvider` |
| `native/android/app/src/main/res/xml/file_paths.xml` | `FileProvider` cache-export path config |
| `native/android/app/src/main/res/drawable/ic_launcher_foreground.xml` (+ adaptive icon) | Vector `RT` app icon matching web `manifest.json` (`#3b5bdb`) |
| `native/android/app/src/main/kotlin/id/rpgtl/app/RpgtlApp.kt` | Singleton `RpgtlEngine`, `KeyVault`, `PrefsStore`, `AndroidTextMeasurer`, notification channel init, in-memory `apiKey` `StateFlow` |
| `native/android/app/src/main/kotlin/id/rpgtl/app/MainActivity.kt` | Single-activity Compose host, runtime `POST_NOTIFICATIONS` request helper, edge-to-edge layout |
| `native/android/app/src/main/kotlin/id/rpgtl/app/data/KeyVault.kt` | `AndroidKeyStore` AES-GCM encrypt/decrypt wrapper with `GeneralSecurityException` recovery |
| `native/android/app/src/main/kotlin/id/rpgtl/app/data/PrefsStore.kt` | Non-secret UI prefs + backup reminder tracker (`lastBackupAt`, `lastBackupDone`, `snoozedUntil`) |
| `native/android/app/src/main/kotlin/id/rpgtl/app/data/SafHelper.kt` | SAF folder traversal (`DocumentsContract`), seekable FD detach vs non-seekable temp copy, `ACTION_CREATE_DOCUMENT` export copy & temp cleanup |
| `native/android/app/src/main/kotlin/id/rpgtl/app/service/AndroidTextMeasurer.kt` | UniFFI `TextMeasurer` implementation backed by `android.graphics.Paint.measureText` + LRU memo cache |
| `native/android/app/src/main/kotlin/id/rpgtl/app/service/TranslationService.kt` | Foreground `dataSync` service, `PARTIAL_WAKE_LOCK`, `TranslationCoordinator` `StateFlow`, `onTimeout()` graceful pause & flush |
| `native/android/app/src/main/kotlin/id/rpgtl/app/ui/theme/Theme.kt` | Material 3 light/dark theme aligned with `app.css` colors & status border tokens |
| `native/android/app/src/main/kotlin/id/rpgtl/app/ui/common/TwoTapConfirm.kt` | Reusable 5-second two-tap confirmation controller & composable button |
| `native/android/app/src/main/kotlin/id/rpgtl/app/ui/navigation/AppNav.kt` | Bottom bar (Proyek, Translate, Review, Ekspor, Pengaturan) + full-screen Focus Review route |
| `native/android/app/src/main/kotlin/id/rpgtl/app/ui/proyek/ProyekScreen.kt` | Project list/switcher, SAF import (folder/zip/`Game.rgss3a`), diagnostics, backup/restore v1 |
| `native/android/app/src/main/kotlin/id/rpgtl/app/ui/translate/TranslateScreen.kt` | Target lang, categories, cost estimate, backup reminder, live job status, *Periksa hasil*, *Kembalikan ke teks asli* |
| `native/android/app/src/main/kotlin/id/rpgtl/app/ui/review/ReviewScreen.kt` | Category summary, search (loose/exact/regex), filter sheet, paginated 50-item cards, bulk replace, mass actions |
| `native/android/app/src/main/kotlin/id/rpgtl/app/ui/review/FocusReviewScreen.kt` | Single-entry full-screen editor (3-line context, glossary, similar + *Pakai*, flags, apply-same, auto-save nav) |
| `native/android/app/src/main/kotlin/id/rpgtl/app/ui/ekspor/EksporScreen.kt` | Patch `.zip` export, VX Ace `Game.rgss3a` rebuild, `patch-report.txt` viewer, SAF save & share |
| `native/android/app/src/main/kotlin/id/rpgtl/app/ui/pengaturan/PengaturanScreen.kt` | Global settings vs Active Project settings, test connection, DB/cache stats & clear actions |
| `.github/workflows/android-build.yml` | CI pipeline: `cargo test`, `cargo-ndk` build `.so`, `uniffi-bindgen` Kotlin, `gradle testDebugUnitTest assembleDebug`, artifact upload |

---

### Task 1: Gradle/Android Scaffold, Manifest, Adaptive Icon, Theme & `RpgtlApp`

**Files:**
- Create: `native/android/README.md`
- Create: `native/android/settings.gradle.kts`, `native/android/build.gradle.kts`, `native/android/gradle.properties`
- Create: `native/android/app/build.gradle.kts`
- Create: `native/android/app/src/main/AndroidManifest.xml`
- Create: `native/android/app/src/main/res/xml/file_paths.xml`
- Create: `native/android/app/src/main/res/values/strings.xml`
- Create: `native/android/app/src/main/res/drawable/ic_launcher_foreground.xml`, `mipmap-anydpi-v26/ic_launcher.xml`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/RpgtlApp.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/theme/Theme.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/MainActivity.kt`

**Interfaces:**
- Consumes: Plan 1 UniFFI generated package `uniffi.rpgtl_core` (`RpgtlEngine(dbPath, cacheDir)`)
- Produces: Buildable Gradle Android application shell (`id.rpgtl.app`, `minSdk = 26`, `targetSdk = 35`), `RpgtlApp.engine`, `RpgtlApp.apiKeyFlow`, `RpgtlTheme` with status colors (`DoneGreen`, `EditedBlue`, `ErrorRed`, `SkippedGray`)

- [ ] **Step 1: Scaffold Gradle project, manifest, resources, and `README.md`**

Configure `app/build.gradle.kts` with:
- `applicationId = "id.rpgtl.app"`, `minSdk = 26`, `targetSdk = 35`, `compileSdk = 35`
- `ndk { abiFilters += listOf("arm64-v8a") }` (overridable via `-PextraAbis=armeabi-v7a`)
- `sourceSets["main"].java.srcDir("build/generated/uniffi/kotlin")` (or `src/main/uniffi-gen` populated by CI)
- Dependencies: Compose BOM, Material 3, Material Icons Extended, Navigation Compose, Lifecycle ViewModel Compose, `androidx.documentfile:documentfile`, `net.java.dev.jna:jna:<ver>@aar`, `junit` + `kotlinx-coroutines-test` for `testImplementation`.
Configure `AndroidManifest.xml` with permissions (`INTERNET`, `WAKE_LOCK`, `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC`, `POST_NOTIFICATIONS`), `TranslationService` (`android:foregroundServiceType="dataSync"`, `android:exported="false"`), and `FileProvider` (`${applicationId}.fileprovider`).

- [ ] **Step 2: Implement `RpgtlApp.kt`, `Theme.kt`, and stub `MainActivity.kt`**

`RpgtlApp.onCreate()` creates notification channels (`translation_progress` low importance, `translation_alerts` default importance), initializes `RpgtlEngine(File(filesDir, "rpgtl.db").absolutePath, File(cacheDir, "rpgtl-work").absolutePath)`, loads persisted key via `KeyVault` only if `PrefsStore.rememberKey` is true, and exposes `apiKeyFlow: MutableStateFlow<String>`.  
`Theme.kt` mirrors `app.css` (`#3b5bdb` primary, `#f6f6f8` light surface, dark mode auto via `isSystemInDarkTheme()`, plus semantic card edge colors for `done`, `edited`, `error`, `skipped`).

- [ ] **Step 3: Structural verification (local)**

Run: `ls -la native/android/app/src/main/AndroidManifest.xml native/android/app/build.gradle.kts native/android/app/src/main/kotlin/id/rpgtl/app/RpgtlApp.kt`  
Expected: All scaffold files present; `grep -q 'foregroundServiceType="dataSync"' native/android/app/src/main/AndroidManifest.xml` exits 0.

- [ ] **Step 4: Commit**

```bash
git add native/android/
git commit -m "chore(android): scaffold Compose app module, manifest, theme, and RpgtlApp"
```

---

### Task 2: Platform Bridges — `KeyVault`, `PrefsStore`, `SafHelper` & `AndroidTextMeasurer`

**Files:**
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/data/KeyVault.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/data/PrefsStore.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/data/SafHelper.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/service/AndroidTextMeasurer.kt`
- Test: `native/android/app/src/test/kotlin/id/rpgtl/app/data/PlatformBridgesTest.kt`

**Interfaces:**
- Consumes: Plan 1 UniFFI `TextMeasurer`, `ImportSessionHandle`, `RpgtlEngine`
- Produces:
  - `KeyVault`: `load(): KeyLoadResult` (`Ok(key)` | `Empty` | `KeyInvalidated`), `save(apiKey: String)`, `clear()` (AES-GCM via `AndroidKeyStore` alias `"rpgtl_api_key_v1"`)
  - `PrefsStore`: `rememberKey: Boolean`, `shouldRemindBackup(projectId: String, doneCount: Int, nowMs: Long): Boolean`, `recordBackup(projectId: String, doneCount: Int, nowMs: Long)`, `snoozeBackupReminder(projectId: String, nowMs: Long)` (matches `README.md` rule: never backed up, OR >= 3 days with >= 50 done delta, OR >= 1000 done delta; snooze 24h)
  - `SafHelper`: `openSeekableOrStage(uri: Uri): StagedInput` (`Fd(fd: Int)` | `TempFile(file: File)` + `close()` cleanup), `importFolderToSession(treeUri: Uri, session: ImportSessionHandle, onProgress)`, `copyTempFileToUri(src: File, dstUri: Uri)` (always deletes `src` in `finally`)
  - `AndroidTextMeasurer`: implements UniFFI `TextMeasurer.measurePx(text: String, font: String, size: Float): Float` using `Paint().measureText` with 4,000-entry bounded memo cache per `(font, size)`

- [ ] **Step 1: Write unit tests in `PlatformBridgesTest.kt`**

Test pure logic without Android runtime dependencies:
- **Review Focus #1**: `SafInputSelector` chooses `Fd` when `isSeekable` probe succeeds and falls back to `TempFile` (with guaranteed `cleanup()` even when consumer throws) when probe throws `ErrnoException(ESPIPE)`.
- **Review Focus #3**: `KeyVaultCrypto` round-trips encrypt/decrypt using an injected `CipherProvider`, and returns `KeyLoadResult.KeyInvalidated` while wiping stored prefs when decryption throws `GeneralSecurityException`.
- `PrefsStore` backup reminder logic: fires when never backed up (`done > 0`), after 3 days with `+50` done, after `+1000` done regardless of time, suppresses for 24h after `snoozeBackupReminder`.

- [ ] **Step 2: Implement `KeyVault.kt`, `PrefsStore.kt`, `SafHelper.kt`, and `AndroidTextMeasurer.kt`**

- `SafHelper.openSeekableOrStage`: opens `contentResolver.openFileDescriptor(uri, "r")`; probes `Os.lseek(pfd.fileDescriptor, 0, OsConstants.SEEK_CUR)` — if seekable, returns `StagedInput.Fd(pfd.detachFd())`; if `ESPIPE` / non-seekable, streams into `File(cacheDir, "saf-in-${UUID}.tmp")` and closes `pfd`.
- `SafHelper.importFolderToSession`: recursively enumerates `DocumentsContract.buildChildDocumentsUriUsingTree`, matches `data/*.json`, `Data/*.rvdata2`, and `js/plugins.js` (relative path preserved), streams each file into `session.addFileFd` or `session.addFileBytes`.
- `AndroidTextMeasurer`: maps requested font family via `Typeface.create(fontName, Typeface.NORMAL)` (system fallback approximation per Spec §2/§6.4), sets `paint.textSize = size`, returns `paint.measureText(text)`.

- [ ] **Step 3: Verify file syntax & references (compiled & executed in Task 6 CI)**

Run: `grep -nE "detachFd|ESPIPE|GeneralSecurityException|measureText" native/android/app/src/main/kotlin/id/rpgtl/app/data/SafHelper.kt native/android/app/src/main/kotlin/id/rpgtl/app/data/KeyVault.kt native/android/app/src/main/kotlin/id/rpgtl/app/service/AndroidTextMeasurer.kt`  
Expected: All four critical paths present.

- [ ] **Step 4: Commit**

```bash
git add native/android/app/src/
git commit -m "feat(android): implement KeyVault, PrefsStore, SAF streaming helper, and TextMeasurer"
```

---

### Task 3: `TranslationService` (`dataSync` Foreground Service + `WakeLock` + Android 15 `onTimeout`)

**Files:**
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/service/TranslationCoordinator.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/service/TranslationService.kt`
- Test: `native/android/app/src/test/kotlin/id/rpgtl/app/service/TranslationCoordinatorTest.kt`

**Interfaces:**
- Consumes: Plan 1 UniFFI `RpgtlEngine.startTranslation`, `RpgtlEngine.startTranslationFiltered`, `TranslationHandle`, `ProgressListener`, `AndroidTextMeasurer`
- Produces:
  - `JobUiState` (`Idle`, `Running(projectId, done, total, activeBatches, elapsedSec, etaSec, tokensIn, tokensOut, phase, waitMsg)`, `Pausing(projectId)`, `Finished(projectId, summary)`, `QuotaPaused(projectId, summary)`, `Failed(projectId, message, fatal)`)
  - `TranslationCoordinator` (singleton held in `RpgtlApp`, owns `StateFlow<JobUiState>` + current `TranslationHandle` so ViewModels survive rotation/recreation without re-launching)
  - `TranslationService`: `startJob(context, request)`, `pauseJob(context)`, `onTimeout(startId, fgsType)`

- [ ] **Step 1: Write unit tests in `TranslationCoordinatorTest.kt`**

Using a fake `JobLauncher` + fake `TranslationHandle`:
- **Review Focus #2**:
  - Starting a second job while `Running` is rejected/ignored (no duplicate runs).
  - Triggering `handleAndroid15Timeout()` calls `handle.pause()`, awaits completion (`awaitFinish()`), transitions `StateFlow` to `QuotaPaused`, releases wake lock callback, and invokes `postQuotaNotification()`.
  - Triggering `pause()` cancels cleanly and transitions to `Finished(stopped = true)`.
- **Review Focus #3**: notification updater wraps `NotificationManagerCompat.notify` so a `SecurityException` (when `POST_NOTIFICATIONS` is denied) never aborts the running job.
- Progress callback throttler caps notification updates to `<= 1` per `1000ms` while still updating `StateFlow` smoothly.

- [ ] **Step 2: Implement `TranslationCoordinator.kt` and `TranslationService.kt`**

- `TranslationService` acquires `PowerManager.PARTIAL_WAKE_LOCK` (`"rpgtl:translate"`, released strictly in `finally`), calls `startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)` on API 34+, registers a notification `PendingIntent` action for *Jeda*, overrides `onTimeout(startId: Int, fgsType: Int)` (API 35+) to run `coordinator.handleAndroid15Timeout()` and immediately `stopForeground(STOP_FOREGROUND_REMOVE)` + `stopSelf()`.
- `onTaskRemoved` does **not** kill the active translation; it continues running in foreground until complete, paused, or `onTimeout`.

- [ ] **Step 3: Verify service declarations match manifest**

Run: `grep -nE "FOREGROUND_SERVICE_TYPE_DATA_SYNC|onTimeout|PARTIAL_WAKE_LOCK" native/android/app/src/main/kotlin/id/rpgtl/app/service/TranslationService.kt`  
Expected: All three hooks implemented.

- [ ] **Step 4: Commit**

```bash
git add native/android/app/src/
git commit -m "feat(android): add dataSync TranslationService with WakeLock and Android 15 onTimeout"
```

---

### Task 4: Compose Screens — `Proyek`, `Translate`, `Ekspor`, `Pengaturan` & Shared Two-Tap Confirm

**Files:**
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/common/TwoTapConfirm.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/proyek/ProyekViewModel.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/proyek/ProyekScreen.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/translate/TranslateViewModel.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/translate/TranslateScreen.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/ekspor/EksporViewModel.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/ekspor/EksporScreen.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/pengaturan/PengaturanViewModel.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/pengaturan/PengaturanScreen.kt`
- Test: `native/android/app/src/test/kotlin/id/rpgtl/app/ui/TwoTapConfirmTest.kt`

**Interfaces:**
- Consumes: `RpgtlEngine`, `SafHelper`, `KeyVault`, `PrefsStore`, `TranslationCoordinator`
- Produces: 4 complete Material 3 Compose screens + ViewModels + `TwoTapConfirmController` (5-second arm/disarm window)

- [ ] **Step 1: Write unit test in `TwoTapConfirmTest.kt`**

**Review Focus #5**: verify first tap arms confirmation (`armed == true`), second tap within 5s executes action and disarms, timeout after 5s auto-disarms without executing, and changing key resets arm state.

- [ ] **Step 2: Implement `TwoTapConfirm.kt` and `ProyekScreen` + `ProyekViewModel`**

- Project list/switcher showing engine badge (`MV`/`MZ`/`VX Ace`), done/total progress, last updated; **Review Focus #4**: disables switching/deleting the project currently running in `TranslationCoordinator` with tooltip *"Jeda terjemahan dulu"*.
- SAF import buttons: **Folder data/Data**, **File ZIP game**, **Arsip `Game.rgss3a`** with source language selector (`auto`, `ja`, `en`, `all`) and live `ImportProgressListener` progress bar.
- Import diagnostics card (`engine`, `counts`, `gaps`, `scriptsDiag`, `msgPlugins`, `broken`, `paramNote`, `keySkipped`).
- Backup & restore (`rpgtl-backup` v1): **Buat cadangan** (`ACTION_CREATE_DOCUMENT`, updates `PrefsStore.recordBackup`), **Pulihkan cadangan** (`previewRestore` → if `alreadyExists`, dialog comparing backup vs existing counts before calling `restoreBackup(overwrite = true)`; surfaces `UnsupportedBackup` cleanly for `langFile: true`).

- [ ] **Step 3: Implement `TranslateScreen` + `TranslateViewModel`**

- Target language selector (`id` / `en`, persisted via `engine.setProjectTarget`), category checkboxes with *Pilih semua* / *Kosongkan*, live `estimateCost` card, backup reminder card (from `PrefsStore.shouldRemindBackup` with *Tunda 1 hari* button).
- **Periksa hasil** button (`engine.scanDoneEntries`) showing marked-error count; **Kembalikan ke teks asli** button guarded by `TwoTapConfirmButton` (`engine.resetCategories`).
- Bottom action bar: *Mulai* / *Lanjutkan* (starts `TranslationService`) and *Jeda*, live status block (done/total, %, elapsed, 5-min ETA, active batches list, tokens in/out, thinking-model warning, `QuotaPaused` banner).

- [ ] **Step 4: Implement `EksporScreen` + `EksporViewModel`**

- **Buat patch (.zip)**: runs `engine.exportPatchZip` on `Dispatchers.IO`, displays `patch-report.txt` & any `diff_guard` problems/warnings (never offers download if `!ok`), buttons **Simpan ke perangkat** (`SafHelper.copyTempFileToUri`) and **Bagikan** (`FileProvider`).
- For VX Ace projects: card **Bangun ulang `Game.rgss3a`** prompting user to pick original `Game.rgss3a` via SAF, runs `engine.exportRgss3aRebuildFd`/`Path` streaming to temp file, then saves via `ACTION_CREATE_DOCUMENT`.

- [ ] **Step 5: Implement `PengaturanScreen` + `PengaturanViewModel`**

Clean two-section layout (**Global** vs **Proyek Aktif** — **Review Focus #4**):
- **Global**: Base URL, API key (masked input + *Ingat key di perangkat ini* -> `KeyVault`, showing inline warning if `KeyLoadResult.KeyInvalidated`), Model, **Tes koneksi** (`engine.testConnection`), toggle `fast` (OpenRouter), `extraBody`, temperature, `autoTune` + manual `batchSize`/`maxChars`/`concurrency`/`delay`, `timeout`, `maxTokens`, `priceIn`/`priceOut`, `fixRounds` (`0`/`1`/`2`), *Default untuk proyek baru*, storage stats summary (DB size, cache count/bytes) + two-tap **Kosongkan cache** and **Hapus semua data**.
- **Proyek Aktif** (clearly labeled with active project name/ID): `wrapWidth`, `wrapFace`, `wrapRows`, `wrapPx` (with note that Phase 1 uses Android system font approximation), `wrapFont`, `wrapFontSize`, `wrapBox`, `wrapBoxFace`, `msgWrap`, `labelMax`, `style`, `charNotes`, `glossary`, `pluginAllow`.

- [ ] **Step 6: Commit**

```bash
git add native/android/app/src/
git commit -m "feat(android): implement Proyek, Translate, Ekspor, and Pengaturan Compose screens"
```

---

### Task 5: Compose Screens — `ReviewScreen`, `FocusReviewScreen` & App Navigation

**Files:**
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/review/ReviewViewModel.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/review/ReviewScreen.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/review/FocusReviewScreen.kt`
- Create: `native/android/app/src/main/kotlin/id/rpgtl/app/ui/navigation/AppNav.kt`
- Modify: `native/android/app/src/main/kotlin/id/rpgtl/app/MainActivity.kt`

**Interfaces:**
- Consumes: `RpgtlEngine` Review methods (`queryEntries`, `getNeighborEntryId`, `getEntryDetail`, `saveEntryEdit`, `setEntryFlags`, `countSameOriginal`, `applyToSameOriginal`, `bulkReplace`, `retranslateEntry`, `previewFilteredAction`, `markRetranslateFiltered`), `TranslationService.startFilteredJob`, `TwoTapConfirmButton`
- Produces: Complete 5-tab navigation shell + paginated Review + full-screen Focus Review editor wired into `MainActivity`

- [ ] **Step 1: Implement `ReviewViewModel.kt` and `ReviewScreen.kt`**

- Category summary strip with per-category completion % (tapping selects category filter).
- Search input + mode chips (`Longgar`, `Persis`, `Regex`) — **Review Focus #5**: catches `RpgtlException.InvalidRegex` and displays inline error message without wiping the user's filter state.
- Filter bottom sheet: status (`all`, `done`, `edited`, `error`, `pending`, `skipped`, `unchecked`, `check_later`), category, and Phase 1 core issue filters (`Kode berubah`, `Mungkin terpotong`, `Baris panjang`, `Kata asing PT/ES`, `Masih ada Jepang/aksara asing`, `Ada kata Inggris`, `Belum diterjemahkan`).
- Paginated `LazyColumn` (50/page with Prev/Next page bar) where each card renders a colored left edge bar (`done`=green, `edited`=blue, `error`=red, `skipped`=gray), status badge, `baris panjang` badge, tappable `Mungkin terpotong` badge (tooltip showing `cutRisk` reason), and *Buka* / tap-original action to open Focus screen.
- **Ganti kata massal** dialog calling `engine.bulkReplace` (safe on escape codes).
- When any filter/search is active, show **Aksi untuk hasil filter** card backed by `engine.previewFilteredAction` (`total`, `editedCount`, `estTokens`) and two `TwoTapConfirmButton` actions: **Terjemah ulang sekarang** (launches `TranslationService` with active `EntryFilter`) and **Tandai untuk diterjemah ulang** (`engine.markRetranslateFiltered`).

- [ ] **Step 2: Implement `FocusReviewScreen.kt`**

Full-screen editor matching `README.md` §Tampilan Fokus & §Koreksi Cepat:
- Read-only original text, speaker/category/status/error header, warnings (`baris panjang`, `kode berubah`, `mungkin terpotong` tooltip), multiline translation editor.
- **Konteks** collapsible card (up to 3 previous lines in same file), **Bantuan** card (matching glossary terms + similar translated texts with *Pakai* button).
- Checkboxes: **Sudah dicek**, **Cek nanti**, **Jangan diterjemahkan (lewati)**.
- Live **Terapkan ke N teks lain yang aslinya sama persis** button (queried via `countSameOriginal`, two-tap confirmed, warning showing how many manual edits will be overwritten).
- Action buttons: **Simpan**, **Terjemah ulang** (single entry via `engine.retranslateEntry`), **Sebelumnya** / **Berikutnya** / **Error berikutnya** (via `engine.getNeighborEntryId(projectId, activeFilter, currentId, dir, measurer)`), and Back — all auto-saving dirty changes and restoring list scroll/page position on close.

- [ ] **Step 3: Wire `AppNav.kt` and `MainActivity.kt`**

Connect all 5 bottom navigation tabs (`Proyek`, `Translate`, `Review`, `Ekspor`, `Pengaturan`) plus full-screen route `review/focus/{entryId}` in `MainActivity`. Request `POST_NOTIFICATIONS` gracefully on Android 13+ when starting first translation.

- [ ] **Step 4: Commit**

```bash
git add native/android/app/src/
git commit -m "feat(android): implement Review, FocusReview, and 5-tab Compose navigation"
```

---

### Task 6: GitHub Actions CI Workflow (`.github/workflows/android-build.yml`)

**Files:**
- Create: `.github/workflows/android-build.yml`
- Modify: `native/android/README.md`

**Interfaces:**
- Consumes: Plan 1 `native/Cargo.toml` (`rpgtl-core`, `uniffi-bindgen`) + Plan 2 `native/android/`
- Produces: Automated CI pipeline building `arm64-v8a` (and optional `armeabi-v7a`) `.so`, UniFFI Kotlin bindings, unit tests, and debug/release APK artifact

- [ ] **Step 1: Create `.github/workflows/android-build.yml`**

Triggers: `push`, `pull_request` (filtered on `native/**` and `.github/workflows/android-build.yml`), and `workflow_dispatch` with inputs `build_armeabi_v7a: boolean (default false)` and `build_release: boolean (default false)`.

Jobs (`ubuntu-latest`):
1. Checkout repo.
2. Setup Rust (`dtolnay/rust-toolchain@stable` with target `aarch64-linux-android`, plus `armv7-linux-androideabi` when `build_armeabi_v7a == true`) + `Swatinem/rust-cache@v2` (`workspaces: native`).
3. Run host Rust test suite: `cargo test --manifest-path native/Cargo.toml`.
4. Setup Android SDK/NDK (`android-actions/setup-android@v3` + install pinned NDK) and install `cargo-ndk`.
5. Build native `.so` into `native/android/app/src/main/jniLibs/`:
   - `cargo ndk -t arm64-v8a -o native/android/app/src/main/jniLibs build --manifest-path native/Cargo.toml --release` (and `-t armeabi-v7a` if input enabled).
6. Build host cdylib + `uniffi-bindgen` and generate Kotlin bindings into `native/android/app/build/generated/uniffi/kotlin`:
   - `cargo build --manifest-path native/Cargo.toml --lib --bin uniffi-bindgen`
   - `native/target/debug/uniffi-bindgen generate --library native/target/debug/librpgtl_core.so --language kotlin --out-dir native/android/app/build/generated/uniffi/kotlin`
7. Setup JDK 17 (`actions/setup-java@v4`, Temurin) + `gradle/actions/setup-gradle@v4` with explicit `gradle-version: '8.12'` (so CI does not require a binary `gradle-wrapper.jar` generated locally).
8. Run JVM unit tests and build APK in `native/android`:
   - `gradle testDebugUnitTest assembleDebug` (passing `-PextraAbis=armeabi-v7a` when enabled; optional `assembleRelease` if `build_release == true` and signing secrets exist).
9. Upload APK artifact (`actions/upload-artifact@v4`, path `native/android/app/build/outputs/apk/**/*.apk`).

- [ ] **Step 2: Validate workflow YAML syntax locally**

Run: `python3 -c "s=open('.github/workflows/android-build.yml').read(); assert all(k in s for k in ('cargo ndk', 'uniffi-bindgen', 'assembleDebug', 'cargo test', 'gradle-version')); print('workflow OK')"`  
Expected: `workflow OK`.

- [ ] **Step 3: Update `native/android/README.md` with CI workflow and local-vs-CI notes**

Document exact GitHub Secrets needed for optional release signing (`ANDROID_KEYSTORE_B64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`) and how to trigger `workflow_dispatch`.

- [ ] **Step 4: Commit**

```bash
git add .github/workflows/android-build.yml native/android/README.md
git commit -m "ci: add GitHub Actions workflow for Rust UniFFI build and Android APK"
```
