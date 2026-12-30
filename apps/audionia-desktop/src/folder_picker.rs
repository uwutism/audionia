//! Native Windows folder picker (pure Win32 COM `IFileOpenDialog`) and
//! Explorer reveal helpers with safe non-Windows fallbacks.
//! No external crates are required.

use std::path::{Path, PathBuf};

/// Strips the Windows verbatim path prefix (`\\?\`) for user-facing display
/// while preserving verbatim UNC paths (`\\?\UNC\server\share`) as
/// `\\server\share`.
pub fn normalize_display_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// Opens a native folder selection dialog rooted on an STA COM thread.
///
/// Returns `Ok(Some(path))` when the user picks a folder, `Ok(None)` when the
/// dialog is cancelled, or `Err(message)` on initialization or platform errors.
pub fn pick_library_folder_native(
    title: &str,
    initial_dir: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    imp::pick_library_folder_native(title, initial_dir)
}

/// Verifies `path` exists and reveals it in Windows Explorer using
/// `explorer.exe /select,<path>` directly (never `cmd /c`).
pub fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("Path does not exist: {}", path.display()));
    }
    imp::reveal_in_file_manager(path)
}

#[cfg(target_os = "windows")]
mod imp {
    use core::ffi::c_void;
    use core::ptr::null_mut;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::normalize_display_path;

    // COM threading and activation constants.
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
    const CLSCTX_INPROC_SERVER: u32 = 0x1;

    // FILEOPENDIALOGOPTIONS flags.
    const FOS_NOCHANGEDIR: u32 = 0x0000_0008;
    const FOS_PICKFOLDERS: u32 = 0x0000_0020;
    const FOS_FORCEFILESYSTEM: u32 = 0x0000_0040;

    // SIGDN enum value for filesystem path.
    const SIGDN_FILESYSPATH: i32 = 0x8005_8000u32 as i32;

    // Relevant HRESULT values.
    const S_OK: i32 = 0;
    const S_FALSE: i32 = 1;
    const RPC_E_CHANGED_MODE: i32 = 0x8001_0106u32 as i32;
    const HRESULT_ERROR_CANCELLED: i32 = 0x8007_04C7u32 as i32;

    // IUnknown / IModalWindow / IFileDialog / IShellItem vtable slot indices.
    const VTBL_RELEASE: usize = 2;
    const VTBL_SHOW: usize = 3;
    const VTBL_SET_OPTIONS: usize = 9;
    const VTBL_GET_OPTIONS: usize = 10;
    const VTBL_SET_FOLDER: usize = 12;
    const VTBL_SET_TITLE: usize = 17;
    const VTBL_GET_RESULT: usize = 20;
    const VTBL_SHELL_ITEM_GET_DISPLAY_NAME: usize = 5;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // {DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7}
    const CLSID_FILE_OPEN_DIALOG: Guid = Guid {
        data1: 0xDC1C_5A9C,
        data2: 0xE88A,
        data3: 0x4DDE,
        data4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
    };

    // {D57C7288-D4AD-4768-BE02-9D969532D960}
    const IID_IFILE_OPEN_DIALOG: Guid = Guid {
        data1: 0xD57C_7288,
        data2: 0xD4AD,
        data3: 0x4768,
        data4: [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60],
    };

    // {43826D1E-E718-42EE-BC55-A1E261C37BFE}
    const IID_ISHELL_ITEM: Guid = Guid {
        data1: 0x4382_6D1E,
        data2: 0xE718,
        data3: 0x42EE,
        data4: [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE],
    };

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            p_unk_outer: *mut c_void,
            dw_cls_context: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
        fn CoTaskMemFree(pv: *mut c_void);
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHCreateItemFromParsingName(
            psz_path: *const u16,
            pbc: *mut c_void,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
    }

    /// RAII guard for apartment-threaded COM initialization.
    struct ComGuard {
        should_uninit: bool,
    }

