# Windows Release & Installer Report — Audionia 0.1.0

Date: 2026-12-24  
Host: Windows x86_64 (PowerShell 5.1)  
Scope: `packaging/windows/**`, `dist/**`, `docs/WINDOWS_INSTALLER_REPORT.md` (no changes to `crates/**`, `apps/**`, or `F:\Harmonia`).

## Verification Summary

| Component | Status | Notes |
| --- | --- | --- |
| Release binary (`audionia-desktop.exe`) | **BUILD VERIFIED** | Built with `cargo +stable-x86_64-pc-windows-msvc build --release -p audionia-desktop` (`opt-level=3`, `lto=true`, `codegen-units=1`, `strip=true`), exit code `0`, 6m 20s |
| Multi-size icon (`packaging/windows/audionia.ico`) | **BUILD VERIFIED** | 16/32/48/256 PNG-in-ICO warm bronze/cream open-book mark generated via `System.Drawing` (`reserved=0, type=1, count=4`, 13,590 bytes) |
| Staged distribution (`dist/Audionia-0.1.0-win64/`) | **BUILD VERIFIED** | Contains binary, icon, PowerShell installer/uninstaller, `LICENSE`, `README.md` |
| Portable archive (`dist/Audionia-0.1.0-win64-portable.zip`) | **BUILD VERIFIED** | Created via `Compress-Archive -CompressionLevel Optimal`, 15,208,653 bytes |
| SHA-256 manifest (`dist/SHA256SUMS.txt`) | **BUILD VERIFIED** | Checksums recorded for binary, icon, and portable zip |
| PowerShell installer & uninstaller lifecycle | **TESTED** | Verified isolated clean install → smoke test → sentinel creation → upgrade reinstall → smoke test → uninstall (`ALL_CHECKS=PASS`) |
| Inno Setup script (`packaging/windows/audionia.iss`) | **NOT VERIFIED** | Script authored and ready, but `iscc` (Inno Setup 6) is **not installed** on this machine; `Audionia-0.1.0-win64-setup.exe` was **NOT built** |

## Environment & Tooling Check

| Tool | Location / Result |
| --- | --- |
| `cargo` | `C:\Users\alex-\.cargo\bin\cargo.exe` |
| `rustc` | `C:\Users\alex-\.cargo\bin\rustc.exe` |
| `rustup` | `C:\Users\alex-\.cargo\bin\rustup.exe` |
| Release toolchain | `stable-x86_64-pc-windows-msvc` |
| `iscc` (Inno Setup 6) | **NOT FOUND** on `PATH` or in `C:\Program Files (x86)\Inno Setup 6\`, `C:\Program Files\Inno Setup 6\`, `%LOCALAPPDATA%\Programs\Inno Setup 6\` |
| `python` | `C:\Users\alex-\AppData\Local\Programs\Python\Python313\python.exe` (not needed; icon generated with PowerShell `System.Drawing`) |

## Packaging Pipeline Files

- [`packaging/windows/audionia.iss`](file:///F:/Audionia/packaging/windows/audionia.iss) — Inno Setup 6 script (`AppId=com.audionia.app`, `AppName=Audionia`, `AppVersion=0.1.0`, Start Menu shortcut, optional unchecked Desktop shortcut, per-user default `{localappdata}\Programs\Audionia`, preserves `%LOCALAPPDATA%\Audionia` and user media on uninstall).
- [`packaging/windows/Install-Audionia.ps1`](file:///F:/Audionia/packaging/windows/Install-Audionia.ps1) — Supports `-InstallDir`, `-CreateStartMenuShortcut`, `-CreateDesktopShortcut`, `-Silent`. Copies `audionia-desktop.exe`, `audionia.ico`, `LICENSE`, `README.md`, and `Uninstall-Audionia.ps1`; writes `HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Audionia`; refuses to target `%LOCALAPPDATA%\Audionia` or `AUDIONIA_DATA_DIR`.
- [`packaging/windows/Uninstall-Audionia.ps1`](file:///F:/Audionia/packaging/windows/Uninstall-Audionia.ps1) — Supports `-InstallDir`, `-Silent`. Removes only known installed files, matching Start Menu/Desktop shortcuts, empty install dir, and HKCU Uninstall key. Explicitly preserves `%LOCALAPPDATA%\Audionia`, `AUDIONIA_DATA_DIR`, and user media.
- [`packaging/windows/build-windows-release.ps1`](file:///F:/Audionia/packaging/windows/build-windows-release.ps1) — Builds release binary, generates `audionia.ico`, stages `dist/Audionia-0.1.0-win64/`, creates `Audionia-0.1.0-win64-portable.zip`, compiles `audionia.iss` if `iscc` is available, and writes `dist/SHA256SUMS.txt`.
- [`packaging/windows/audionia.ico`](file:///F:/Audionia/packaging/windows/audionia.ico) — Generated multi-size icon (16, 32, 48, 256).

## Build Commands & Exit Codes

1. Full build (initial run):
   - Command: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File F:\Audionia\packaging\windows\build-windows-release.ps1`
   - Result: `cargo +stable-x86_64-pc-windows-msvc build --release -p audionia-desktop` finished with `release` profile `[optimized]` in **6m 20s** (exit code `0` from Cargo). Script exited `1` during icon generation due to a PowerShell `New-Object PointF(0, $pad + $box)` parenthesization issue.
