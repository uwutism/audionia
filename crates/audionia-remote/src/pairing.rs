use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

use crate::protocol::{
    PairedDevice, PairingRequestCreated, PairingRequestInput, PairingRequestStatus,
    PendingPairingItem,
};

const MAX_PENDING_REQUESTS: usize = 25;
const PENDING_TTL_SECS: i64 = 300;
const DEVICES_FILE_NAME: &str = "devices.json";

#[derive(Debug, Error)]
pub enum PairingError {
    #[error("invalid client capability: expected 64 hex characters")]
    InvalidCapability,
    #[error("too many pending pairing requests")]
    TooManyPending,
    #[error("pairing request not found")]
    NotFound,
    #[error("pairing request expired")]
    Expired,
    #[error("unauthorized pairing capability")]
    Unauthorized,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredDeviceRecord {
    id: String,
    name: String,
    device_type: String,
    token_sha256: String,
    created_at: String,
    last_seen_at: Option<String>,
    revoked_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedPairingState {
    server_id: String,
    server_name: String,
    devices: Vec<StoredDeviceRecord>,
}

#[derive(Debug, Clone)]
enum PendingState {
    Pending,
    Approved {
        device_id: String,
        /// Plaintext token held strictly in memory until polled/acked once.
        pending_token: Option<String>,
    },
    Rejected,
}

#[derive(Debug, Clone)]
struct PendingRequest {
    id: String,
    device_name: String,
    device_type: String,
    capability_sha256: String,
    verification_code: String,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    state: PendingState,
}

struct Inner {
    persisted: PersistedPairingState,
    pending: HashMap<String, PendingRequest>,
}

/// Manages server identity, temporary pairing requests, and SHA-256-hashed device tokens.
pub struct PairingStore {
    file_path: PathBuf,
    revision: AtomicU64,
    inner: Mutex<Inner>,
}

impl PairingStore {
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    fn bump_revision(&self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    pub fn open(data_dir: &Path) -> Result<Self, PairingError> {
        let dir = data_dir.join("tailscale");
        std::fs::create_dir_all(&dir)?;
        let file_path = dir.join(DEVICES_FILE_NAME);
        let persisted = if file_path.is_file() {
            let raw = std::fs::read_to_string(&file_path)?;
            serde_json::from_str::<PersistedPairingState>(&raw).unwrap_or_else(|_| default_state())
        } else {
            let s = default_state();
            let raw = serde_json::to_string_pretty(&s)?;
            std::fs::write(&file_path, raw)?;
            s
        };

        Ok(Self {
            file_path,
            revision: AtomicU64::new(1),
            inner: Mutex::new(Inner {
                persisted,
                pending: HashMap::new(),
            }),
        })
    }

    pub fn server_identity(&self) -> (String, String) {
        let guard = self.inner.lock().expect("pairing store lock");
        (
            guard.persisted.server_id.clone(),
            guard.persisted.server_name.clone(),
        )
    }

    pub fn submit_request(
        &self,
        input: PairingRequestInput,
    ) -> Result<PairingRequestCreated, PairingError> {
        let cap = input.client_capability.trim();
        if !is_valid_hex_64(cap) {
            return Err(PairingError::InvalidCapability);
        }
        let device_name = {
            let trimmed = input.device_name.trim();
            if trimmed.is_empty() {
                "Android Device".to_string()
            } else {
                trimmed.chars().take(80).collect()
            }
        };
        let device_type = {
            let trimmed = input.device_type.trim();
            if trimmed.is_empty() {
                "android".to_string()
            } else {
                trimmed.chars().take(24).collect()
            }
        };

        let mut guard = self.inner.lock().expect("pairing store lock");
        prune_expired(&mut guard.pending, Utc::now());

        let active_pending = guard
            .pending
            .values()
            .filter(|r| matches!(r.state, PendingState::Pending))
            .count();
        if active_pending >= MAX_PENDING_REQUESTS {
            return Err(PairingError::TooManyPending);
        }

        let now = Utc::now();
        let expires_at = now + Duration::seconds(PENDING_TTL_SECS);
        let id = Uuid::new_v4().to_string();
        let code = generate_verification_code();
        guard.pending.insert(
            id.clone(),
            PendingRequest {
                id: id.clone(),
                device_name,
                device_type,
                capability_sha256: sha256_hex(cap),
                verification_code: code.clone(),
                created_at: now,
                expires_at,
                state: PendingState::Pending,
            },
        );

        self.bump_revision();
        Ok(PairingRequestCreated {
            request_id: id,
            verification_code: code,
            expires_at: expires_at.to_rfc3339(),
            status: "pending".to_string(),
        })
    }

    pub fn list_pending(&self) -> Vec<PendingPairingItem> {
        let mut guard = self.inner.lock().expect("pairing store lock");
        prune_expired(&mut guard.pending, Utc::now());
        let mut out: Vec<PendingPairingItem> = guard
            .pending
            .values()
            .filter(|r| matches!(r.state, PendingState::Pending))
            .map(|r| PendingPairingItem {
                request_id: r.id.clone(),
                device_name: r.device_name.clone(),
                device_type: r.device_type.clone(),
                verification_code: r.verification_code.clone(),
                created_at: r.created_at.to_rfc3339(),
            })
            .collect();
        out.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        out
    }

    pub fn approve_request(&self, request_id: &str) -> Result<PairedDevice, PairingError> {
        let mut guard = self.inner.lock().expect("pairing store lock");
        let now = Utc::now();
        prune_expired(&mut guard.pending, now);

        let (device_name, device_type) = {
            let req = guard
                .pending
                .get(request_id)
                .ok_or(PairingError::NotFound)?;
            if req.expires_at < now {
                return Err(PairingError::Expired);
            }
            if !matches!(req.state, PendingState::Pending) {
                return Err(PairingError::NotFound);
            }
            (req.device_name.clone(), req.device_type.clone())
        };

        let device_id = Uuid::new_v4().to_string();
        let token = generate_device_token();
        let created_at = now.to_rfc3339();
        let record = StoredDeviceRecord {
            id: device_id.clone(),
            name: device_name.clone(),
            device_type: device_type.clone(),
            token_sha256: sha256_hex(&token),
            created_at: created_at.clone(),
            last_seen_at: None,
            revoked_at: None,
        };
        guard.persisted.devices.push(record);
        save_persisted(&self.file_path, &guard.persisted)?;

        if let Some(req) = guard.pending.get_mut(request_id) {
            req.state = PendingState::Approved {
                device_id: device_id.clone(),
                pending_token: Some(token),
            };
        }

        self.bump_revision();
        Ok(PairedDevice {
            id: device_id,
            name: device_name,
            device_type,
            created_at,
            last_seen_at: None,
            revoked_at: None,
        })
    }

    pub fn reject_request(&self, request_id: &str) -> Result<(), PairingError> {
        let mut guard = self.inner.lock().expect("pairing store lock");
        let req = guard
            .pending
            .get_mut(request_id)
            .ok_or(PairingError::NotFound)?;
        req.state = PendingState::Rejected;
        self.bump_revision();
        Ok(())
    }

    pub fn poll_request_status(
        &self,
        request_id: &str,
        client_capability: &str,
    ) -> Result<PairingRequestStatus, PairingError> {
        let cap = client_capability.trim();
        if !is_valid_hex_64(cap) {
            return Err(PairingError::Unauthorized);
        }
        let mut guard = self.inner.lock().expect("pairing store lock");
        let now = Utc::now();
        let req = guard
            .pending
            .get_mut(request_id)
            .ok_or(PairingError::NotFound)?;

        if req.capability_sha256 != sha256_hex(cap) {
            return Err(PairingError::Unauthorized);
        }
        if req.expires_at < now && matches!(req.state, PendingState::Pending) {
            return Ok(PairingRequestStatus {
                request_id: req.id.clone(),
                status: "expired".to_string(),
                device_id: None,
                device_token: None,
            });
        }

        match &req.state {
            PendingState::Pending => Ok(PairingRequestStatus {
                request_id: req.id.clone(),
                status: "pending".to_string(),
                device_id: None,
                device_token: None,
            }),
            PendingState::Rejected => Ok(PairingRequestStatus {
                request_id: req.id.clone(),
                status: "rejected".to_string(),
                device_id: None,
                device_token: None,
            }),
            PendingState::Approved {
                device_id,
                pending_token,
            } => Ok(PairingRequestStatus {
                request_id: req.id.clone(),
                status: "approved".to_string(),
                device_id: Some(device_id.clone()),
                device_token: pending_token.clone(),
            }),
        }
    }

    pub fn ack_request(
        &self,
        request_id: &str,
        client_capability: &str,
    ) -> Result<(), PairingError> {
        let cap = client_capability.trim();
        if !is_valid_hex_64(cap) {
            return Err(PairingError::Unauthorized);
        }
        let mut guard = self.inner.lock().expect("pairing store lock");
        let req = guard
            .pending
            .get(request_id)
            .ok_or(PairingError::NotFound)?;
        if req.capability_sha256 != sha256_hex(cap) {
            return Err(PairingError::Unauthorized);
        }
        guard.pending.remove(request_id);
        self.bump_revision();
        Ok(())
    }

    pub fn validate_bearer_token(&self, token: &str) -> Option<String> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return None;
        }
        let hash = sha256_hex(trimmed);
        let now = Utc::now();
        let mut guard = self.inner.lock().expect("pairing store lock");
        let mut matched_id = None;
        let mut should_persist = false;
        for dev in &mut guard.persisted.devices {
            if dev.revoked_at.is_none() && dev.token_sha256 == hash {
                let stale = dev
                    .last_seen_at
                    .as_deref()
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|dt| (now - dt.with_timezone(&Utc)).num_seconds() >= 60)
                    .unwrap_or(true);
                if stale {
                    dev.last_seen_at = Some(now.to_rfc3339());
                    should_persist = true;
                }
                matched_id = Some(dev.id.clone());
                break;
            }
        }
        if should_persist {
            let _ = save_persisted(&self.file_path, &guard.persisted);
            self.bump_revision();
        }
        matched_id
    }

