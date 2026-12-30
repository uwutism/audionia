# Android Runtime Test Report (Stage 9 & Stage 11)

- **Date:** 2026-12-24
- **Device:** `320495103225` (`ZTE_Blade_V10_Vita_RU`, `arm64-v8a`, Android 9 / API 28)
- **Package:** `com.audionia.app`
- **Activity:** `com.audionia.app/.AudioniaActivity`
- **Service:** `com.audionia.app/.AudioniaAudioService` (`android:exported="false"`)

## Summary Status Matrix

| Area | Status | Evidence |
| --- | --- | --- |
| Host unit tests (Windows MSVC) | **VERIFIED** | `3 passed; 0 failed` (`cargo test --lib`) |
| NDK `arm64-v8a` release build | **BUILD VERIFIED** | `libaudionia_android.so` (`18,758,328` bytes), `0` undefined `__ndk1` symbols |
| Gradle debug APK assembly | **BUILD VERIFIED** | `app-debug.apk` (`16,833,168` bytes), zero Kotlin deprecation warnings |
| Real device APK installation | **VERIFIED ON REAL DEVICE** | `adb -s 320495103225 install -r` -> `Success` |
| Cold launch & 5s process stability | **VERIFIED ON REAL DEVICE** | `PID=3434`, `Displayed ... +1s84ms`, 0 fatal/JNI/link errors |
| Slint + Skia UI render & theme JNI sync | **VERIFIED ON REAL DEVICE** | `docs/screenshots/android_device_launch.png` (`60,385` bytes), light theme applied from system via `nativeInitEnvironment` |
| `AudioniaAudioService` notification & state persistence | **BUILD VERIFIED** | Compiles cleanly with `Notification.Action.Builder`, `SharedPreferences("audionia_playback_prefs")`, `file://`/`content://` URI & error handling |
| `AudioniaActivity` SAF persistence & Rust->Kotlin JNI methods | **BUILD VERIFIED** | Compiles cleanly with `SharedPreferences("audionia_saf_prefs")`, startup rescan, `requestSafFolderPicker`, `requestSafRescan`, `dispatchAudioCommand` |
| `src/lib.rs` Kotlin->Rust & Rust->Kotlin JNI wiring | **BUILD VERIFIED** | Compiles cleanly with `ndk-context` + `ACTIVITY_PTR` `AtomicPtr` + `slint::invoke_from_event_loop` |
| `AudioniaAudioService` playback via external `adb shell am startservice` | **BLOCKED (By Design)** | Denied by `android:exported="false"` (`uid=2000` -> `uid=10125`); manifest security intentionally preserved |
| Interactive SAF folder picker & media scan on device | **NOT VERIFIED** | Requires manual dialog tap on device or UI automation |
| Listen / Read / Settings tab runtime verification | **NOT VERIFIED** | Only initial Library launch screen was captured |
| Temporary test MP3 cleanup | **VERIFIED ON REAL DEVICE** | `/sdcard/Download/audionia_smoke.mp3` removed (`No such file or directory`) |

## Key Code Changes

- `apps/audionia-android/app/src/main/java/com/audionia/app/AudioniaAudioService.kt`
  - Replaced deprecated `Notification.Builder.addAction(Int, CharSequence, PendingIntent)` with `Notification.Action.Builder` + `Icon.createWithResource`.
  - Persists `uri`, `title`, `author`, `position_ms`, and `speed` in `SharedPreferences("audionia_playback_prefs")` on pause, stop, speed change, completion, and destroy; restores state on `ACTION_PLAY` when no explicit URI is passed.
  - Accepts `file://`, `content://`, and bare filesystem paths cleanly; wraps `MediaPlayer` setup and control calls in error handling and calls `startForeground()` immediately for `ACTION_PLAY` / `ACTION_LOAD_URI` to prevent API 26+ foreground service timeout crashes.
  - Added `ACTION_SEEK` and `ACTION_SEEK_RELATIVE` handling.
- `apps/audionia-android/app/src/main/java/com/audionia/app/AudioniaActivity.kt`
  - Persists SAF tree URIs in `SharedPreferences("audionia_saf_prefs")` and restores + rescans all persisted roots in the background on startup.
  - Added JNI-invoked entrypoints: `requestSafFolderPicker()`, `requestSafRescan()`, `dispatchAudioCommand(command, argLong, argFloat)`.