2. Fixed parenthesization in `packaging/windows/build-windows-release.ps1` (`[float]($pad + $box)`), then staged artifacts:
   - Command: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File F:\Audionia\packaging\windows\build-windows-release.ps1 -SkipCargoBuild`
   - Exit code: **`0`**
   - Output confirmed:
     - `=== Generating packaging/windows/audionia.ico ===`
     - `=== Staging F:\Audionia\dist\Audionia-0.1.0-win64 ===`
     - `=== Creating F:\Audionia\dist\Audionia-0.1.0-win64-portable.zip ===`
     - `=== Inno Setup (iscc) not installed ===`
     - `Audionia-0.1.0-win64-setup.exe was NOT built. Install Inno Setup 6 and re-run this script to compile packaging/windows/audionia.iss.`

## Release Artifacts & Checksums

| Path | Size (bytes) | SHA-256 |
| --- | ---: | --- |
| `dist/Audionia-0.1.0-win64/audionia-desktop.exe` | 37,015,552 | `71e5b2ad5c7c4cb1974f6e0fafe5f24a7079459cfd4285f0492371b86f3afb46` |
| `dist/Audionia-0.1.0-win64/audionia.ico` | 13,590 | `a05e734e7de9e61eebc5a8d29bc9657a35e6df1ecf68c9320f66fce0d6f47c91` |
| `dist/Audionia-0.1.0-win64/Install-Audionia.ps1` | 6,303 | (script) |
| `dist/Audionia-0.1.0-win64/Uninstall-Audionia.ps1` | 4,556 | (script) |
| `dist/Audionia-0.1.0-win64/LICENSE` | 732 | (doc) |
| `dist/Audionia-0.1.0-win64/README.md` | 3,133 | (doc) |
| `dist/Audionia-0.1.0-win64-portable.zip` | 15,208,653 | `bbecd1e5b87555cf002bf15853d65acded14fb28f2c94ecca072598f92d800e1` |
| `dist/SHA256SUMS.txt` | 311 | manifest |
| `dist/Audionia-0.1.0-win64-setup.exe` | — | **NOT BUILT** (`iscc` unavailable) |

## Isolated Lifecycle Test Results

Executed in an isolated temp root `C:\Users\alex-\AppData\Local\Temp\audionia-release-test-6cab0897` with separate `install/`, `data/` (`AUDIONIA_DATA_DIR`), and `media/` folders, and pre-checked that no existing Audionia registry key or shortcuts existed.

- **Exit code**: `0` (`ALL_CHECKS=PASS`, `TEMP_CLEANED=True`)
- **Clean install**:
  - `CLEAN_INSTALL_EXIT=0`
  - `REG_DISPLAY_NAME=Audionia VERSION=0.1.0 LOC=C:\Users\alex-\AppData\Local\Temp\audionia-release-test-6cab0897\install`
  - `START_MENU_TARGET=...\audionia-release-test-6cab0897\install\audionia-desktop.exe`
  - `DESKTOP_TARGET=...\audionia-release-test-6cab0897\install\audionia-desktop.exe`
- **Smoke test #1 (post-install)**:
  - `SMOKE1_EXIT=0`
  - `SMOKE1_OUT=Audionia smoke-test passed (works=0, roots=0, theme=dark, motion=reduced, system_dark=true, system_reduced=false)`
- **Sentinel files created** (smoke test used in-memory state and did not write `audionia.db`, so synthetic sentinel `audionia.db`, `settings.sentinel.json`, and `sample-audiobook.mp3` were placed in isolated `data/` and `media/`):
  - `PRE_HASH_DB=182debb908214fcf0192d025979f4ae719f789a7618089c27260e6db3b2f7de4`
  - `PRE_HASH_SETTINGS=13ea55c27fb4611256d2b43403b4686d1dd028b5b497e0ff53a19ecfca898f7d`
  - `PRE_HASH_MEDIA=d34d33504ea672904cd0037189654937b7045c49c1ba0904b9005df6360f08e2`
- **Upgrade reinstall**:
  - `UPGRADE_INSTALL_EXIT=0`
  - `UPGRADE_SURVIVE_DB=True`
  - `UPGRADE_SURVIVE_SETTINGS=True`
  - `UPGRADE_SURVIVE_MEDIA=True`
- **Smoke test #2 (post-upgrade)**:
  - `SMOKE2_EXIT=0`
  - `SMOKE2_OUT=Audionia smoke-test passed (works=0, roots=0, theme=dark, motion=reduced, system_dark=true, system_reduced=false)`
  - `POST_SMOKE2_DB_UNCHANGED=True`
- **Uninstall**:
  - `UNINSTALL_EXIT=0`
  - `INSTALL_DIR_REMOVED=True`
  - `REG_KEY_REMOVED=True`
  - `START_MENU_REMOVED=True`
  - `DESKTOP_REMOVED=True`
  - `UNINSTALL_SURVIVE_DB=True`
  - `UNINSTALL_SURVIVE_SETTINGS=True`
  - `UNINSTALL_SURVIVE_MEDIA=True`

## Building the Inno Setup `.exe` (Follow-up)

On a machine with Inno Setup 6 installed:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File packaging\windows\build-windows-release.ps1 -SkipCargoBuild
```

Or compile directly:

```powershell
iscc packaging\windows\audionia.iss
```

This will produce `dist\Audionia-0.1.0-win64-setup.exe` from the already-staged `dist\Audionia-0.1.0-win64\` directory and update `dist\SHA256SUMS.txt`.
