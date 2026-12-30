use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HealthResponse {
    pub app: String,
    pub version: String,
    pub server_id: String,
    pub server_name: String,
    pub tailscale_ip: Option<String>,
    pub lan_ips: Vec<String>,
    pub port: u16,
    pub pairing_v3: bool,
    pub works_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairingRequestInput {
    pub device_name: String,
    pub device_type: String,
    /// 64-character hex capability owned by the client so only the requester
    /// can retrieve its approved bearer token.
    pub client_capability: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairingRequestCreated {
    pub request_id: String,
    pub verification_code: String,
    pub expires_at: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairingRequestStatus {
    pub request_id: String,
    /// `"pending"`, `"approved"`, `"rejected"`, or `"expired"`
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingPairingItem {
    pub request_id: String,
    pub device_name: String,
    pub device_type: String,
    pub verification_code: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairedDevice {
    pub id: String,
    pub name: String,
    pub device_type: String,
    pub created_at: String,
    pub last_seen_at: Option<String>,
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RemoteAudioAsset {
    pub asset_id: String,
    pub title: String,
    pub format: String,
    pub duration_ms: u64,
    pub sequence_index: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RemoteWorkSummary {
    pub id: String,
    pub title: String,
    pub author: String,
    pub series_label: String,
    pub has_ebook: bool,
    pub has_audio: bool,
    pub has_cover: bool,
    pub reading_fraction: f32,
    pub listening_fraction: f32,
    pub listening_position_ms: u64,
    pub total_duration_ms: u64,
    pub ebook_edition_id: Option<String>,
    pub audio_edition_id: Option<String>,
    #[serde(default)]
    pub audio_assets: Vec<RemoteAudioAsset>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteChapterSummary {
    pub id: String,
    pub chapter_index: i32,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteTextBlock {
    pub id: String,
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SyncListeningProgressRequest {
    pub work_id: String,
    pub edition_id: String,
    pub position_ms: u64,
    pub total_duration_ms: u64,
    pub playback_speed: f32,
    pub fraction: f32,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SyncReadingProgressRequest {
    pub work_id: String,
    pub edition_id: String,
    pub chapter_id: Option<String>,
    pub fraction: f32,
    pub updated_at: DateTime<Utc>,
}