- `apps/audionia-android/app/src/main/java/com/audionia/app/AudioniaBridge.kt`
  - Added `Log.e` reporting if `System.loadLibrary("audionia_android")` fails.
- `apps/audionia-android/src/lib.rs`
  - Implemented Rust -> Kotlin JNI calls via `ndk-context` + `ACTIVITY_PTR` (`AtomicPtr<c_void>`) with exception checking/clearing.
  - Stored `slint::Weak<MobileApp>` in `UI_WEAK` so Kotlin -> Rust JNI callbacks update `HostState` and live Slint UI properties via `slint::invoke_from_event_loop`.
  - Wired `on_request_add_folder`, `on_request_rescan`, `on_toggle_playback`, `on_seek_relative`, `on_cycle_speed`, and `on_toggle_theme`.
  - Added compatibility shim `_ZNSt6__ndk113__hash_memoryEPKvm` (FNV-1a 64-bit) for prebuilt `libskia.a` (compiled against NDK 27+ libc++) when linked with NDK `26.3.11579264`.

## Critical Real-Device Issue Found & Fixed

On the first real-device launch, the app crashed immediately on `dlopen`:

```text
E/AudioniaBridge( 3169): java.lang.UnsatisfiedLinkError: dlopen failed: cannot locate symbol "_ZNSt6__ndk113__hash_memoryEPKvm" referenced by "/data/app/com.audionia.app-.../lib/arm64/libaudionia_android.so"...
E/AndroidRuntime( 3169): FATAL EXCEPTION: main
```

Inspection with `llvm-nm -D -u` confirmed `_ZNSt6__ndk113__hash_memoryEPKvm` was the **only** undefined `__ndk1` symbol in `libaudionia_android.so`, coming from `skia-bindings`'s prebuilt `libskia.a`. Adding the `#[export_name = "_ZNSt6__ndk113__hash_memoryEPKvm"]` shim in `apps/audionia-android/src/lib.rs` eliminated the symbol completely and allowed clean startup on Android 9.

## Build & Test Commands

### 1. Host unit tests
```powershell
cargo +stable-x86_64-pc-windows-msvc test --manifest-path apps/audionia-android/Cargo.toml --lib
```
- **Exit code:** `0`
- **Result:** `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s`

### 2. NDK `arm64-v8a` release build
```powershell
. "F:\Audionia\apps\audionia-android\scripts\android-env.ps1"
cargo ndk -t arm64-v8a -o apps/audionia-android/app/src/main/jniLibs build --manifest-path apps/audionia-android/Cargo.toml --features android-app --release
```
- **Exit code:** `0`
- **Duration:** `1m 04s`
- **Output:** `F:\Audionia\apps\audionia-android\app\src\main\jniLibs\arm64-v8a\libaudionia_android.so` (`18,758,328` bytes)
- **Undefined `__ndk1` symbols (`llvm-nm -D -u`):** none

### 3. Gradle debug APK
```powershell
. "F:\Audionia\apps\audionia-android\scripts\android-env.ps1"
& "$env:USERPROFILE\tools\gradle-8.9\bin\gradle.bat" -p apps/audionia-android :app:assembleDebug --no-daemon
```
- **Exit code:** `0`
- **Duration:** `9s` (incremental after `.so` update; `32s` full Kotlin compile with zero warnings)
- **Output:** `F:\Audionia\apps\audionia-android\app\build\outputs\apk\debug\app-debug.apk` (`16,833,168` bytes)

### 4. Real device install & launch (`320495103225`)
```powershell
adb -s 320495103225 install -r F:\Audionia\apps\audionia-android\app\build\outputs\apk\debug\app-debug.apk
adb -s 320495103225 shell am force-stop com.audionia.app
adb -s 320495103225 logcat -c
adb -s 320495103225 shell am start -n com.audionia.app/.AudioniaActivity
Start-Sleep -Seconds 5
adb -s 320495103225 shell pidof com.audionia.app
```
- **Install exit code:** `0` (`Performing Streamed Install` -> `Success`)
- **Running PID after 5s:** `3434`
- **Logcat excerpt:**
```text
12-24 15:44:25.958 I/ActivityManager(  746): Start proc 3434:com.audionia.app/u0a125 for activity com.audionia.app/.AudioniaActivity
12-24 15:44:26.545 I/om.audionia.ap( 3434): Rejecting re-init on previously-failed class java.lang.Class<dev.slint.android.SlintAndroidJavaHelper$1>: java.lang.NoClassDefFoundError: Failed resolution of: Landroid/view/WindowInsetsAnimation$Callback;
12-24 15:44:26.956 D/WindowManager(  746): Input focus has changed to Window{1465c0d u0 com.audionia.app/com.audionia.app.AudioniaActivity}
12-24 15:44:27.034 I/ActivityManager(  746): Displayed com.audionia.app/.AudioniaActivity: +1s84ms
```
- No `FATAL EXCEPTION`, `UnsatisfiedLinkError`, `NoSuchMethodError`, `JNI DETECTED ERROR`, `SIGSEGV`, or `SIGABRT`.
- The `WindowInsetsAnimation$Callback` info log is benign on Android 9 (API 28) because that class was introduced in Android 11 (API 30).