    impl ComGuard {
        fn init_sta() -> Result<Self, String> {
            let hr = unsafe {
                CoInitializeEx(
                    null_mut(),
                    COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
                )
            };
            if hr == S_OK || hr == S_FALSE {
                Ok(Self {
                    should_uninit: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self {
                    should_uninit: false,
                })
            } else {
                Err(format!("CoInitializeEx failed with HRESULT 0x{hr:08X}"))
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    /// RAII wrapper for a raw COM interface pointer that calls `Release()` on drop.
    struct ComPtr {
        ptr: *mut c_void,
    }

    impl ComPtr {
        /// Takes ownership of an already AddRef'd COM interface pointer.
        unsafe fn from_raw(ptr: *mut c_void) -> Option<Self> {
            if ptr.is_null() {
                None
            } else {
                Some(Self { ptr })
            }
        }

        fn as_ptr(&self) -> *mut c_void {
            self.ptr
        }

        unsafe fn vtable_entry(&self, index: usize) -> *const c_void {
            let vtbl = *(self.ptr as *const *const *const c_void);
            *vtbl.add(index)
        }
    }

    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                unsafe {
                    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                        core::mem::transmute(self.vtable_entry(VTBL_RELEASE));
                    let _ = release(self.ptr);
                }
                self.ptr = null_mut();
            }
        }
    }

    /// RAII wrapper for strings allocated by COM via the task allocator.
    struct CoTaskMemWide {
        ptr: *mut u16,
    }

    impl CoTaskMemWide {
        unsafe fn to_string_lossy(&self) -> String {
            if self.ptr.is_null() {
                return String::new();
            }
            let mut len = 0usize;
            while *self.ptr.add(len) != 0 {
                len += 1;
            }
            let slice = core::slice::from_raw_parts(self.ptr, len);
            String::from_utf16_lossy(slice)
        }
    }

    impl Drop for CoTaskMemWide {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                unsafe { CoTaskMemFree(self.ptr.cast::<c_void>()) };
                self.ptr = null_mut();
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(core::iter::once(0)).collect()
    }

    fn succeeded(hr: i32) -> bool {
        hr >= 0
    }

    fn pick_folder_on_sta(
        title: &str,
        initial_dir: Option<&Path>,
    ) -> Result<Option<PathBuf>, String> {
        let _com = ComGuard::init_sta()?;

        let mut raw_dialog: *mut c_void = null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_FILE_OPEN_DIALOG,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_IFILE_OPEN_DIALOG,
                &mut raw_dialog,
            )
        };
        if !succeeded(hr) {
            return Err(format!(
                "CoCreateInstance(FileOpenDialog) failed with HRESULT 0x{hr:08X}"
            ));
        }
        let dialog = unsafe { ComPtr::from_raw(raw_dialog) }.ok_or_else(|| {
            "CoCreateInstance returned a null IFileOpenDialog pointer".to_string()
        })?;

        // Configure dialog options to pick filesystem folders without changing CWD.
        unsafe {
            let get_options: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
                core::mem::transmute(dialog.vtable_entry(VTBL_GET_OPTIONS));
            let set_options: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
                core::mem::transmute(dialog.vtable_entry(VTBL_SET_OPTIONS));

            let mut options: u32 = 0;
            let hr_get = get_options(dialog.as_ptr(), &mut options);
            if !succeeded(hr_get) {
                return Err(format!(
                    "IFileOpenDialog::GetOptions failed with HRESULT 0x{hr_get:08X}"
                ));
            }
            let hr_set = set_options(
                dialog.as_ptr(),
                options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR,
            );
            if !succeeded(hr_set) {
                return Err(format!(
                    "IFileOpenDialog::SetOptions failed with HRESULT 0x{hr_set:08X}"
                ));
            }
        }

