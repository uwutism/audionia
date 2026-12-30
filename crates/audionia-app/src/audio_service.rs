use std::path::{Path, PathBuf};

use audionia_audio::{
    AudioChapterMarker, AudioError, AudiobookPlayer, AudiobookSource, NullOutputSink, PlaybackSpeed,
};
use audionia_db::Database;
use audionia_domain::{AudioChapter, EditionId, ListeningProgress};

use crate::{AppError, ProgressService};

/// Facade over the audio engine so presentation crates never import decoders directly.
pub struct AudioService<'a> {
    db: &'a Database,
}

impl<'a> AudioService<'a> {
    pub(crate) fn new(db: &'a Database) -> Self {
        Self { db }
    }

    pub fn create_default_player(&self) -> Result<AudiobookPlayer, AppError> {
        Ok(AudiobookPlayer::with_default_output()?)
    }

    pub fn create_headless_player(&self) -> AudiobookPlayer {
        AudiobookPlayer::new(Box::new(NullOutputSink::new()))
    }

    pub fn validate_speed(&self, speed: f32) -> Result<PlaybackSpeed, AppError> {
        Ok(PlaybackSpeed::new(speed)?)
    }

    pub fn load_source(
        &self,
        player: &AudiobookPlayer,
        source: AudiobookSource,
    ) -> Result<(), AppError> {
        Ok(player.load(source)?)
    }

    /// Builds an `AudiobookSource` from ordered `MediaAsset` and `AudioChapter` records in SQLite.
    /// Supports both single-file audiobooks (with chapter markers) and multi-file folders.
    pub async fn build_audiobook_source(
        &self,
        edition_id: EditionId,
    ) -> Result<(AudiobookSource, Vec<AudioChapter>), AppError> {
        let assets = self.db.list_media_assets_for_edition(edition_id).await?;
        if assets.is_empty() {
            return Err(AppError::Audio(AudioError::Unsupported(format!(
                "no media assets found for audiobook edition {edition_id}"
            ))));
        }

        let audio_chapters = self.db.list_audio_chapters_for_edition(edition_id).await?;

        let source = if assets.len() == 1 {
            let markers = audio_chapters
                .iter()
                .enumerate()
                .map(|(idx, ch)| AudioChapterMarker {
                    index: idx,
                    title: ch.title.clone(),
                    start_ms: ch.start_ms,
                    end_ms: (ch.end_ms > ch.start_ms).then_some(ch.end_ms),
                })
                .collect();
            AudiobookSource::SingleFile {
                path: PathBuf::from(&assets[0].file_path),
                chapters: markers,
            }
        } else {
            let mut files = Vec::with_capacity(assets.len());
            let mut chapter_titles = Vec::with_capacity(assets.len());

            for (idx, asset) in assets.iter().enumerate() {
                let path = PathBuf::from(&asset.file_path);
                let title = audio_chapters
                    .iter()
                    .find(|ch| ch.media_asset_id == Some(asset.id))
                    .or_else(|| audio_chapters.get(idx))
                    .map(|ch| ch.title.clone())
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| fallback_track_title(&path, idx));
                files.push(path);
                chapter_titles.push(title);
            }

            AudiobookSource::MultiFile {
                files,
                chapter_titles,
            }
        };

        Ok((source, audio_chapters))
    }

    /// Saves listening progress through `ProgressService`, never overwriting `ReadingProgress`.
    pub async fn save_listening_position(
        &self,
        progress: ListeningProgress,
    ) -> Result<(), AppError> {
        ProgressService { db: self.db }
            .record_listening(progress)
            .await
    }
}

fn fallback_track_title(path: &Path, index: usize) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("Track {}", index + 1))
}