### 5. Real device screenshot
```cmd
adb -s 320495103225 exec-out screencap -p > F:\Audionia\docs\screenshots\android_device_launch.png
```
- **File:** `F:\Audionia\docs\screenshots\android_device_launch.png` (`60,385` bytes)
- **Visual observations:**
  - App renders cleanly in Slint/Skia light mode (system theme synced via `nativeInitEnvironment`).
  - **UI defect #1 (system bars):** Top bar (`Audionia` / `Moon` button) overlaps the status bar, and bottom navigation overlaps the Android 9 3-button navigation bar. Needs safe-area / system-bar inset padding.
  - **UI defect #2 (bottom nav spacing):** Bottom navigation labels (`Library`, `Listen`, `Read`, `Settings`) cluster on the left instead of spreading evenly across the viewport width.

### 6. `AudioniaAudioService` ADB smoke test
Generated a 2-second 440 Hz test MP3 (`16,553` bytes) via `ffmpeg`, pushed to `/sdcard/Download/audionia_smoke.mp3` (`PUSH_EXIT=0`), and invoked `ACTION_PLAY`, `ACTION_PAUSE`, and `ACTION_STOP` via ADB:

- `ACTION_PLAY`: `Error: Requires permission not exported from uid 10125` (`PLAY_EXIT=255`)
- `ACTION_PAUSE`: `Error: Requires permission not exported from uid 10125` (`PAUSE_EXIT=255`)
- `ACTION_STOP`: `Error: Requires permission not exported from uid 10125` (`STOP_EXIT=255`)
- `dumpsys activity services com.audionia.app` showed `ServiceRecord{fc2481b u0 com.audionia.app/.AudioniaAudioService}` with `app=null` (not instantiated because shell `uid=2000` is denied access to non-exported services).
- Logcat excerpt:
```text
12-24 15:44:44.356 W/ActivityManager(  746): Permission Denial: Accessing service ComponentInfo{com.audionia.app/com.audionia.app.AudioniaAudioService} from pid=3494, uid=2000 that is not exported from uid 10125
12-24 15:44:46.596 W/ActivityManager(  746): Permission Denial: Accessing service ComponentInfo{com.audionia.app/com.audionia.app.AudioniaAudioService} from pid=3502, uid=2000 that is not exported from uid 10125
12-24 15:44:47.823 W/ActivityManager(  746): Permission Denial: Accessing service ComponentInfo{com.audionia.app/com.audionia.app.AudioniaAudioService} from pid=3509, uid=2000 that is not exported from uid 10125
```
- **Cleanup:** `adb -s 320495103225 shell rm -f /sdcard/Download/audionia_smoke.mp3` verified via `ls -l` -> `No such file or directory`.
- **Recommendation:** Keep `android:exported="false"` in production; verify live `AudioniaAudioService` playback via in-app UI trigger or an `androidTest` instrumentation test running under `com.audionia.app`'s UID.

---

## Stage 12: System-Bar Insets, Bottom Nav Layout & RU/EN Localization

- **Date:** 2026-12-24
- **Device:** `320495103225` (`ZTE_Blade_V10_Vita_RU`, `arm64-v8a`, Android 9 / API 28)

