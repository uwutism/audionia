//! Audionia Sync (Tailscale) Android native library and Slint mobile UI host.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use audionia_remote::{RemoteChapterSummary, RemoteWorkSummary};

pub const APP_NAME: &str = "Audionia Sync";
pub const APP_ID: &str = "com.audionia.tailscale";
pub const DEFAULT_SERVER_PLACEHOLDER: &str = "100.78.60.25:8095";
pub const PROGRESS_PUSH_INTERVAL_SECS: u64 = 10;

slint::include_modules!();

pub fn platform_identity() -> (&'static str, &'static str) {
    (APP_NAME, APP_ID)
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

pub fn generate_client_capability_hex() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    hex::encode(bytes)
}

pub fn compute_progress_ratio(position_ms: i64, duration_ms: i64) -> f32 {
    if duration_ms <= 0 {
        return 0.0;
    }
    (position_ms.max(0) as f32 / duration_ms as f32).clamp(0.0, 1.0)
}

pub fn work_progress_percent(work: &RemoteWorkSummary) -> i32 {
    let fraction = if work.has_audio {
        work.listening_fraction.max(work.reading_fraction)
    } else {
        work.reading_fraction
    };
    (fraction.clamp(0.0, 1.0) * 100.0).round() as i32
}

pub fn work_format_label(work: &RemoteWorkSummary) -> String {
    match (work.has_audio, work.has_ebook) {
        (true, true) => "AUDIO+BOOK".to_string(),
        (true, false) => work
            .audio_assets
            .first()
            .map(|a| a.format.to_ascii_uppercase())
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| "AUDIO".to_string()),
        (false, true) => "EBOOK".to_string(),
        (false, false) => "WORK".to_string(),
    }
}

pub fn work_initials(title: &str) -> String {
    let mut out = String::new();
    for word in title.split_whitespace() {
        if let Some(ch) = word.chars().find(|c| c.is_alphanumeric()) {
            for upper in ch.to_uppercase() {
                out.push(upper);
            }
            if out.chars().count() >= 2 {
                break;
            }
        }
    }
    if out.is_empty() {
        "AU".to_string()
    } else {
        out.chars().take(2).collect()
    }
}

pub fn sanitize_cache_key(work_id: &str) -> String {
    let sanitized: String = work_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if sanitized.is_empty() {
        "cover".to_string()
    } else {
        sanitized
    }
}

pub fn decode_cover_rgba8(bytes: &[u8], max_dim: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let resized = if max_dim > 0 && (img.width() > max_dim || img.height() > max_dim) {
        img.thumbnail(max_dim, max_dim)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    Some((w, h, rgba.into_raw()))
}

#[derive(Debug, Clone)]
pub struct SyncHostState {
    pub data_dir: String,
    pub is_dark_mode: bool,
    pub reduced_motion: bool,
    pub top_inset_dp: f32,
    pub bottom_inset_dp: f32,
    pub locale: String,

    pub server_url: String,
    pub device_id: String,
    pub device_token: String,
    pub server_name: String,
    pub is_connected: bool,
    pub is_pairing: bool,
    pub pairing_generation: u64,

    pub works: Vec<RemoteWorkSummary>,
    pub cover_cache: HashMap<String, (u32, u32, Vec<u8>)>,

    // Active audio playback state
    pub active_audio_work_id: Option<String>,
    pub active_audio_edition_id: Option<String>,
    pub active_audio_assets: Vec<audionia_remote::RemoteAudioAsset>,
    pub active_track_index: usize,
    pub is_playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub speed: f32,
    pub last_progress_push: Option<Instant>,

    // Active ebook reader state
    pub active_ebook_work_id: Option<String>,
    pub active_ebook_edition_id: Option<String>,
    pub active_ebook_chapters: Vec<RemoteChapterSummary>,
    pub active_chapter_index: usize,
}

impl Default for SyncHostState {
    fn default() -> Self {
        Self {
            data_dir: String::new(),
            is_dark_mode: true,
            reduced_motion: false,
            top_inset_dp: 0.0,
            bottom_inset_dp: 0.0,
            locale: "en".to_string(),
            server_url: DEFAULT_SERVER_PLACEHOLDER.to_string(),
            device_id: String::new(),
            device_token: String::new(),
            server_name: String::new(),
            is_connected: false,
            is_pairing: false,
            pairing_generation: 0,
            works: Vec::new(),
            cover_cache: HashMap::new(),
            active_audio_work_id: None,
            active_audio_edition_id: None,
            active_audio_assets: Vec::new(),
            active_track_index: 0,
            is_playing: false,
            position_ms: 0,
            duration_ms: 0,
            speed: 1.0,
            last_progress_push: None,
            active_ebook_work_id: None,
            active_ebook_edition_id: None,
            active_ebook_chapters: Vec::new(),
            active_chapter_index: 0,
        }
    }
}

pub fn host_state() -> &'static Mutex<SyncHostState> {
    static STATE: OnceLock<Mutex<SyncHostState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(SyncHostState::default()))
}

