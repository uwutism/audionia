use thiserror::Error;

#[derive(Debug, Error)]
pub enum DomainError {
    #[error("invalid identifier: {0}")]
    InvalidId(String),
    #[error("invalid progress fraction {0}; expected 0.0..=1.0")]
    InvalidFraction(f32),
    #[error("invalid confidence score {0}; expected 0.0..=1.0")]
    InvalidConfidence(f32),
    #[error("invalid playback speed {0}; expected 0.5..=3.0")]
    InvalidPlaybackSpeed(f32),
    #[error("edition {edition_id} is not compatible with {expected}")]
    IncompatibleEdition {
        edition_id: String,
        expected: &'static str,
    },
    #[error("validation error: {0}")]
    Validation(String),
}
