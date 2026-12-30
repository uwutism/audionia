use std::path::Path;

use audionia_domain::DomainError;
use thiserror::Error;

pub mod player;
pub mod symphonia_decoder;
pub mod time_stretch;

#[cfg(not(target_os = "android"))]
pub use player::RodioOutputSink;
pub use player::{
    AudioChapterMarker, AudioOutputSink, AudiobookPlayer, AudiobookSource, NullOutputSink,
    PlaybackSnapshot,
};
pub use symphonia_decoder::SymphoniaDecoder;
pub use time_stretch::WsolaTimeStretcher;

pub const MIN_PLAYBACK_SPEED: f32 = 0.5;
pub const MAX_PLAYBACK_SPEED: f32 = 3.0;
pub const DEFAULT_SEEK_BACK_MS: u64 = 15_000;
pub const DEFAULT_SEEK_FORWARD_MS: u64 = 30_000;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("unsupported codec or container: {0}")]
    Unsupported(String),
    #[error("decode error: {0}")]
    Decode(String),
    #[error("seek error: {0}")]
    Seek(String),
    #[error("domain error: {0}")]
    Domain(#[from] DomainError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackState {
    Stopped,
    Loading,
    Playing,
    Paused,
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormatInfo {
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub duration_ms: u64,
}

#[derive(Debug, Clone)]
pub struct AudioPacket {
    pub samples_interleaved: Vec<f32>,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub timestamp_ms: u64,
}

/// Pluggable decoder abstraction so codecs can be replaced independently of the UI and player.
pub trait AudioDecoder: Send {
    fn open(&mut self, path: &Path) -> Result<AudioFormatInfo, AudioError>;
    fn decode_next_packet(&mut self) -> Result<Option<AudioPacket>, AudioError>;
    fn seek_ms(&mut self, position_ms: u64) -> Result<u64, AudioError>;
    fn format_info(&self) -> Option<AudioFormatInfo>;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackSpeed(f32);

impl PlaybackSpeed {
    pub fn new(speed: f32) -> Result<Self, DomainError> {
        if !speed.is_finite() || !(MIN_PLAYBACK_SPEED..=MAX_PLAYBACK_SPEED).contains(&speed) {
            return Err(DomainError::InvalidPlaybackSpeed(speed));
        }
        Ok(Self(speed))
    }

    pub fn clamped(speed: f32) -> Self {
        if !speed.is_finite() {
            return Self(1.0);
        }
        Self(speed.clamp(MIN_PLAYBACK_SPEED, MAX_PLAYBACK_SPEED))
    }

    pub const fn value(self) -> f32 {
        self.0
    }
}

impl Default for PlaybackSpeed {
    fn default() -> Self {
        Self(1.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepTimerSpec {
    Off,
    Minutes(u32),
    EndOfChapter,
}

/// Computes a clamped target seek position for relative backward/forward jumps.
pub fn compute_seek_target_ms(current_ms: u64, delta_ms: i64, duration_ms: u64) -> u64 {
    let target = if delta_ms >= 0 {
        current_ms.saturating_add(delta_ms as u64)
    } else {
        current_ms.saturating_sub(delta_ms.unsigned_abs())
    };
    target.min(duration_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_speed_validates_and_clamps() {
        assert!(PlaybackSpeed::new(1.5).is_ok());
        assert!(PlaybackSpeed::new(0.4).is_err());
        assert!(PlaybackSpeed::new(3.5).is_err());
        assert!(PlaybackSpeed::new(f32::NAN).is_err());
        assert_eq!(PlaybackSpeed::clamped(0.1).value(), MIN_PLAYBACK_SPEED);
        assert_eq!(PlaybackSpeed::clamped(5.0).value(), MAX_PLAYBACK_SPEED);
        assert_eq!(PlaybackSpeed::clamped(f32::INFINITY).value(), 1.0);
    }

    #[test]
    fn relative_seek_clamps_to_track_bounds() {
        assert_eq!(
            compute_seek_target_ms(10_000, -(DEFAULT_SEEK_BACK_MS as i64), 60_000),
            0
        );
        assert_eq!(
            compute_seek_target_ms(40_000, DEFAULT_SEEK_FORWARD_MS as i64, 60_000),
            60_000
        );
        assert_eq!(
            compute_seek_target_ms(20_000, DEFAULT_SEEK_FORWARD_MS as i64, 60_000),
            50_000
        );
    }
}
