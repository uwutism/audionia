use serde::{Deserialize, Serialize};

use crate::stage8::ShortcutBindings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemeMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReaderTheme {
    #[default]
    Light,
    Dark,
    Sepia,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionPreference {
    #[default]
    System,
    Normal,
    Reduced,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReaderSettings {
    pub theme: ReaderTheme,
    pub font_family: String,
    pub font_size_px: f32,
    pub line_height: f32,
    pub horizontal_margin_px: f32,
    pub max_text_width_px: f32,
}

impl Default for ReaderSettings {
    fn default() -> Self {
        Self {
            theme: ReaderTheme::Light,
            font_family: "Georgia".to_string(),
            font_size_px: 18.0,
            line_height: 1.65,
            horizontal_margin_px: 32.0,
            max_text_width_px: 720.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioSettings {
    pub default_speed: f32,
    pub seek_back_seconds: u32,
    pub seek_forward_seconds: u32,
    pub pause_on_disconnect: bool,
    pub auto_rewind_after_pause_sec: u32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            default_speed: 1.0,
            seek_back_seconds: 15,
            seek_forward_seconds: 30,
            pause_on_disconnect: true,
            auto_rewind_after_pause_sec: 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncSettings {
    pub auto_sync_on_import: bool,
    pub auto_scroll_while_listening: bool,
    pub minimum_confidence_for_auto_jump: f32,
    pub preferred_language: Option<String>,
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            auto_sync_on_import: false,
            auto_scroll_while_listening: true,
            minimum_confidence_for_auto_jump: 0.55,
            preferred_language: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApplicationSettings {
    pub theme_mode: ThemeMode,
    pub motion_preference: MotionPreference,
    pub locale: String,
    pub reader: ReaderSettings,
    pub audio: AudioSettings,
    pub sync: SyncSettings,
    #[serde(default)]
    pub shortcuts: ShortcutBindings,
}

impl Default for ApplicationSettings {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::System,
            motion_preference: MotionPreference::System,
            locale: "en".to_string(),
            reader: ReaderSettings::default(),
            audio: AudioSettings::default(),
            sync: SyncSettings::default(),
            shortcuts: ShortcutBindings::default(),
        }
    }
}
