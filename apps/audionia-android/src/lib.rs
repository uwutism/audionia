//! Audionia Android native library and Slint mobile UI host.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Mutex, OnceLock};

pub const APP_NAME: &str = audionia_app::APP_NAME;
pub const APP_ID: &str = audionia_app::APP_ID;

slint::include_modules!();

pub fn platform_identity() -> (&'static str, &'static str) {
    (APP_NAME, APP_ID)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct SafScannedItem {
    pub uri: String,
    #[serde(rename = "relativePath", default)]
    pub relative_path: String,
    #[serde(rename = "displayName", default)]
    pub display_name: String,
    #[serde(default)]
    pub extension: String,
    #[serde(rename = "sizeBytes", default)]
    pub size_bytes: u64,
}

pub fn parse_saf_entries_json(json: &str) -> Vec<SafScannedItem> {
    serde_json::from_str::<Vec<SafScannedItem>>(json).unwrap_or_default()
}

pub fn is_audio_extension(ext: &str) -> bool {
    matches!(
        ext.trim().to_ascii_lowercase().as_str(),
        "mp3" | "m4b" | "m4a" | "flac" | "ogg" | "opus"
    )
}

pub fn to_library_entry(item: &SafScannedItem) -> (String, String, String) {
    let raw_name = if !item.display_name.trim().is_empty() {
        item.display_name.trim()
    } else {
        item.relative_path
            .rsplit('/')
            .next()
            .unwrap_or("Untitled")
            .trim()
    };
    let title = match raw_name.rsplit_once('.') {
        Some((stem, _)) if !stem.trim().is_empty() => stem.trim().to_string(),
        _ => raw_name.to_string(),
    };

    let author_hint = match item.relative_path.rsplit_once('/') {
        Some((dir, _)) if !dir.trim().is_empty() => dir.trim().to_string(),
        _ => String::new(),
    };

    let format_label = if !item.extension.trim().is_empty() {
        item.extension.trim().to_ascii_uppercase()
    } else {
        raw_name
            .rsplit_once('.')
            .map(|(_, ext)| ext.trim().to_ascii_uppercase())
            .unwrap_or_else(|| "FILE".to_string())
    };

    (title, author_hint, format_label)
}

pub fn flatten_saf_items(by_root: &BTreeMap<String, Vec<SafScannedItem>>) -> Vec<SafScannedItem> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for items in by_root.values() {
        for item in items {
            if !item.uri.is_empty() && seen.insert(item.uri.clone()) {
                out.push(item.clone());
            }
        }
    }
    out.sort_by(|a, b| {
        a.relative_path
            .to_lowercase()
            .cmp(&b.relative_path.to_lowercase())
    });
    out
}

#[derive(Debug, Clone)]
pub struct HostState {
    pub data_dir: String,
    pub is_dark_mode: bool,
    pub reduced_motion: bool,
    pub top_inset_dp: f32,
    pub bottom_inset_dp: f32,
    pub locale: String,
    pub saf_roots: Vec<(String, String)>,
    pub saf_items_by_root: BTreeMap<String, Vec<SafScannedItem>>,
    pub flattened_items: Vec<SafScannedItem>,
    pub discovered_file_count: usize,
    pub is_playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub speed: f32,
}

impl Default for HostState {
    fn default() -> Self {
        Self {
            data_dir: String::new(),
            is_dark_mode: true,
            reduced_motion: false,
            top_inset_dp: 0.0,
            bottom_inset_dp: 0.0,
            locale: "en".to_string(),
            saf_roots: Vec::new(),
            saf_items_by_root: BTreeMap::new(),
            flattened_items: Vec::new(),
            discovered_file_count: 0,
            is_playing: false,
            position_ms: 0,
            duration_ms: 0,
            speed: 1.0,
        }
    }
}

pub fn normalize_locale(raw: &str) -> &'static str {
    if raw.trim().to_ascii_lowercase().starts_with("ru") {
        "ru"
    } else {
        "en"
    }
}

pub fn clamp_inset_dp(dp: f32) -> f32 {
    if !dp.is_finite() {
        return 0.0;
    }
    dp.clamp(0.0, 160.0)
}