        // Set dialog title.
        if !title.is_empty() {
            let wide_title = to_wide_null(title);
            let hr_title = unsafe {
                let set_title: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
                    core::mem::transmute(dialog.vtable_entry(VTBL_SET_TITLE));
                set_title(dialog.as_ptr(), wide_title.as_ptr())
            };
            if !succeeded(hr_title) {
                return Err(format!(
                    "IFileOpenDialog::SetTitle failed with HRESULT 0x{hr_title:08X}"
                ));
            }
        }

        // Best-effort initial folder; ignore failures if the directory does not exist.
        if let Some(dir) = initial_dir {
            let normalized = normalize_display_path(dir);
            let wide_dir = to_wide_null(&normalized.to_string_lossy());
            let mut raw_folder: *mut c_void = null_mut();
            let hr_item = unsafe {
                SHCreateItemFromParsingName(
                    wide_dir.as_ptr(),
                    null_mut(),
                    &IID_ISHELL_ITEM,
                    &mut raw_folder,
                )
            };
            if succeeded(hr_item) {
                if let Some(folder_item) = unsafe { ComPtr::from_raw(raw_folder) } {
                    unsafe {
                        let set_folder: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
                            core::mem::transmute(dialog.vtable_entry(VTBL_SET_FOLDER));
                        let _ = set_folder(dialog.as_ptr(), folder_item.as_ptr());
                    }
                }
            }
        }

        // Show modal dialog.
        let hr_show = unsafe {
            let show: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
                core::mem::transmute(dialog.vtable_entry(VTBL_SHOW));
            show(dialog.as_ptr(), null_mut())
        };
        if hr_show == HRESULT_ERROR_CANCELLED {
            return Ok(None);
        }
        if !succeeded(hr_show) {
            return Err(format!(
                "IFileOpenDialog::Show failed with HRESULT 0x{hr_show:08X}"
            ));
        }

        // Retrieve selected IShellItem.
        let mut raw_result: *mut c_void = null_mut();
        let hr_result = unsafe {
            let get_result: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                core::mem::transmute(dialog.vtable_entry(VTBL_GET_RESULT));
            get_result(dialog.as_ptr(), &mut raw_result)
        };
        if !succeeded(hr_result) {
            return Err(format!(
                "IFileOpenDialog::GetResult failed with HRESULT 0x{hr_result:08X}"
            ));
        }
        let result_item = unsafe { ComPtr::from_raw(raw_result) }
            .ok_or_else(|| "IFileOpenDialog::GetResult returned a null IShellItem".to_string())?;

        // Extract filesystem path string.
        let mut raw_path: *mut u16 = null_mut();
        let hr_name = unsafe {
            let get_display_name: unsafe extern "system" fn(
                *mut c_void,
                i32,
                *mut *mut u16,
            ) -> i32 =
                core::mem::transmute(result_item.vtable_entry(VTBL_SHELL_ITEM_GET_DISPLAY_NAME));
            get_display_name(result_item.as_ptr(), SIGDN_FILESYSPATH, &mut raw_path)
        };
        let wide_path = CoTaskMemWide { ptr: raw_path };
        if !succeeded(hr_name) {
            return Err(format!(
                "IShellItem::GetDisplayName failed with HRESULT 0x{hr_name:08X}"
            ));
        }
        if wide_path.ptr.is_null() {
            return Err("IShellItem::GetDisplayName returned a null string pointer".to_string());
        }

