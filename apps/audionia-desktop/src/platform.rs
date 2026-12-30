//! Minimal platform preference detection using Win32 FFI with safe fallbacks.
//! No external crates are required.

#[cfg(target_os = "windows")]
mod imp {
    use core::ffi::c_void;

    const HKEY_CURRENT_USER: isize = -2147483647_i32 as isize; // 0x80000001
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const ERROR_SUCCESS: i32 = 0;
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            hkey: isize,
            lp_sub_key: *const u16,
            lp_value: *const u16,
            dw_flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(
            ui_action: u32,
            ui_param: u32,
            pv_param: *mut c_void,
            f_win_ini: u32,
        ) -> i32;
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(core::iter::once(0)).collect()
    }

    pub fn detect_system_dark_mode() -> bool {
        let sub_key =
            to_wide_null("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let value_name = to_wide_null("AppsUseLightTheme");
        let mut data: u32 = 1;
        let mut data_size: u32 = core::mem::size_of::<u32>() as u32;
        let mut value_type: u32 = 0;

        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                sub_key.as_ptr(),
                value_name.as_ptr(),
                RRF_RT_REG_DWORD,
                &mut value_type,
                (&mut data as *mut u32).cast::<c_void>(),
                &mut data_size,
            )
        };

        if status == ERROR_SUCCESS {
            data == 0
        } else {
            false
        }
    }

    pub fn detect_system_reduced_motion() -> bool {
        let mut client_area_animation: i32 = 1;
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut client_area_animation as *mut i32).cast::<c_void>(),
                0,
            )
        };
        if ok != 0 {
            client_area_animation == 0
        } else {
            false
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    pub fn detect_system_dark_mode() -> bool {
        false
    }

    pub fn detect_system_reduced_motion() -> bool {
        false
    }
}

/// Returns `true` when the operating system is configured for dark app appearance.
pub fn detect_system_dark_mode() -> bool {
    imp::detect_system_dark_mode()
}

/// Returns `true` when the operating system requests reduced UI animation.
pub fn detect_system_reduced_motion() -> bool {
    imp::detect_system_reduced_motion()
}