    pub fn list_devices(&self) -> Vec<PairedDevice> {
        let guard = self.inner.lock().expect("pairing store lock");
        guard
            .persisted
            .devices
            .iter()
            .filter(|d| d.revoked_at.is_none())
            .map(|d| PairedDevice {
                id: d.id.clone(),
                name: d.name.clone(),
                device_type: d.device_type.clone(),
                created_at: d.created_at.clone(),
                last_seen_at: d.last_seen_at.clone(),
                revoked_at: d.revoked_at.clone(),
            })
            .collect()
    }

    pub fn revoke_device(&self, device_id: &str) -> Result<bool, PairingError> {
        let mut guard = self.inner.lock().expect("pairing store lock");
        let mut found = false;
        for dev in &mut guard.persisted.devices {
            if dev.id == device_id && dev.revoked_at.is_none() {
                dev.revoked_at = Some(Utc::now().to_rfc3339());
                found = true;
                break;
            }
        }
        if found {
            save_persisted(&self.file_path, &guard.persisted)?;
            self.bump_revision();
        }
        Ok(found)
    }
}

fn default_state() -> PersistedPairingState {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "Audionia PC".to_string());
    PersistedPairingState {
        server_id: Uuid::new_v4().to_string(),
        server_name: host,
        devices: Vec::new(),
    }
}

fn save_persisted(path: &Path, state: &PersistedPairingState) -> Result<(), PairingError> {
    let tmp = path.with_extension("json.tmp");
    let raw = serde_json::to_string_pretty(state)?;
    std::fs::write(&tmp, raw)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn prune_expired(map: &mut HashMap<String, PendingRequest>, now: DateTime<Utc>) {
    map.retain(|_, r| r.expires_at >= now);
}

fn is_valid_hex_64(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

fn generate_verification_code() -> String {
    let mut bytes = [0u8; 4];
    rand::fill(&mut bytes);
    let num = u32::from_le_bytes(bytes) % 1_000_000;
    format!("{num:06}")
}

fn generate_device_token() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    hex::encode(bytes)
}