### Fixes & Changes
- **Real-Device Bug #1 (System-bar overlap):**
  - Added `nativeSetWindowInsets(topDp: Float, bottomDp: Float)` in `AudioniaBridge.kt` and Rust JNI export in `apps/audionia-android/src/lib.rs` (with `clamp_inset_dp`).
  - `AudioniaActivity.kt` attaches `window.decorView.setOnApplyWindowInsetsListener` (API 30+ `systemBars()`, API 28-29 `systemWindowInsetTop/Bottom`) and reports immediate `status_bar_height` / `navigation_bar_height` fallback insets in `onCreate` and `onResume`.
  - `apps/audionia-android/ui/mobile_app.slint` adds `top-inset` / `bottom-inset` spacers matching `surface-color` above the header bar and below the bottom navigation bar.
- **Real-Device Bug #2 (Bottom nav clustering):**
  - Replaced the `for` loop in the bottom navigation bar with 4 explicit `Rectangle` tabs (`horizontal-stretch: 1; min-width: 0px; height: 56px;`) inside `HorizontalLayout { width: parent.width; height: 56px; spacing: 0px; }`, with centered active indicator bar and centered elided `Text`.
- **Russian + English Localization:**
  - Added `nativeSetLocale(locale: String)` in `AudioniaBridge.kt` and Rust JNI export in `lib.rs` (with `normalize_locale`).
  - `AudioniaActivity.kt` persists user selection in `SharedPreferences("audionia_ui_prefs")` (`locale`), falling back to `Locale.getDefault().language`, and exposes `saveLocalePreference(locale: String)` for Rust JNI calls.
  - Localized all visible UI strings in `mobile_app.slint` and status messages in `lib.rs` using `is-russian`, added a Language / Язык toggle row in Settings, and replaced the em dash in `lib.rs` with clean punctuation (zero em dashes in UI strings).
  - Kept the `_ZNSt6__ndk113__hash_memoryEPKvm` shim in `apps/audionia-android/src/lib.rs` intact.

### Exact Commands & Results

1. **Host unit tests:**
   ```powershell
   cargo +stable-x86_64-pc-windows-msvc test --manifest-path apps/audionia-android/Cargo.toml --lib
   ```
   - Exit code: `0`
   - Result: `5 passed; 0 failed` (added `normalizes_locale_codes` and `clamps_inset_dp_values`).

2. **NDK `arm64-v8a` release build:**
   ```powershell
   . apps\audionia-android\scripts\android-env.ps1; cargo ndk -t arm64-v8a -o apps/audionia-android/app/src/main/jniLibs build --manifest-path apps/audionia-android/Cargo.toml --features android-app --release
   ```
   - Exit code: `0`, duration: `5.77s`
   - `apps\audionia-android\app\src\main\jniLibs\arm64-v8a\libaudionia_android.so`: `18,773,904` bytes.

3. **Gradle debug APK:**
   ```powershell
   . apps\audionia-android\scripts\android-env.ps1; & "$env:USERPROFILE\tools\gradle-8.9\bin\gradle.bat" -p apps/audionia-android :app:assembleDebug --no-daemon
   ```
   - Exit code: `0`, duration: `8s`
   - `apps\audionia-android\app\build\outputs\apk\debug\app-debug.apk`: `16,843,138` bytes.

4. **Real-device install, launch & logcat (`320495103225`):**
   - `adb -s 320495103225 install -r ...`: `Performing Streamed Install` -> `Success` (exit code `0`)
   - `am start -W -n com.audionia.app/.AudioniaActivity`: `Status: ok`, `ThisTime: 815`, `TotalTime: 815`, `WaitTime: 891`
   - `pidof com.audionia.app` after 2s: `4296`
   - `logcat -d -s AndroidRuntime:E NativeActivity:E AudioniaActivity:E`: zero errors.

5. **Screenshot verification:**
   - File: `docs/screenshots/android_device_stage12.png` (`66,694` bytes, captured via `adb shell screencap -p /sdcard/audionia_s12.png` + `adb pull`)
   - Findings:
     - Top status bar (`15:54`, icons, `100 %`) sits cleanly above the `Audionia` / `Тёмная` header bar (Bug #1 fixed; theme button copy fixed from `Тьма`/`Свет` to `Тёмная`/`Светлая` with `72px` width).
     - Bottom 3-button Android 9 navigation bar sits cleanly below the bottom tab bar (Bug #1 fixed).
     - All 4 bottom nav tabs (`Библиотека`, `Слушать`, `Читать`, `Настройки`) are evenly spaced and centered across the full width, with the active teal indicator centered above `Библиотека` (Bug #2 fixed).
     - Russian locale auto-detected from `ZTE_Blade_V10_Vita_RU` renders crisply in Cyrillic with zero em dashes.