#[cfg(all(target_os = "android", feature = "android-app"))]
mod android_host {
    use super::*;
    use audionia_remote::{
        AudioniaRemoteClient, PairingRequestInput, RemoteTextBlock, SyncListeningProgressRequest,
        SyncReadingProgressRequest,
    };
    use chrono::Utc;
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::sys::{jboolean, jfloat, jlong, jobject, JNI_TRUE};
    use jni::{JNIEnv, JavaVM};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicPtr, Ordering};
    use std::time::Duration;

    static ACTIVITY_PTR: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static UI_WEAK: OnceLock<Mutex<Option<slint::Weak<MobileSyncApp>>>> = OnceLock::new();
    static TOKIO_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

    fn runtime() -> &'static tokio::runtime::Runtime {
        TOKIO_RT.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("tokio runtime for Audionia Sync")
        })
    }

    fn ui_weak_slot() -> &'static Mutex<Option<slint::Weak<MobileSyncApp>>> {
        UI_WEAK.get_or_init(|| Mutex::new(None))
    }

    fn with_ui<F>(f: F)
    where
        F: FnOnce(MobileSyncApp) + Send + 'static,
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

    fn save_credentials(server_url: &str, device_id: &str, device_token: &str) {
        with_activity(|env, activity| {
            let (Ok(jurl), Ok(jid), Ok(jtok)) = (
                env.new_string(server_url),
                env.new_string(device_id),
                env.new_string(device_token),
            ) else {
                return;
            };
            let _ = env.call_method(
                activity,
                "saveCredentials",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Object(&jurl),
                    JValue::Object(&jid),
                    JValue::Object(&jtok),
                ],
            );
        });
    }

    fn clear_credentials() {
        with_activity(|env, activity| {
            let _ = env.call_method(activity, "clearCredentials", "()V", &[]);
        });
    }

    fn load_remote_audio(
        url: &str,
        token: &str,
        title: &str,
        author: &str,
        start_position_ms: i64,
    ) {
        with_activity(|env, activity| {
            let (Ok(jurl), Ok(jtok), Ok(jtitle), Ok(jauthor)) = (
                env.new_string(url),
                env.new_string(token),
                env.new_string(title),
                env.new_string(author),
            ) else {
                return;
            };
            let _ = env.call_method(
                activity,
                "loadRemoteAudio",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J)V",
                &[
                    JValue::Object(&jurl),
                    JValue::Object(&jtok),
                    JValue::Object(&jtitle),
                    JValue::Object(&jauthor),
                    JValue::Long(start_position_ms.max(0)),
                ],
            );
        });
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

    fn rgba_to_slint_image(w: u32, h: u32, rgba: &[u8]) -> slint::Image {
        slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(rgba, w, h))
    }

    fn build_works_model(
        works: &[RemoteWorkSummary],
        covers: &HashMap<String, (u32, u32, Vec<u8>)>,
    ) -> slint::ModelRc<SyncWorkEntry> {
        let items: Vec<SyncWorkEntry> = works
            .iter()
            .map(|w| {
                let (has_cover, cover_image) = match covers.get(&w.id) {
                    Some((cw, ch, rgba)) => (true, rgba_to_slint_image(*cw, *ch, rgba)),
                    None => (false, slint::Image::default()),
                };
                SyncWorkEntry {
                    title: w.title.clone().into(),
                    author: w.author.clone().into(),
                    format_label: work_format_label(w).into(),
                    progress_percent: work_progress_percent(w),
                    has_audio: w.has_audio,
                    has_ebook: w.has_ebook,
                    has_cover,
                    cover_image,
                    cover_initials: work_initials(&w.title).into(),
                }
            })
            .collect();
        slint::ModelRc::new(slint::VecModel::from(items))
    }

    fn spawn_fetch_covers(server_url: String, token: String, work_ids: Vec<String>) {
        if work_ids.is_empty() {
            return;
        }
        let data_dir = host_state()
            .lock()
            .map(|s| s.data_dir.clone())
            .unwrap_or_default();
        runtime().spawn(async move {
            let Ok(client) = AudioniaRemoteClient::new(&server_url, Some(token)) else {
                return;
            };
            let cache_dir = if !data_dir.is_empty() {
                let dir = std::path::PathBuf::from(&data_dir).join("covers");
                let _ = std::fs::create_dir_all(&dir);
                Some(dir)
            } else {
                None
            };

            let uncached: Vec<String> = {
                let guard = host_state().lock().ok();
                work_ids
                    .into_iter()
                    .filter(|wid| {
                        guard
                            .as_ref()
                            .map(|s| !s.cover_cache.contains_key(wid))
                            .unwrap_or(true)
                    })
                    .collect()
            };
            if uncached.is_empty() {
                return;
            }

            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(6));
            let mut join_set = tokio::task::JoinSet::new();
            for work_id in uncached {
                let permit = sem.clone().acquire_owned().await;
                let Ok(permit) = permit else { continue };
                let client_c = client.clone();
                let disk_path = cache_dir
                    .as_ref()
                    .map(|d| d.join(format!("{}.img", sanitize_cache_key(&work_id))));

                join_set.spawn(async move {
                    let _permit = permit;
                    let raw_bytes = match disk_path.as_ref().and_then(|p| std::fs::read(p).ok()) {
                        Some(bytes) if !bytes.is_empty() => bytes,
                        _ => match client_c.fetch_cover_bytes(&work_id).await {
                            Ok(bytes) => {
                                if let Some(p) = &disk_path {
                                    let _ = std::fs::write(p, &bytes);
                                }
                                bytes
                            }
                            Err(_) => return None,
                        },
                    };
                    let decoded =
                        tokio::task::spawn_blocking(move || decode_cover_rgba8(&raw_bytes, 320))
                            .await
                            .ok()
                            .flatten()?;
                    Some((work_id, decoded))
                });
            }

            let mut pending_flush = 0usize;
            while let Some(res) = join_set.join_next().await {
                let Ok(Some((work_id, (w, h, rgba)))) = res else {
                    continue;
                };
                let is_active_audio = if let Ok(mut state) = host_state().lock() {
                    state
                        .cover_cache
                        .insert(work_id.clone(), (w, h, rgba.clone()));
                    state.active_audio_work_id.as_deref() == Some(work_id.as_str())
                } else {
                    false
                };

                if is_active_audio {
                    let rgba_copy = rgba;
                    with_ui(move |ui| {
                        ui.set_current_cover_image(rgba_to_slint_image(w, h, &rgba_copy));
                        ui.set_current_has_cover(true);
                    });
                }

                pending_flush += 1;
                if pending_flush >= 3 {
                    pending_flush = 0;
                    let snapshot = host_state()
                        .lock()
                        .ok()
                        .map(|s| (s.works.clone(), s.cover_cache.clone()));
                    if let Some((works, covers)) = snapshot {
                        with_ui(move |ui| {
                            ui.set_works(build_works_model(&works, &covers));
                        });
                    }
                }
            }

            if pending_flush > 0 {
                let snapshot = host_state()
                    .lock()
                    .ok()
                    .map(|s| (s.works.clone(), s.cover_cache.clone()));
                if let Some((works, covers)) = snapshot {
                    with_ui(move |ui| {
                        ui.set_works(build_works_model(&works, &covers));
                    });
                }
            }
        });
    }

    fn build_tracks_model(
        assets: &[audionia_remote::RemoteAudioAsset],
    ) -> slint::ModelRc<SyncTrackEntry> {
        let items: Vec<SyncTrackEntry> = assets
            .iter()
            .map(|a| SyncTrackEntry {
                title: a.title.clone().into(),
                format_label: a.format.to_ascii_uppercase().into(),
                duration_label: format_duration_ms(a.duration_ms as i64).into(),
            })
            .collect();
        slint::ModelRc::new(slint::VecModel::from(items))
    }

    fn build_blocks_model(blocks: &[RemoteTextBlock]) -> slint::ModelRc<SyncTextBlock> {
        let items: Vec<SyncTextBlock> = blocks
            .iter()
            .map(|b| SyncTextBlock {
                kind: b.kind.clone().into(),
                text: b.text.clone().into(),
            })
            .collect();
        slint::ModelRc::new(slint::VecModel::from(items))
    }

    fn is_ru() -> bool {
        host_state()
            .lock()
            .map(|s| s.locale == "ru")
            .unwrap_or(false)
    }

    fn set_status(msg: String) {
        with_ui(move |ui| {
            ui.set_status_message(msg.into());
        });
    }

    fn spawn_fetch_library(server_url: String, token: String, switch_to_library: bool) {
        with_ui(|ui| {
            ui.set_is_loading_library(true);
        });
        runtime().spawn(async move {
            let ru = is_ru();
            let client = match AudioniaRemoteClient::new(&server_url, Some(token)) {
                Ok(c) => c,
                Err(err) => {
                    with_ui(|ui| ui.set_is_loading_library(false));
                    set_status(if ru {
                        format!("Неверный адрес: {err}")
                    } else {
                        format!("Invalid address: {err}")
                    });
                    return;
                }
            };
            match client.list_works().await {
                Ok(works) => {
                    let count = works.len();
                    let cover_ids: Vec<String> = works
                        .iter()
                        .filter(|w| w.has_cover)
                        .map(|w| w.id.clone())
                        .collect();
                    let covers_snapshot = if let Ok(mut state) = host_state().lock() {
                        state.works = works.clone();
                        state.is_connected = true;
                        state.is_pairing = false;
                        state.cover_cache.clone()
                    } else {
                        HashMap::new()
                    };
                    let url_for_covers = server_url.clone();
                    with_ui(move |ui| {
                        ui.set_is_loading_library(false);
                        ui.set_is_connected(true);
                        ui.set_is_pairing(false);
                        ui.set_pairing_code("".into());
                        ui.set_works(build_works_model(&works, &covers_snapshot));
                        if switch_to_library {
                            ui.set_active_tab(0);
                        }
                        ui.set_status_message(
                            if ru {
                                format!("Синхронизировано книг: {count}")
                            } else {
                                format!("Synced works: {count}")
                            }
                            .into(),
                        );
                    });
                    if let Some(tok) = host_state().lock().ok().map(|s| s.device_token.clone()) {
                        spawn_fetch_covers(url_for_covers, tok, cover_ids);
                    }
                }
                Err(err) => {
                    let unauthorized =
                        matches!(err, audionia_remote::RemoteClientError::Status(401, _));
                    with_ui(move |ui| {
                        ui.set_is_loading_library(false);
                        if unauthorized {
                            ui.set_is_connected(false);
                        }
                    });
                    if unauthorized {
                        if let Ok(mut state) = host_state().lock() {
                            state.is_connected = false;
                        }
                        set_status(if ru {
                            "Токен не принят. Подключитесь заново.".to_string()
                        } else {
                            "Token rejected. Please pair again.".to_string()
                        });
                    } else {
                        set_status(if ru {
                            format!("Ошибка загрузки библиотеки: {err}")
                        } else {
                            format!("Library fetch failed: {err}")
                        });
                    }
                }
            }
        });
    }

    fn spawn_auto_reconnect() {
        let creds = host_state().lock().ok().and_then(|s| {
            if !s.server_url.trim().is_empty() && !s.device_token.trim().is_empty() {
                Some((s.server_url.clone(), s.device_token.clone()))
            } else {
                None
            }
        });
        let Some((url, token)) = creds else {
            return;
        };
        runtime().spawn(async move {
            let ru = is_ru();
            let Ok(client) = AudioniaRemoteClient::new(&url, Some(token.clone())) else {
                return;
            };
            match client.check_health().await {
                Ok(health) => {
                    let server_name = health.server_name;
                    if let Ok(mut state) = host_state().lock() {
                        state.server_name = server_name.clone();
                        state.is_connected = true;
                    }
                    with_ui(move |ui| {
                        ui.set_server_name(server_name.into());
                        ui.set_is_connected(true);
                    });
                    spawn_fetch_library(url, token, false);
                }
                Err(err) => {
                    set_status(if ru {
                        format!("ПК недоступен: {err}")
                    } else {
                        format!("PC unreachable: {err}")
                    });
                }
            }
        });
    }

    fn spawn_connect_and_pair(raw_url: String) {
        let trimmed = raw_url.trim().to_string();
        if trimmed.is_empty() {
            let ru = is_ru();
            set_status(if ru {
                "Введите адрес ПК".to_string()
            } else {
                "Enter PC address".to_string()
            });
            return;
        }

        let generation = if let Ok(mut state) = host_state().lock() {
            state.pairing_generation = state.pairing_generation.wrapping_add(1);
            state.server_url = trimmed.clone();
            state.is_pairing = true;
            state.pairing_generation
        } else {
            return;
        };

        with_ui(move |ui| {
            ui.set_is_pairing(true);
            ui.set_pairing_code("".into());
            ui.set_server_url(trimmed.clone().into());
        });

        runtime().spawn(async move {
            let ru = is_ru();
            let client = match AudioniaRemoteClient::new(&raw_url, None) {
                Ok(c) => c,
                Err(err) => {
                    with_ui(|ui| ui.set_is_pairing(false));
                    set_status(if ru {
                        format!("Неверный адрес: {err}")
                    } else {
                        format!("Invalid URL: {err}")
                    });
                    return;
                }
            };

            let normalized_url = client.base_url().to_string();
            set_status(if ru {
                format!("Проверка {normalized_url}...")
            } else {
                format!("Checking {normalized_url}...")
            });

            let health = match client.check_health().await {
                Ok(h) => h,
                Err(err) => {
                    with_ui(|ui| ui.set_is_pairing(false));
                    if let Ok(mut state) = host_state().lock() {
                        if state.pairing_generation == generation {
                            state.is_pairing = false;
                        }
                    }
                    set_status(if ru {
                        format!("Не удалось подключиться: {err}")
                    } else {
                        format!("Connection failed: {err}")
                    });
                    return;
                }
            };

            if is_generation_stale(generation) {
                return;
            }

            let server_name = health.server_name.clone();
            if let Ok(mut state) = host_state().lock() {
                state.server_url = normalized_url.clone();
                state.server_name = server_name.clone();
            }
            with_ui(move |ui| {
                ui.set_server_url(normalized_url.clone().into());
                ui.set_server_name(server_name.into());
            });

            // Generate 64-hex Pairing v3 capability
            let capability = generate_client_capability_hex();
            let input = PairingRequestInput {
                device_name: "Audionia Sync Android".to_string(),
                device_type: "android".to_string(),
                client_capability: capability.clone(),
            };

            let created = match client.submit_pairing(&input).await {
                Ok(c) => c,
                Err(err) => {
                    with_ui(|ui| ui.set_is_pairing(false));
                    if let Ok(mut state) = host_state().lock() {
                        if state.pairing_generation == generation {
                            state.is_pairing = false;
                        }
                    }
                    set_status(if ru {
                        format!("Ошибка запроса сопряжения: {err}")
                    } else {
                        format!("Pairing request failed: {err}")
                    });
                    return;
                }
            };

            if is_generation_stale(generation) {
                return;
            }

            let code = created.verification_code.clone();
            let req_id = created.request_id.clone();
            with_ui(move |ui| {
                ui.set_pairing_code(code.into());
                ui.set_status_message(
                    if ru {
                        "Подтвердите этот код в Audionia на ПК"
                    } else {
                        "Confirm this code in Audionia on your PC"
                    }
                    .into(),
                );
            });

            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if is_generation_stale(generation) {
                    return;
                }
                match client.poll_pairing(&req_id, &capability).await {
                    Ok(status) => match status.status.as_str() {
                        "approved" => {
                            let device_id = status.device_id.unwrap_or_default();
                            let device_token = status.device_token.unwrap_or_default();
                            let _ = client.ack_pairing(&req_id, &capability).await;
                            let saved_url = client.base_url().to_string();
                            save_credentials(&saved_url, &device_id, &device_token);
                            if let Ok(mut state) = host_state().lock() {
                                if state.pairing_generation == generation {
                                    state.server_url = saved_url.clone();
                                    state.device_id = device_id;
                                    state.device_token = device_token.clone();
                                    state.is_connected = true;
                                    state.is_pairing = false;
                                }
                            }
                            with_ui(|ui| {
                                ui.set_is_pairing(false);
                                ui.set_is_connected(true);
                                ui.set_pairing_code("".into());
                            });
                            spawn_fetch_library(saved_url, device_token, true);
                            return;
                        }
                        "rejected" => {
                            finish_pairing_error(
                                generation,
                                if ru {
                                    "Запрос отклонён на ПК"
                                } else {
                                    "Pairing rejected on PC"
                                },
                            );
                            return;
                        }
                        "expired" => {
                            finish_pairing_error(
                                generation,
                                if ru {
                                    "Время ожидания истекло"
                                } else {
                                    "Pairing request expired"
                                },
                            );
                            return;
                        }
                        _ => {}
                    },
                    Err(err) => {
                        set_status(if ru {
                            format!("Повтор опроса: {err}")
                        } else {
                            format!("Retrying poll: {err}")
                        });
                    }
                }
            }
        });
    }

    fn is_generation_stale(generation: u64) -> bool {
        host_state()
            .lock()
            .map(|s| s.pairing_generation != generation)
            .unwrap_or(true)
    }

    fn finish_pairing_error(generation: u64, msg: &str) {
        if let Ok(mut state) = host_state().lock() {
            if state.pairing_generation == generation {
                state.is_pairing = false;
            }
        }
        let msg_owned = msg.to_string();
        with_ui(move |ui| {
            ui.set_is_pairing(false);
            ui.set_pairing_code("".into());
            ui.set_status_message(msg_owned.into());
        });
    }

    fn spawn_push_listening_progress(force: bool) {
        let snapshot = host_state().lock().ok().and_then(|mut state| {
            let now = Instant::now();
            if !force {
                if let Some(last) = state.last_progress_push {
                    if now.duration_since(last).as_secs() < PROGRESS_PUSH_INTERVAL_SECS {
                        return None;
                    }
                }
            }
            let work_id = state.active_audio_work_id.clone()?;
            let edition_id = state.active_audio_edition_id.clone()?;
            if state.server_url.is_empty() || state.device_token.is_empty() {
                return None;
            }
            state.last_progress_push = Some(now);
            let pos = state.position_ms.max(0) as u64;
            let dur = state.duration_ms.max(0) as u64;
            let ratio = compute_progress_ratio(state.position_ms, state.duration_ms);
            Some((
                state.server_url.clone(),
                state.device_token.clone(),
                SyncListeningProgressRequest {
                    work_id,
                    edition_id,
                    position_ms: pos,
                    total_duration_ms: dur,
                    playback_speed: state.speed,
                    fraction: ratio,
                    updated_at: Utc::now(),
                },
            ))
        });

        let Some((url, token, payload)) = snapshot else {
            return;
        };

        runtime().spawn(async move {
            if let Ok(client) = AudioniaRemoteClient::new(&url, Some(token)) {
                let _ = client.push_listening_progress(&payload).await;
            }
        });
    }

    fn spawn_load_chapter(chapter_index: usize) {
        let snapshot = host_state().lock().ok().and_then(|mut state| {
            if chapter_index >= state.active_ebook_chapters.len() {
                return None;
            }
            state.active_chapter_index = chapter_index;
            let chapter = state.active_ebook_chapters[chapter_index].clone();
            let count = state.active_ebook_chapters.len();
            let work_id = state.active_ebook_work_id.clone()?;
            let edition_id = state.active_ebook_edition_id.clone()?;
            Some((
                state.server_url.clone(),
                state.device_token.clone(),
                work_id,
                edition_id,
                chapter,
                chapter_index,
                count,
            ))
        });

        let Some((url, token, work_id, edition_id, chapter, idx, count)) = snapshot else {
            return;
        };

        let chapter_title = chapter.title.clone();
        with_ui(move |ui| {
            ui.set_reader_chapter_title(chapter_title.into());
            ui.set_reader_chapter_index(idx as i32);
            ui.set_reader_chapter_count(count as i32);
        });

        runtime().spawn(async move {
            let Ok(client) = AudioniaRemoteClient::new(&url, Some(token)) else {
                return;
            };
            if let Ok(blocks) = client.list_chapter_blocks(&chapter.id).await {
                with_ui(move |ui| {
                    ui.set_reader_blocks(build_blocks_model(&blocks));
                });
            }
            let fraction = if count > 1 {
                (idx as f32 / (count - 1) as f32).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let _ = client
                .push_reading_progress(&SyncReadingProgressRequest {
                    work_id,
                    edition_id,
                    chapter_id: Some(chapter.id),
                    fraction,
                    updated_at: Utc::now(),
                })
                .await;
        });
    }

    fn start_audio_track(track_index: usize, start_position_ms: i64) {
        let info = host_state().lock().ok().and_then(|mut state| {
            let asset = state.active_audio_assets.get(track_index)?.clone();
            state.active_track_index = track_index;
            state.position_ms = start_position_ms.max(0);
            state.duration_ms = asset.duration_ms as i64;
            state.last_progress_push = None;
            let client =
                AudioniaRemoteClient::new(&state.server_url, Some(state.device_token.clone()))
                    .ok()?;
            let stream_url = client.stream_url_for_asset(&asset.asset_id);
            Some((
                stream_url,
                state.device_token.clone(),
                asset.title,
                state.server_url.clone(),
                asset.duration_ms as i64,
            ))
        });

        let Some((stream_url, token, title, _server_url, dur_ms)) = info else {
            return;
        };

        let author = host_state()
            .lock()
            .ok()
            .and_then(|s| {
                let wid = s.active_audio_work_id.as_ref()?;
                s.works
                    .iter()
                    .find(|w| &w.id == wid)
                    .map(|w| w.author.clone())
            })
            .unwrap_or_default();

        with_ui(move |ui| {
            ui.set_active_track_index(track_index as i32);
            ui.set_position_label(format_duration_ms(start_position_ms).into());
            ui.set_duration_label(format_duration_ms(dur_ms).into());
            ui.set_progress_ratio(compute_progress_ratio(start_position_ms, dur_ms));
            ui.set_is_playing(true);
        });

        load_remote_audio(&stream_url, &token, &title, &author, start_position_ms);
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
    pub extern "system" fn Java_com_audionia_tailscale_AudioniaSyncBridge_nativeInitEnvironment(
        mut env: JNIEnv,
        _class: JClass,
        data_dir: JString,
        is_dark_mode: jboolean,
        reduced_motion: jboolean,
        locale: JString,
        server_url: JString,
        device_token: JString,
        device_id: JString,
    ) {
        let dir = get_string(&mut env, &data_dir);
        let dark = is_dark_mode == JNI_TRUE;
        let reduced = reduced_motion == JNI_TRUE;
        let loc = normalize_locale(&get_string(&mut env, &locale));
        let url = get_string(&mut env, &server_url);
        let tok = get_string(&mut env, &device_token);
        let dev_id = get_string(&mut env, &device_id);
        let is_russian = loc == "ru";

        let effective_url = if url.trim().is_empty() {
            DEFAULT_SERVER_PLACEHOLDER.to_string()
        } else {
            url.trim().to_string()
        };

        if let Ok(mut state) = host_state().lock() {
            state.data_dir = dir;
            state.is_dark_mode = dark;
            state.reduced_motion = reduced;
            state.locale = loc.to_string();
            state.server_url = effective_url.clone();
            state.device_token = tok;
            state.device_id = dev_id;
        }

        with_ui(move |ui| {
            ui.set_dark_mode(dark);
            ui.set_reduced_motion(reduced);
            ui.set_is_russian(is_russian);
            ui.set_server_url(effective_url.into());
        });

        spawn_auto_reconnect();
    }

    #[no_mangle]
    pub extern "system" fn Java_com_audionia_tailscale_AudioniaSyncBridge_nativeSetWindowInsets(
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
    pub extern "system" fn Java_com_audionia_tailscale_AudioniaSyncBridge_nativeOnSystemAppearanceChanged(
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
    pub extern "system" fn Java_com_audionia_tailscale_AudioniaSyncBridge_nativeOnPlaybackStateChanged(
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
        let (was_playing, changed, effective_dur) = if let Ok(mut state) = host_state().lock() {
            let prev_playing = state.is_playing;
            let prev_sec = state.position_ms / 1000;
            let prev_dur = state.duration_ms;
            let prev_speed = state.speed;
            state.is_playing = playing;
            state.position_ms = pos;
            if dur > 0 {
                state.duration_ms = dur;
            }
            state.speed = clamped_speed;
            let ui_changed = prev_playing != playing
                || (pos / 1000) != prev_sec
                || state.duration_ms != prev_dur
                || (clamped_speed - prev_speed).abs() > 0.005;
            (prev_playing, ui_changed, state.duration_ms)
        } else {
            (false, true, dur)
        };

        if playing {
            spawn_push_listening_progress(false);
        } else if was_playing {
            spawn_push_listening_progress(true);
        }

        if !changed {
            return;
        }

        let ratio = compute_progress_ratio(pos, effective_dur);
        let pos_label = format_duration_ms(pos);
        let dur_label = format_duration_ms(effective_dur);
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
            eprintln!("Audionia Sync failed to initialize Slint Android backend: {err}");
            return;
        }

        let ui = match MobileSyncApp::new() {
            Ok(ui) => ui,
            Err(err) => {
                ACTIVITY_PTR.store(std::ptr::null_mut(), Ordering::Release);
                eprintln!("Audionia Sync failed to create MobileSyncApp UI: {err}");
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
            ui.set_server_url(state.server_url.clone().into());
            ui.set_server_name(state.server_name.clone().into());
            ui.set_is_connected(state.is_connected);
            if !state.works.is_empty() {
                ui.set_works(build_works_model(&state.works, &state.cover_cache));
            }
        }

        ui.on_connect_server(move |url| {
            spawn_connect_and_pair(url.to_string());
        });

        ui.on_disconnect_server(move || {
            dispatch_audio_command("stop", 0, 0.0);
            clear_credentials();
            if let Ok(mut state) = host_state().lock() {
                state.pairing_generation = state.pairing_generation.wrapping_add(1);
                state.device_id.clear();
                state.device_token.clear();
                state.is_connected = false;
                state.is_pairing = false;
                state.works.clear();
                state.cover_cache.clear();
                state.is_playing = false;
            }
            let ru = is_ru();
            with_ui(move |ui| {
                ui.set_is_connected(false);
                ui.set_is_pairing(false);
                ui.set_pairing_code("".into());
                ui.set_server_name("".into());
                ui.set_works(build_works_model(&[], &HashMap::new()));
                ui.set_current_has_cover(false);
                ui.set_is_playing(false);
                ui.set_status_message(
                    if ru {
                        "Отключено от ПК"
                    } else {
                        "Disconnected from PC"
                    }
                    .into(),
                );
            });
        });

        ui.on_refresh_library(move || {
            let creds = host_state().lock().ok().and_then(|s| {
                if !s.server_url.is_empty() && !s.device_token.is_empty() {
                    Some((s.server_url.clone(), s.device_token.clone()))
                } else {
                    None
                }
            });
            if let Some((url, token)) = creds {
                spawn_fetch_library(url, token, false);
            }
        });

        let ui_weak = ui.as_weak();
        ui.on_open_work_audio(move |idx| {
            if idx < 0 {
                return;
            }
            let work = host_state()
                .lock()
                .ok()
                .and_then(|s| s.works.get(idx as usize).cloned());
            let Some(work) = work else {
                return;
            };
            if work.audio_assets.is_empty() {
                let ru = is_ru();
                set_status(if ru {
                    "У этой книги нет аудиофайлов".to_string()
                } else {
                    "No audio assets in this work".to_string()
                });
                return;
            }
            let start_pos = work.listening_position_ms as i64;
            let assets = work.audio_assets.clone();
            let (cached_cover, cover_fetch_creds) = if let Ok(mut state) = host_state().lock() {
                state.active_audio_work_id = Some(work.id.clone());
                state.active_audio_edition_id = work.audio_edition_id.clone();
                state.active_audio_assets = assets.clone();
                state.active_track_index = 0;
                let cached = state.cover_cache.get(&work.id).cloned();
                let creds = if cached.is_none()
                    && work.has_cover
                    && !state.server_url.is_empty()
                    && !state.device_token.is_empty()
                {
                    Some((state.server_url.clone(), state.device_token.clone()))
                } else {
                    None
                };
                (cached, creds)
            } else {
                (None, None)
            };
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_current_title(work.title.clone().into());
                ui.set_current_author(work.author.clone().into());
                ui.set_current_cover_initials(work_initials(&work.title).into());
                if let Some((cw, ch, rgba)) = cached_cover {
                    ui.set_current_cover_image(rgba_to_slint_image(cw, ch, &rgba));
                    ui.set_current_has_cover(true);
                } else {
                    ui.set_current_has_cover(false);
                }
                ui.set_track_entries(build_tracks_model(&assets));
                ui.set_active_tab(1);
            }
            if let Some((url, tok)) = cover_fetch_creds {
                spawn_fetch_covers(url, tok, vec![work.id.clone()]);
            }
            start_audio_track(0, start_pos);
        });

        ui.on_select_track(move |idx| {
            if idx >= 0 {
                start_audio_track(idx as usize, 0);
            }
        });

        let ui_weak = ui.as_weak();
        ui.on_open_work_ebook(move |idx| {
            if idx < 0 {
                return;
            }
            let work = host_state()
                .lock()
                .ok()
                .and_then(|s| s.works.get(idx as usize).cloned());
            let Some(work) = work else {
                return;
            };
            let Some(edition_id) = work.ebook_edition_id.clone() else {
                return;
            };
            let creds = host_state().lock().ok().map(|mut s| {
                s.active_ebook_work_id = Some(work.id.clone());
                s.active_ebook_edition_id = Some(edition_id.clone());
                s.active_ebook_chapters.clear();
                s.active_chapter_index = 0;
                (s.server_url.clone(), s.device_token.clone())
            });
            let Some((url, token)) = creds else {
                return;
            };
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_reader_work_title(work.title.clone().into());
                ui.set_reader_chapter_title("".into());
                ui.set_reader_blocks(build_blocks_model(&[]));
                ui.set_active_tab(2);
            }
            runtime().spawn(async move {
                let Ok(client) = AudioniaRemoteClient::new(&url, Some(token)) else {
                    return;
                };
                if let Ok(chapters) = client.list_chapters(&edition_id).await {
                    if let Ok(mut state) = host_state().lock() {
                        state.active_ebook_chapters = chapters.clone();
                        state.active_chapter_index = 0;
                    }
                    if !chapters.is_empty() {
                        spawn_load_chapter(0);
                    }
                }
            });
        });

        ui.on_reader_prev_chapter(move || {
            let idx = host_state()
                .lock()
                .map(|s| s.active_chapter_index)
                .unwrap_or(0);
            if idx > 0 {
                spawn_load_chapter(idx - 1);
            }
        });

        ui.on_reader_next_chapter(move || {
            let (idx, len) = host_state()
                .lock()
                .map(|s| (s.active_chapter_index, s.active_ebook_chapters.len()))
                .unwrap_or((0, 0));
            if idx + 1 < len {
                spawn_load_chapter(idx + 1);
            }
        });

        let ui_weak = ui.as_weak();
        ui.on_reader_font_smaller(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let next = (ui.get_reader_font_size() - 2).max(12);
                ui.set_reader_font_size(next);
            }
        });

        let ui_weak = ui.as_weak();
        ui.on_reader_font_larger(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let next = (ui.get_reader_font_size() + 2).min(28);
                ui.set_reader_font_size(next);
            }
        });

        let ui_weak = ui.as_weak();
        ui.on_toggle_playback(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let next = !ui.get_is_playing();
                ui.set_is_playing(next);
                if !next {
                    spawn_push_listening_progress(true);
                }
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
                    ui.set_progress_ratio(compute_progress_ratio(
                        state.position_ms,
                        state.duration_ms,
                    ));
                }
                dispatch_audio_command("seek_relative", delta_ms, 0.0);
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
                if let Ok(mut state) = host_state().lock() {
                    state.locale = next_locale.to_string();
                }
                save_locale_preference(next_locale);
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
    fn exposes_sync_identity() {
        assert_eq!(
            platform_identity(),
            ("Audionia Sync", "com.audionia.tailscale")
        );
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
        assert_eq!(clamp_inset_dp(28.5), 28.5);
        assert_eq!(clamp_inset_dp(-5.0), 0.0);
        assert_eq!(clamp_inset_dp(250.0), 160.0);
        assert_eq!(clamp_inset_dp(f32::NAN), 0.0);
        assert_eq!(clamp_inset_dp(f32::INFINITY), 0.0);
    }

    #[test]
    fn formats_duration_labels() {
        assert_eq!(format_duration_ms(0), "00:00");
        assert_eq!(format_duration_ms(-500), "00:00");
        assert_eq!(format_duration_ms(65_000), "01:05");
        assert_eq!(format_duration_ms(3_723_000), "01:02:03");
    }

    #[test]
    fn generates_64_char_hex_capability() {
        let cap1 = generate_client_capability_hex();
        let cap2 = generate_client_capability_hex();
        assert_eq!(cap1.len(), 64);
        assert!(cap1.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(cap1, cap2);
    }

    #[test]
    fn computes_progress_ratio_safely() {
        assert_eq!(compute_progress_ratio(0, 0), 0.0);
        assert_eq!(compute_progress_ratio(500, 0), 0.0);
        assert_eq!(compute_progress_ratio(500, -100), 0.0);
        assert_eq!(compute_progress_ratio(-50, 1000), 0.0);
        assert!((compute_progress_ratio(250, 1000) - 0.25).abs() < 1e-6);
        assert_eq!(compute_progress_ratio(2000, 1000), 1.0);
    }

    #[test]
    fn computes_initials_for_latin_and_cyrillic() {
        assert_eq!(work_initials("The Last Wish"), "TL");
        assert_eq!(work_initials("Последнее желание"), "ПЖ");
        assert_eq!(work_initials("Dune"), "D");
        assert_eq!(work_initials("   "), "AU");
    }

    #[test]
    fn sanitizes_cover_cache_keys() {
        assert_eq!(sanitize_cache_key("abc-123_def"), "abc-123_def");
        assert_eq!(sanitize_cache_key("../../etc/passwd"), "etcpasswd");
        assert_eq!(sanitize_cache_key("..."), "cover");
    }

    #[test]
    fn decodes_and_resizes_png_cover_bytes() {
        let mut img = image::RgbaImage::new(8, 4);
        img.put_pixel(0, 0, image::Rgba([200, 120, 60, 255]));
        let mut png_bytes = Vec::new();
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .unwrap();

        let (w, h, rgba) = decode_cover_rgba8(&png_bytes, 320).unwrap();
        assert_eq!((w, h), (8, 4));
        assert_eq!(rgba.len(), 8 * 4 * 4);
        assert_eq!(&rgba[0..4], &[200, 120, 60, 255]);

        let (sw, sh, _) = decode_cover_rgba8(&png_bytes, 4).unwrap();
        assert!(sw <= 4 && sh <= 4);
        assert!(decode_cover_rgba8(b"not an image", 320).is_none());
    }
}