pub fn host_state() -> &'static Mutex<HostState> {
    static STATE: OnceLock<Mutex<HostState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(HostState::default()))
}

pub fn format_duration_ms(ms: i64) -> String {
    let total_seconds = (ms.max(0)) / 1000;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

#[cfg(all(target_os = "android", feature = "android-app"))]
mod android_host {
    use super::*;
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::sys::{jboolean, jfloat, jlong, jobject, JNI_TRUE};
    use jni::{JNIEnv, JavaVM};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicPtr, Ordering};

    static ACTIVITY_PTR: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static UI_WEAK: OnceLock<Mutex<Option<slint::Weak<MobileApp>>>> = OnceLock::new();

    fn ui_weak_slot() -> &'static Mutex<Option<slint::Weak<MobileApp>>> {
        UI_WEAK.get_or_init(|| Mutex::new(None))
    }

    fn with_ui<F>(f: F)
    where
        F: FnOnce(MobileApp) + Send + 'static,
    {
        if let Ok(guard) = ui_weak_slot().lock() {
            if let Some(weak) = guard.clone() {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        f(ui);
                    }
                });
            }
        }
    }

    fn with_activity<F>(f: F)
    where
        F: FnOnce(&mut JNIEnv, &JObject),
    {
        let ctx = ndk_context::android_context();
        let vm_ptr = ctx.vm() as *mut jni::sys::JavaVM;
        let stored_activity = ACTIVITY_PTR.load(Ordering::Acquire) as jobject;
        let obj_ptr = if !stored_activity.is_null() {
            stored_activity
        } else {
            ctx.context() as jobject
        };
        if vm_ptr.is_null() || obj_ptr.is_null() {
            return;
        }
        // SAFETY: VM pointer comes from ndk-context initialized by NativeActivity,
        // and obj_ptr is either the live NativeActivity pointer captured in android_main
        // or ndk-context's context object.
        let Ok(vm) = (unsafe { JavaVM::from_raw(vm_ptr) }) else {
            return;
        };
        let Ok(mut env) = vm.attach_current_thread() else {
            return;
        };
        let obj = unsafe { JObject::from_raw(obj_ptr) };
        f(&mut env, &obj);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        // Do not release the host-owned activity jobject.
        let _ = obj.as_raw();
    }

    fn call_void_no_args(method: &str) {
        with_activity(|env, activity| {
            let _ = env.call_method(activity, method, "()V", &[]);
        });
    }

    fn request_saf_folder_picker() {
        call_void_no_args("requestSafFolderPicker");
    }

    fn request_saf_rescan() {
        call_void_no_args("requestSafRescan");
    }

    fn dispatch_audio_command(command: &str, arg_long: i64, arg_float: f32) {
        with_activity(|env, activity| {
            let Ok(jcmd) = env.new_string(command) else {
                return;
            };
            let _ = env.call_method(
                activity,
                "dispatchAudioCommand",
                "(Ljava/lang/String;JF)V",
                &[
                    JValue::Object(&jcmd),
                    JValue::Long(arg_long),
                    JValue::Float(arg_float),
                ],
            );
        });
    }

    fn save_locale_preference(locale: &str) {
        let normalized = normalize_locale(locale);
        with_activity(|env, activity| {
            let Ok(jlocale) = env.new_string(normalized) else {
                return;
            };
            let _ = env.call_method(
                activity,
                "saveLocalePreference",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&jlocale)],
            );
        });
    }

    fn load_audio_uri(uri: &str, title: &str, author: &str) {
        with_activity(|env, activity| {
            let (Ok(juri), Ok(jtitle), Ok(jauthor)) = (
                env.new_string(uri),
                env.new_string(title),
                env.new_string(author),
            ) else {
                return;
            };
            let _ = env.call_method(
                activity,
                "loadAudioUri",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Object(&juri),
                    JValue::Object(&jtitle),
                    JValue::Object(&jauthor),
                ],
            );
        });
    }

    fn build_library_entries_model(items: &[SafScannedItem]) -> slint::ModelRc<LibraryEntry> {
        let entries: Vec<LibraryEntry> = items
            .iter()
            .map(|item| {
                let (title, author, format_label) = to_library_entry(item);
                LibraryEntry {
                    title: title.into(),
                    author: author.into(),
                    format_label: format_label.into(),
                    progress_percent: 0,
                }
            })
            .collect();
        slint::ModelRc::new(slint::VecModel::from(entries))
    }

    fn ready_status_message(is_russian: bool) -> &'static str {
        if is_russian {
            "Локальная библиотека готова"
        } else {
            "Local library ready"
        }
    }

    fn get_string(env: &mut JNIEnv, input: &JString) -> String {
        env.get_string(input).map(|s| s.into()).unwrap_or_default()
    }

    /// Compatibility shim for prebuilt `libskia.a` compiled against NDK 27+ libc++
    /// when linking with NDK 26.3.11579264 (which predates `std::__ndk1::__hash_memory`).
    #[export_name = "_ZNSt6__ndk113__hash_memoryEPKvm"]
    pub extern "C" fn ndk_libcxx_hash_memory(ptr: *const u8, len: usize) -> usize {
        if ptr.is_null() || len == 0 {
            return 0;
        }
        // SAFETY: Skia/libc++ passes a readable buffer of `len` bytes.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        let mut hash: u64 = 0xcbf29ce484222325;
        for &b in bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash as usize
    }

    #[no_mangle]
    pub extern "system" fn Java_com_audionia_app_AudioniaBridge_nativeInitEnvironment(
        mut env: JNIEnv,
        _class: JClass,
        data_dir: JString,
        is_dark_mode: jboolean,
        reduced_motion: jboolean,
    ) {
        let dir = get_string(&mut env, &data_dir);
        if !dir.is_empty() {
            std::env::set_var("AUDIONIA_DATA_DIR", &dir);
        }
        let dark = is_dark_mode == JNI_TRUE;
        let reduced = reduced_motion == JNI_TRUE;
        if let Ok(mut state) = host_state().lock() {
            state.data_dir = dir;
            state.is_dark_mode = dark;
            state.reduced_motion = reduced;
        }
        with_ui(move |ui| {
            ui.set_dark_mode(dark);
            ui.set_reduced_motion(reduced);
        });
    }

    #[no_mangle]
    pub extern "system" fn Java_com_audionia_app_AudioniaBridge_nativeOnSystemAppearanceChanged(
        _env: JNIEnv,
        _class: JClass,
        is_dark_mode: jboolean,
        reduced_motion: jboolean,
    ) {
        let dark = is_dark_mode == JNI_TRUE;
        let reduced = reduced_motion == JNI_TRUE;
        if let Ok(mut state) = host_state().lock() {
            state.is_dark_mode = dark;
            state.reduced_motion = reduced;
        }
        with_ui(move |ui| {
            ui.set_dark_mode(dark);
            ui.set_reduced_motion(reduced);
        });
    }

    #[no_mangle]
    pub extern "system" fn Java_com_audionia_app_AudioniaBridge_nativeOnSafRootAdded(
        mut env: JNIEnv,
        _class: JClass,
        tree_uri: JString,
        display_name: JString,
    ) {
        let uri = get_string(&mut env, &tree_uri);
        let name = get_string(&mut env, &display_name);
        if uri.is_empty() {
            return;
        }
        let (root_count, is_russian) = if let Ok(mut state) = host_state().lock() {
            if !state.saf_roots.iter().any(|(existing, _)| existing == &uri) {
                state.saf_roots.push((uri, name));
            }
            (state.saf_roots.len() as i32, state.locale == "ru")
        } else {
            return;
        };
        with_ui(move |ui| {
            ui.set_saf_root_count(root_count);
            ui.set_status_message(
                if is_russian {
                    "Папка добавлена, сканирование..."
                } else {
                    "Folder added, scanning..."
                }
                .into(),
            );
        });
    }

    #[no_mangle]
    pub extern "system" fn Java_com_audionia_app_AudioniaBridge_nativeOnSafScanComplete(
        mut env: JNIEnv,
        _class: JClass,
        root_uri: JString,
        entries_json: JString,
    ) {
        let root_key = get_string(&mut env, &root_uri);
        let json = get_string(&mut env, &entries_json);
        let parsed_items = parse_saf_entries_json(&json);
        let (all_items, is_russian) = if let Ok(mut state) = host_state().lock() {
            state.saf_items_by_root.insert(root_key, parsed_items);
            let all = flatten_saf_items(&state.saf_items_by_root);
            state.discovered_file_count = all.len();
            state.flattened_items = all.clone();
            (all, state.locale == "ru")
        } else {
            return;
        };
        let count_i32 = all_items.len() as i32;
        with_ui(move |ui| {
            ui.set_library_entries(build_library_entries_model(&all_items));
            ui.set_discovered_file_count(count_i32);
            let msg = if is_russian {
                format!("Сканирование завершено: найдено файлов {count_i32}")
            } else {
                format!("Scan complete: {count_i32} files found")
            };
            ui.set_status_message(msg.into());
        });
    }

    #[no_mangle]
    pub extern "system" fn Java_com_audionia_app_AudioniaBridge_nativeSetWindowInsets(
        _env: JNIEnv,
        _class: JClass,
        top_dp: jfloat,
        bottom_dp: jfloat,
    ) {
        let top = clamp_inset_dp(top_dp);
        let bottom = clamp_inset_dp(bottom_dp);
        if let Ok(mut state) = host_state().lock() {
            state.top_inset_dp = top;
            state.bottom_inset_dp = bottom;
        }
        with_ui(move |ui| {
            ui.set_top_inset(top);
            ui.set_bottom_inset(bottom);
        });
    }

    #[no_mangle]
    pub extern "system" fn Java_com_audionia_app_AudioniaBridge_nativeSetLocale(
        mut env: JNIEnv,
        _class: JClass,
        locale: JString,
    ) {
        let raw = get_string(&mut env, &locale);
        let normalized = normalize_locale(&raw);
        let is_russian = normalized == "ru";
        if let Ok(mut state) = host_state().lock() {
            state.locale = normalized.to_string();
        }
        with_ui(move |ui| {
            ui.set_is_russian(is_russian);
            ui.set_status_message(ready_status_message(is_russian).into());
        });
    }

    #[no_mangle]
    pub extern "system" fn Java_com_audionia_app_AudioniaBridge_nativeOnPlaybackStateChanged(
        _env: JNIEnv,
        _class: JClass,
        is_playing: jboolean,
        position_ms: jlong,
        duration_ms: jlong,
        speed: jfloat,
    ) {
        let playing = is_playing == JNI_TRUE;
        let pos = position_ms.max(0);
        let dur = duration_ms.max(0);
        let clamped_speed = speed.clamp(0.5, 3.0);
        if let Ok(mut state) = host_state().lock() {
            state.is_playing = playing;
            state.position_ms = pos;
            state.duration_ms = dur;
            state.speed = clamped_speed;
        }
        let ratio = if dur > 0 {
            (pos as f32 / dur as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pos_label = format_duration_ms(pos);
        let dur_label = format_duration_ms(dur);
        with_ui(move |ui| {
            ui.set_is_playing(playing);
            ui.set_position_label(pos_label.into());
            ui.set_duration_label(dur_label.into());
            ui.set_progress_ratio(ratio);
            ui.set_playback_speed(clamped_speed);
        });
    }

    #[no_mangle]
    pub fn android_main(app: slint::android::AndroidApp) {
        ACTIVITY_PTR.store(app.activity_as_ptr(), Ordering::Release);

        if let Err(err) = slint::android::init(app) {
            ACTIVITY_PTR.store(std::ptr::null_mut(), Ordering::Release);
            eprintln!("Audionia failed to initialize Slint Android backend: {err}");
            return;
        }

        let ui = match MobileApp::new() {
            Ok(ui) => ui,
            Err(err) => {
                ACTIVITY_PTR.store(std::ptr::null_mut(), Ordering::Release);
                eprintln!("Audionia failed to create MobileApp UI: {err}");
                return;
            }
        };

        if let Ok(mut slot) = ui_weak_slot().lock() {
            *slot = Some(ui.as_weak());
        }

        if let Ok(state) = host_state().lock() {
            let is_russian = state.locale == "ru";
            ui.set_dark_mode(state.is_dark_mode);
            ui.set_reduced_motion(state.reduced_motion);
            ui.set_top_inset(clamp_inset_dp(state.top_inset_dp));
            ui.set_bottom_inset(clamp_inset_dp(state.bottom_inset_dp));
            ui.set_is_russian(is_russian);
            ui.set_status_message(ready_status_message(is_russian).into());
            ui.set_saf_root_count(state.saf_roots.len() as i32);
            ui.set_discovered_file_count(state.discovered_file_count as i32);
            if !state.flattened_items.is_empty() {
                ui.set_library_entries(build_library_entries_model(&state.flattened_items));
            }
            ui.set_is_playing(state.is_playing);
            ui.set_playback_speed(state.speed);
            ui.set_position_label(format_duration_ms(state.position_ms).into());
            ui.set_duration_label(format_duration_ms(state.duration_ms).into());
            let ratio = if state.duration_ms > 0 {
                (state.position_ms as f32 / state.duration_ms as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            ui.set_progress_ratio(ratio);
        }

        let ui_weak = ui.as_weak();
        ui.on_toggle_theme(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let next = !ui.get_dark_mode();
                ui.set_dark_mode(next);
                if let Ok(mut state) = host_state().lock() {
                    state.is_dark_mode = next;
                }
            }
        });

        let ui_weak = ui.as_weak();
        ui.on_toggle_language(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let next_ru = !ui.get_is_russian();
                let next_locale = if next_ru { "ru" } else { "en" };
                ui.set_is_russian(next_ru);
                ui.set_status_message(ready_status_message(next_ru).into());
                if let Ok(mut state) = host_state().lock() {
                    state.locale = next_locale.to_string();
                }
                save_locale_preference(next_locale);
            }
        });

        let ui_weak = ui.as_weak();
        ui.on_cycle_speed(move || {
            const SPEEDS: [f32; 6] = [0.75, 1.0, 1.25, 1.5, 2.0, 2.5];
            if let Some(ui) = ui_weak.upgrade() {
                let current = ui.get_playback_speed();
                let next = SPEEDS
                    .iter()
                    .copied()
                    .find(|&s| s > current + 0.01)
                    .unwrap_or(SPEEDS[0]);
                ui.set_playback_speed(next);
                if let Ok(mut state) = host_state().lock() {
                    state.speed = next;
                }
                dispatch_audio_command("speed", 0, next);
            }
        });

        let ui_weak = ui.as_weak();
        ui.on_toggle_playback(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let next = !ui.get_is_playing();
                let is_russian = ui.get_is_russian();
                ui.set_is_playing(next);
                let msg = match (is_russian, next) {
                    (true, true) => "Воспроизведение",
                    (true, false) => "Пауза",
                    (false, true) => "Playing",
                    (false, false) => "Paused",
                };
                ui.set_status_message(msg.into());
                dispatch_audio_command(if next { "play" } else { "pause" }, 0, 0.0);
            }
        });

        let ui_weak = ui.as_weak();
        ui.on_seek_relative(move |delta_secs| {
            let delta_ms = (delta_secs as i64) * 1000;
            if let Some(ui) = ui_weak.upgrade() {
                if let Ok(mut state) = host_state().lock() {
                    let target = (state.position_ms + delta_ms).max(0);
                    state.position_ms = if state.duration_ms > 0 {
                        target.min(state.duration_ms)
                    } else {
                        target
                    };
                    ui.set_position_label(format_duration_ms(state.position_ms).into());
                }
                dispatch_audio_command("seek_relative", delta_ms, 0.0);
            }
        });

        ui.on_request_add_folder(move || {
            request_saf_folder_picker();
        });

        ui.on_request_rescan(move || {
            request_saf_rescan();
        });

        let ui_weak = ui.as_weak();
        ui.on_open_entry(move |idx| {
            if idx < 0 {
                return;
            }
            let item = host_state()
                .lock()
                .ok()
                .and_then(|s| s.flattened_items.get(idx as usize).cloned());
            let Some(item) = item else {
                return;
            };
            let (title, author, format_label) = to_library_entry(&item);
            if let Some(ui) = ui_weak.upgrade() {
                let is_russian = ui.get_is_russian();
                if is_audio_extension(&item.extension) {
                    ui.set_current_title(title.clone().into());
                    ui.set_current_author(author.clone().into());
                    ui.set_active_tab(1);
                    load_audio_uri(&item.uri, &title, &author);
                } else {
                    ui.set_reader_heading(title.into());
                    let body = if is_russian {
                        format!(
                            "Формат: {format_label}\nПуть: {}",
                            if author.is_empty() {
                                item.display_name.as_str()
                            } else {
                                author.as_str()
                            }
                        )
                    } else {
                        format!(
                            "Format: {format_label}\nPath: {}",
                            if author.is_empty() {
                                item.display_name.as_str()
                            } else {
                                author.as_str()
                            }
                        )
                    };
                    ui.set_reader_body(body.into());
                    ui.set_active_tab(2);
                }
            }
        });

        let _ = ui.run();

        if let Ok(mut slot) = ui_weak_slot().lock() {
            *slot = None;
        }
        ACTIVITY_PTR.store(std::ptr::null_mut(), Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_official_audionia_identity() {
        assert_eq!(platform_identity(), ("Audionia", "com.audionia.app"));
    }

    #[test]
    fn formats_duration_labels() {
        assert_eq!(format_duration_ms(0), "00:00");
        assert_eq!(format_duration_ms(95_000), "01:35");
        assert_eq!(format_duration_ms(3_661_000), "01:01:01");
    }

    #[test]
    fn normalizes_locale_codes() {
        assert_eq!(normalize_locale("ru"), "ru");
        assert_eq!(normalize_locale("ru-RU"), "ru");
        assert_eq!(normalize_locale(" RU_BY "), "ru");
        assert_eq!(normalize_locale("en"), "en");
        assert_eq!(normalize_locale("en-US"), "en");
        assert_eq!(normalize_locale(""), "en");
    }

    #[test]
    fn clamps_inset_dp_values() {
        assert_eq!(clamp_inset_dp(0.0), 0.0);
        assert_eq!(clamp_inset_dp(24.5), 24.5);
        assert_eq!(clamp_inset_dp(-10.0), 0.0);
        assert_eq!(clamp_inset_dp(400.0), 160.0);
        assert_eq!(clamp_inset_dp(f32::NAN), 0.0);
        assert_eq!(clamp_inset_dp(f32::INFINITY), 0.0);
    }

    #[test]
    fn parses_saf_entries_nested_and_cyrillic_and_derives_labels() {
        let json = r#"[
            {"uri":"content://tree/doc1","relativePath":"Temp/Книги/Фантастика/Дюна.fb2","displayName":"Дюна.fb2","extension":"fb2","sizeBytes":1024},
            {"uri":"content://tree/doc2","relativePath":"Archive/Author/Book/01.mp3","displayName":"01.mp3","extension":"mp3","sizeBytes":2048}
        ]"#;
        let items = parse_saf_entries_json(json);
        assert_eq!(items.len(), 2);
        assert_eq!(
            to_library_entry(&items[0]),
            (
                "Дюна".to_string(),
                "Temp/Книги/Фантастика".to_string(),
                "FB2".to_string()
            )
        );
        assert!(is_audio_extension(&items[1].extension));
        assert!(!is_audio_extension(&items[0].extension));
        assert!(parse_saf_entries_json("not valid json").is_empty());

        let mut by_root = BTreeMap::new();
        by_root.insert(
            "rootA".to_string(),
            vec![items[0].clone(), items[1].clone()],
        );
        by_root.insert("rootB".to_string(), vec![items[0].clone()]);
        let flat = flatten_saf_items(&by_root);
        assert_eq!(flat.len(), 2);
    }

    #[tokio::test]
    async fn links_against_audionia_app_core() {
        let app = audionia_app::AudioniaApp::open_in_memory()
            .await
            .expect("open in-memory app");
        assert!(app.library().list_works().await.unwrap().is_empty());
        app.shutdown().await;
    }
}
