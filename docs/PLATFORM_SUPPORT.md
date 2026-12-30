# Platform Support & Toolchain Matrix

## Verified Host Environment (Observed 2026-12-24)

### Windows 11 Desktop
- **Rust:** `rustc 1.100.0` / `cargo 1.100.0`
- **Required Desktop Toolchain:** `stable-x86_64-pc-windows-msvc` (target `x86_64-pc-windows-msvc`)
- **Build Tools:** Visual Studio 2022 Build Tools + Windows SDK `10.0.26100.0`
- **Renderer:** Slint 1.19.1 Skia Direct3D 12 (with `--software` / `--low-ram` CPU fallback)
- **Data Directory:** `%LOCALAPPDATA%\Audionia\audionia.db` (override via `AUDIONIA_DATA_DIR`)

### Android Toolchain (Verified Real Build 2026-12-24)
- **Android SDK:** `%LOCALAPPDATA%\Android\Sdk` (`platforms/android-34`, `build-tools/34.0.0`)
- **Android NDK:** `26.3.11579264`
- **JDK 17:** `%USERPROFILE%\tools\jdk-17.0.20.1+1` (auto-discovered by `apps/audionia-android/scripts/android-env.ps1`)
- **Gradle:** `%USERPROFILE%\tools\gradle-8.9`
- **Rust Target:** `aarch64-linux-android` via `cargo-ndk`
- **Built Artifacts:**
  - `apps/audionia-android/app/src/main/jniLibs/arm64-v8a/libaudionia_android.so` (`18,629,712` bytes)
  - `apps/audionia-android/app/build/outputs/apk/debug/app-debug.apk` (`9,498,076` bytes)

## Platform Support Status (Honest Matrix)

| Capability | Windows 11 | Android |
|---|---|---|
| Core domain, DB, sync math, services | Verified (54/54 tests) | Host unit tests (3/3) + `arm64-v8a` `.so` compiled |
| App shell compiles & packages | Verified (build + `--smoke-test`) | Verified (`app-debug.apk` built; device runtime QA pending) |
| Native folder / SAF picker | Verified (`folder_picker.rs`) | Implemented (`AudioniaActivity.kt` / `SafLibraryScanner.kt`) |
| Ebook reading (EPUB/FB2/PDF/TXT) | Live wired in desktop UI | Rust core linked; full mobile UI wiring pending |
| Audiobook playback & background service | Live wired (`AudiobookPlayer` + `rodio`) | `AudioniaAudioService.kt` implemented (`MediaSession`, `AudioFocus`, `PlaybackParams`); runtime QA pending |
| Offline speech recognition & alignment | Deterministic tests complete; live `whisper.cpp` pending | Pending Stage 6/9 |
