use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use audionia_domain::{ChapterId, EditionId, SyncGranularity, SyncMappingId, SyncSegment, WorkId};
use thiserror::Error;

pub mod align;
pub mod asr;
pub mod normalize;
pub mod providers;

pub use align::{
    align_transcript_to_chapters, AlignmentMetrics, AlignmentOutput, TranscriptSegment,
};
pub use asr::{parse_srt, parse_whisper_json, AsrTranscriber, WhisperCliTranscriber};
pub use normalize::{
    normalize_for_alignment, normalize_for_alignment_with_lang, split_sentences_with_offsets,
    SentenceSpan,
};
pub use providers::{
    create_manual_override, merge_with_manual_overrides, AsrAlignmentSyncProvider,
    MetadataSyncProvider,
};

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("synchronization cancelled")]
    Cancelled,
    #[error("no sync provider registered for id: {0}")]
    ProviderNotFound(String),
    #[error("provider failed: {0}")]
    Provider(String),
}

#[derive(Debug, Clone)]
pub struct SyncChapterInput {
    pub chapter_id: ChapterId,
    pub chapter_index: i32,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct SyncRequest {
    pub mapping_id: SyncMappingId,
    pub work_id: WorkId,
    pub ebook_edition_id: EditionId,
    pub audio_edition_id: EditionId,
    pub language: Option<String>,
    pub chapters: Vec<SyncChapterInput>,
    pub audio_paths: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct SyncResult {
    pub provider_id: String,
    pub model_version: Option<String>,
    pub granularity: SyncGranularity,
    pub overall_confidence: f32,
    pub segments: Vec<SyncSegment>,
}

/// Extensible synchronization backend contract implemented by metadata, ASR,
/// forced-alignment, and manual-correction providers.
pub trait SyncProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    fn supported_granularity(&self) -> SyncGranularity;
    fn align(&self, request: &SyncRequest, cancel: &AtomicBool) -> Result<SyncResult, SyncError>;
}

pub struct SyncEngine {
    providers: Vec<Arc<dyn SyncProvider>>,
}

impl SyncEngine {
    pub fn new() -> Self {
        Self {
            providers: Vec::new(),
        }
    }

    pub fn register_provider(&mut self, provider: Arc<dyn SyncProvider>) {
        self.providers.push(provider);
    }

    pub fn provider_ids(&self) -> Vec<&'static str> {
        self.providers.iter().map(|p| p.id()).collect()
    }

    pub fn run(
        &self,
        provider_id: &str,
        request: &SyncRequest,
        cancel: &AtomicBool,
    ) -> Result<SyncResult, SyncError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(SyncError::Cancelled);
        }
        let provider = self
            .providers
            .iter()
            .find(|p| p.id() == provider_id)
            .ok_or_else(|| SyncError::ProviderNotFound(provider_id.to_string()))?;
        provider.align(request, cancel)
    }
}

impl Default for SyncEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizer_handles_punctuation_and_cyrillic_yo() {
        assert_eq!(
            normalize_for_alignment("«Ёлка,   зажглась!»"),
            "елка зажглась"
        );
        assert_eq!(
            normalize_for_alignment("Hello, world!  It's 1984."),
            "hello world it s 1984"
        );
    }

    #[test]
    fn sentence_splitter_preserves_offsets() {
        let text = "First sentence. Second sentence! Третье предложение.";
        let spans = split_sentences_with_offsets(text);
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].text, "First sentence.");
        assert_eq!(spans[0].char_start, 0);
        assert_eq!(spans[1].normalized, "second sentence");
        assert_eq!(spans[2].normalized, "третье предложение");
        assert!(spans[2].char_start > spans[1].char_start);
    }
}