        let selected = unsafe { wide_path.to_string_lossy() };
        Ok(Some(normalize_display_path(Path::new(&selected))))
    }

    pub fn pick_library_folder_native(
        title: &str,
        initial_dir: Option<&Path>,
    ) -> Result<Option<PathBuf>, String> {
        let title_owned = title.to_string();
        let initial_owned = initial_dir.map(Path::to_path_buf);

        // Run the modal COM dialog on a dedicated STA thread so it never conflicts
        // with an MTA caller thread.
        let handle = std::thread::Builder::new()
            .name("audionia-folder-picker".to_string())
            .spawn(move || pick_folder_on_sta(&title_owned, initial_owned.as_deref()))
            .map_err(|err| format!("Failed to spawn folder picker thread: {err}"))?;

        handle
            .join()
            .map_err(|_| "Folder picker thread panicked unexpectedly".to_string())?
    }

    pub fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
        let display_path = normalize_display_path(path);
        let path_str = display_path.to_string_lossy();
        if path_str.contains('"') {
            return Err("Path contains unsupported quote character".to_string());
        }

        // Invoke explorer.exe directly with /select,"<path>" (no shell / cmd /c).
        Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{path_str}\""))
            .spawn()
            .map(|_| ())
            .map_err(|err| format!("Failed to launch explorer.exe: {err}"))
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    pub fn pick_library_folder_native(
        title: &str,
        initial_dir: Option<&Path>,
    ) -> Result<Option<PathBuf>, String> {
        let dialog_title = if title.is_empty() {
            "Select library folder"
        } else {
            title
        };

        // 1. Try zenity (GTK / GNOME / XFCE / Cinnamon / most distros).
        let mut zenity = Command::new("zenity");
        zenity
            .arg("--file-selection")
            .arg("--directory")
            .arg(format!("--title={dialog_title}"));
        if let Some(dir) = initial_dir {
            let mut dir_arg = dir.as_os_str().to_os_string();
            dir_arg.push("/");
            zenity.arg("--filename").arg(dir_arg);
        }
        match zenity.output() {
            Ok(out) => {
                if out.status.success() {
                    let selected = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    return if selected.is_empty() {
                        Ok(None)
                    } else {
                        Ok(Some(PathBuf::from(selected)))
                    };
                }
                // Exit code 1 means user cancelled.
                if out.status.code() == Some(1) {
                    return Ok(None);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("Failed to launch zenity: {err}")),
        }

        // 2. Fallback to kdialog (KDE Plasma).
        let mut kdialog = Command::new("kdialog");
        kdialog
            .arg("--getexistingdirectory")
            .arg(
                initial_dir
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from(".")),
            )
            .arg("--title")
            .arg(dialog_title);
        match kdialog.output() {
            Ok(out) => {
                if out.status.success() {
                    let selected = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    return if selected.is_empty() {
                        Ok(None)
                    } else {
                        Ok(Some(PathBuf::from(selected)))
                    };
                }
                if out.status.code() == Some(1) {
                    return Ok(None);
                }
                return Err(format!("kdialog exited with status {}", out.status));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("Failed to launch kdialog: {err}")),
        }

        Err(
            "No native folder dialog found. Install `zenity` or `kdialog`, or enter the folder path manually."
                .to_string(),
        )
    }

    pub fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
        let target = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|err| format!("Failed to launch xdg-open: {err}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_display_path_strips_verbatim_drive_prefix() {
        let input = Path::new(r"\\?\C:\Audiobooks\Dune");
        assert_eq!(
            normalize_display_path(input),
            PathBuf::from(r"C:\Audiobooks\Dune")
        );
    }

    #[test]
    fn normalize_display_path_preserves_verbatim_unc_prefix() {
        let input = Path::new(r"\\?\UNC\nas\media\Audiobooks");
        assert_eq!(
            normalize_display_path(input),
            PathBuf::from(r"\\nas\media\Audiobooks")
        );
    }

    #[test]
    fn normalize_display_path_leaves_regular_path_unchanged() {
        let input = Path::new(r"D:\Books\Foundation");
        assert_eq!(normalize_display_path(input), input.to_path_buf());
    }

    #[test]
    fn reveal_in_file_manager_errors_on_missing_path() {
        let missing = Path::new(r"Z:\__audionia_nonexistent_path__\missing_book.m4b");
        let err = reveal_in_file_manager(missing).expect_err("expected missing path error");
        assert!(
            err.contains("does not exist"),
            "unexpected error message: {err}"
        );
    }
}
