use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::{
    body::Body,
    extract::{Path as AxumPath, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

use audionia_app::AudioniaApp;
use audionia_domain::{
    ChapterId, EditionId, EditionKind, ListeningProgress, MediaAssetId, ReadingProgress, WorkId,
};

use crate::netdiag::{lan_ipv4, tailscale_ipv4, DEFAULT_SYNC_PORT};
use crate::pairing::{PairingError, PairingStore};
use crate::protocol::{
    HealthResponse, PairingRequestInput, RemoteAudioAsset, RemoteChapterSummary, RemoteTextBlock,
    RemoteWorkSummary, SyncListeningProgressRequest, SyncReadingProgressRequest,
};

const STREAM_CHUNK_SIZE: usize = 64 * 1024;

#[derive(Clone)]
struct ServerState {
    app: AudioniaApp,
    pairing: Arc<PairingStore>,
    catalog_revision: Arc<AtomicU64>,
    port: u16,
    tailscale_ip: Option<String>,
    lan_ips: Vec<String>,
}

/// Handle to a running embedded Tailscale HTTP server for Audionia Sync.
pub struct EmbeddedTailscaleServer {
    pub port: u16,
    pub server_id: String,
    pub server_name: String,
    pub tailscale_ip: Option<String>,
    pub lan_ips: Vec<String>,
    pub remote_urls: Vec<String>,
    pub pairing: Arc<PairingStore>,
    pub catalog_revision: Arc<AtomicU64>,
    shutdown_tx: watch::Sender<bool>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl EmbeddedTailscaleServer {
    pub fn local_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn tailscale_url(&self) -> Option<String> {
        self.tailscale_ip
            .as_ref()
            .map(|ip| format!("http://{ip}:{}", self.port))
    }

    /// Starts the embedded server bound to `127.0.0.1:<port>` plus the active Tailscale IPv4
    /// (and optional `AUDIONIA_SYNC_BIND_HOST`) without ever touching `0.0.0.0` unless requested.
    pub async fn start(
        app: AudioniaApp,
        preferred_port: Option<u16>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let port = preferred_port.unwrap_or(DEFAULT_SYNC_PORT);
        let pairing = Arc::new(PairingStore::open(app.data_dir())?);
        let (server_id, server_name) = pairing.server_identity();
        let tailscale_ip = tailscale_ipv4();
        let lan_ips = lan_ipv4();

        let local_listener = TcpListener::bind(("127.0.0.1", port)).await?;
        let bound_port = local_listener.local_addr()?.port();

        let mut remote_listeners = Vec::new();
        let mut remote_urls = Vec::new();
        let mut extra_hosts = Vec::new();
        if let Ok(raw) = std::env::var("AUDIONIA_SYNC_BIND_HOST") {
            let trimmed = raw.trim();
            if !trimmed.is_empty()
                && !trimmed.eq_ignore_ascii_case("none")
                && !trimmed.eq_ignore_ascii_case("off")
            {
                extra_hosts.push(trimmed.to_string());
            }
        }
        if let Some(ref ts_ip) = tailscale_ip {
            if !extra_hosts.contains(ts_ip) {
                extra_hosts.push(ts_ip.clone());
            }
        }

        for r_host in extra_hosts {
            if r_host == "127.0.0.1" || r_host == "::1" {
                continue;
            }
            let r_addr = format!("{r_host}:{bound_port}");
            match TcpListener::bind(&r_addr).await {
                Ok(listener) => {
                    tracing::info!("Audionia Sync remote listener bound on {r_addr}");
                    remote_urls.push(format!("http://{r_host}:{bound_port}"));
                    remote_listeners.push(listener);
                }
                Err(err) => {
                    tracing::warn!(
                        "Audionia Sync could not bind remote listener on {r_addr}: {err}"
                    );
                }
            }
        }

        let catalog_revision = Arc::new(AtomicU64::new(1));
        let state = ServerState {
            app,
            pairing: Arc::clone(&pairing),
            catalog_revision: Arc::clone(&catalog_revision),
            port: bound_port,
            tailscale_ip: tailscale_ip.clone(),
            lan_ips: lan_ips.clone(),
        };

        let router = build_router(state);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let mut tasks = Vec::new();

        tasks.push(spawn_listener(
            local_listener,
            router.clone(),
            shutdown_rx.clone(),
        ));
        for listener in remote_listeners {
            tasks.push(spawn_listener(
                listener,
                router.clone(),
                shutdown_rx.clone(),
            ));
        }

        Ok(Self {
            port: bound_port,
            server_id,
            server_name,
            tailscale_ip,
            lan_ips,
            remote_urls,
            pairing,
            catalog_revision,
            shutdown_tx,
            tasks,
        })
    }

    pub async fn shutdown(self, timeout: Duration) {
        let _ = self.shutdown_tx.send(true);
        let tasks = self.tasks;
        let _ = tokio::time::timeout(timeout, async move {
            for t in tasks {
                let _ = t.await;
            }
        })
        .await;
    }
}

fn spawn_listener(
    listener: TcpListener,
    router: Router,
    mut shutdown_rx: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.changed().await;
            })
            .await;
    })
}

fn build_router(state: ServerState) -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/pairing/requests", post(submit_pairing_request))
        .route("/api/v1/pairing/requests/{id}", get(get_pairing_status))
        .route("/api/v1/pairing/requests/{id}/ack", post(ack_pairing))
        .route("/api/v1/works", get(list_works))
        .route("/api/v1/works/{work_id}/cover", get(get_work_cover))
        .route("/api/v1/assets/{asset_id}/stream", get(stream_asset))
        .route(
            "/api/v1/editions/{edition_id}/chapters",
            get(list_edition_chapters),
        )
        .route(
            "/api/v1/chapters/{chapter_id}/blocks",
            get(list_chapter_blocks),
        )
        .route("/api/v1/progress/listening", post(sync_listening_progress))
        .route("/api/v1/progress/reading", post(sync_reading_progress))
        .with_state(state)
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let auth = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = auth.strip_prefix("Bearer ")?.trim();
    (!token.is_empty()).then(|| token.to_string())
}

#[derive(Debug, Deserialize)]
struct TokenQuery {
    token: Option<String>,
}

fn require_auth(
    state: &ServerState,
    headers: &HeaderMap,
    query_token: Option<&str>,
) -> Result<String, (StatusCode, String)> {
    let tok = bearer_token(headers).or_else(|| {
        query_token
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    });
    let Some(token) = tok else {
        return Err((StatusCode::UNAUTHORIZED, "missing bearer token".into()));
    };
    state
        .pairing
        .validate_bearer_token(&token)
        .ok_or_else(|| (StatusCode::UNAUTHORIZED, "invalid or revoked token".into()))
}

fn pairing_err(err: PairingError) -> (StatusCode, String) {
    match err {
        PairingError::InvalidCapability => (StatusCode::BAD_REQUEST, err.to_string()),
        PairingError::TooManyPending => (StatusCode::TOO_MANY_REQUESTS, err.to_string()),
        PairingError::NotFound => (StatusCode::NOT_FOUND, err.to_string()),
        PairingError::Expired => (StatusCode::GONE, err.to_string()),
        PairingError::Unauthorized => (StatusCode::UNAUTHORIZED, err.to_string()),
        other => (StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
    }
}

async fn health(State(state): State<ServerState>) -> Json<HealthResponse> {
    let (server_id, server_name) = state.pairing.server_identity();
    let works_count = state
        .app
        .library()
        .list_works()
        .await
        .map(|w| w.len())
        .unwrap_or(0);
    Json(HealthResponse {
        app: "Audionia Sync".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        server_id,
        server_name,
        tailscale_ip: state.tailscale_ip.clone(),
        lan_ips: state.lan_ips.clone(),
        port: state.port,
        pairing_v3: true,
        works_count,
    })
}

async fn submit_pairing_request(
    State(state): State<ServerState>,
    Json(input): Json<PairingRequestInput>,
) -> Result<(StatusCode, Json<crate::protocol::PairingRequestCreated>), (StatusCode, String)> {
    let created = state.pairing.submit_request(input).map_err(pairing_err)?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn get_pairing_status(
    State(state): State<ServerState>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Json<crate::protocol::PairingRequestStatus>, (StatusCode, String)> {
    let cap = bearer_token(&headers)
        .ok_or_else(|| (StatusCode::UNAUTHORIZED, "capability required".into()))?;
    let status = state
        .pairing
        .poll_request_status(&id, &cap)
        .map_err(pairing_err)?;
    Ok(Json(status))
}

async fn ack_pairing(
    State(state): State<ServerState>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<StatusCode, (StatusCode, String)> {
    let cap = bearer_token(&headers)
        .ok_or_else(|| (StatusCode::UNAUTHORIZED, "capability required".into()))?;
    state.pairing.ack_request(&id, &cap).map_err(pairing_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_works(
    State(state): State<ServerState>,
    headers: HeaderMap,
) -> Result<Json<Vec<RemoteWorkSummary>>, (StatusCode, String)> {
    let _dev_id = require_auth(&state, &headers, None)?;
    let snapshot = state
        .app
        .library()
        .load_catalog_snapshot(true)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut out = Vec::with_capacity(snapshot.works.len());
    for work in snapshot.works {
        let authors = snapshot
            .authors_by_work
            .get(&work.id)
            .map(|list| list.join(", "))
            .unwrap_or_default();
        let editions = snapshot
            .editions_by_work
            .get(&work.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let reading = snapshot.reading_by_work.get(&work.id);
        let listening = snapshot.listening_by_work.get(&work.id);

        let ebook_ed = editions.iter().find(|e| e.kind == EditionKind::Ebook);
        let audio_ed = editions.iter().find(|e| e.kind == EditionKind::Audiobook);
        let mut audio_assets = Vec::new();
        let mut total_duration_ms = 0u64;
        if let Some(ae) = audio_ed {
            total_duration_ms = ae.total_duration_ms.unwrap_or(0);
            if let Some(assets) = snapshot.available_assets_by_edition.get(&ae.id) {
                for a in assets {
                    let title = Path::new(&a.file_path)
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| work.title.clone());
                    audio_assets.push(RemoteAudioAsset {
                        asset_id: a.id.to_string(),
                        title,
                        format: a.file_format.as_str().to_string(),
                        duration_ms: a.duration_ms.unwrap_or(0),
                        sequence_index: a.sequence_index,
                    });
                }
            }
        }
        let has_cover = work
            .cover_cache_path
            .as_deref()
            .is_some_and(|p| Path::new(p).is_file());

        out.push(RemoteWorkSummary {
            id: work.id.to_string(),
            title: work.title,
            author: authors,
            series_label: work
                .series_index
                .map(|i| format!("#{i}"))
                .unwrap_or_default(),
            has_ebook: ebook_ed.is_some(),
            has_audio: audio_ed.is_some(),
            has_cover,
            reading_fraction: reading.map(|r| r.fraction).unwrap_or(0.0),
            listening_fraction: listening.map(|l| l.fraction).unwrap_or(0.0),
            listening_position_ms: listening.map(|l| l.position_ms).unwrap_or(0),
            total_duration_ms,
            ebook_edition_id: ebook_ed.map(|e| e.id.to_string()),
            audio_edition_id: audio_ed.map(|e| e.id.to_string()),
            audio_assets,
        });
    }

    Ok(Json(out))
}

async fn get_work_cover(
    State(state): State<ServerState>,
    AxumPath(work_id): AxumPath<String>,
    Query(q): Query<TokenQuery>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let _dev_id = require_auth(&state, &headers, q.token.as_deref())?;
    let wid =
        WorkId::parse(&work_id).map_err(|_| (StatusCode::BAD_REQUEST, "invalid work_id".into()))?;
    let work = state
        .app
        .library()
        .get_work_by_id(wid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "work not found".into()))?;
    let cover_path = work
        .cover_cache_path
        .ok_or_else(|| (StatusCode::NOT_FOUND, "cover not available".into()))?;
    let path = PathBuf::from(&cover_path);
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| (StatusCode::NOT_FOUND, "cover file missing".into()))?;
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    };
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        bytes,
    )
        .into_response())
}

async fn list_edition_chapters(
    State(state): State<ServerState>,
    AxumPath(edition_id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Json<Vec<RemoteChapterSummary>>, (StatusCode, String)> {
    let _dev_id = require_auth(&state, &headers, None)?;
    let eid = EditionId::parse(&edition_id)
        .map_err(|_| (StatusCode::BAD_REQUEST, "invalid edition_id".into()))?;
    let chapters = state
        .app
        .library()
        .list_chapters_for_edition(eid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(
        chapters
            .into_iter()
            .map(|c| RemoteChapterSummary {
                id: c.id.to_string(),
                chapter_index: c.chapter_index,
                title: c.title,
            })
            .collect(),
    ))
}

async fn list_chapter_blocks(
    State(state): State<ServerState>,
    AxumPath(chapter_id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Json<Vec<RemoteTextBlock>>, (StatusCode, String)> {
    let _dev_id = require_auth(&state, &headers, None)?;
    let cid = ChapterId::parse(&chapter_id)
        .map_err(|_| (StatusCode::BAD_REQUEST, "invalid chapter_id".into()))?;
    let blocks = state
        .app
        .reader()
        .load_chapter_blocks(cid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(
        blocks
            .into_iter()
            .map(|b| RemoteTextBlock {
                id: b.id.to_string(),
                kind: b.kind.as_str().to_string(),
                text: b.raw_text,
            })
            .collect(),
    ))
}

async fn sync_listening_progress(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(req): Json<SyncListeningProgressRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let _dev_id = require_auth(&state, &headers, None)?;
    let work_id = WorkId::parse(&req.work_id)
        .map_err(|_| (StatusCode::BAD_REQUEST, "invalid work_id".into()))?;
    let edition_id = EditionId::parse(&req.edition_id)
        .map_err(|_| (StatusCode::BAD_REQUEST, "invalid edition_id".into()))?;
    state
        .app
        .audio()
        .save_listening_position(ListeningProgress {
            work_id,
            edition_id,
            audio_chapter_id: None,
            media_asset_id: None,
            position_ms: req.position_ms,
            total_duration_ms: req.total_duration_ms,
            playback_speed: req.playback_speed.clamp(0.5, 3.0),
            fraction: req.fraction.clamp(0.0, 1.0),
            updated_at: req.updated_at,
        })
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state.catalog_revision.fetch_add(1, Ordering::Relaxed);
    Ok(StatusCode::NO_CONTENT)
}

async fn sync_reading_progress(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(req): Json<SyncReadingProgressRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let _dev_id = require_auth(&state, &headers, None)?;
    let work_id = WorkId::parse(&req.work_id)
        .map_err(|_| (StatusCode::BAD_REQUEST, "invalid work_id".into()))?;
    let edition_id = EditionId::parse(&req.edition_id)
        .map_err(|_| (StatusCode::BAD_REQUEST, "invalid edition_id".into()))?;
    let chapter_id = req
        .chapter_id
        .as_deref()
        .and_then(|s| ChapterId::parse(s).ok());
    state
        .app
        .reader()
        .save_reading_position(ReadingProgress {
            work_id,
            edition_id,
            chapter_id,
            text_block_id: None,
            char_offset: 0,
            page_number: None,
            fraction: req.fraction.clamp(0.0, 1.0),
            updated_at: req.updated_at,
        })
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state.catalog_revision.fetch_add(1, Ordering::Relaxed);
    Ok(StatusCode::NO_CONTENT)
}

async fn stream_asset(
    State(state): State<ServerState>,
    AxumPath(asset_id): AxumPath<String>,
    Query(q): Query<TokenQuery>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let _dev_id = require_auth(&state, &headers, q.token.as_deref())?;
    let aid = MediaAssetId::parse(&asset_id)
        .map_err(|_| (StatusCode::BAD_REQUEST, "invalid asset_id".into()))?;
    let asset = find_asset_by_id(&state.app, aid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "media asset not found".into()))?;

    let path = PathBuf::from(&asset.file_path);
    let mut file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| (StatusCode::NOT_FOUND, "media file missing on disk".into()))?;
    let meta = file
        .metadata()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let total_len = meta.len();
    let content_type = content_type_for_path(&path);

    let (status, start, end) = match headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        Some(range_hdr) => {
            if let Some((s, e)) = parse_byte_range(range_hdr, total_len) {
                (StatusCode::PARTIAL_CONTENT, s, e)
            } else {
                return Ok((
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [(header::CONTENT_RANGE, format!("bytes */{total_len}"))],
                )
                    .into_response());
            }
        }
        None => (StatusCode::OK, 0, total_len.saturating_sub(1)),
    };

    let content_len = if total_len == 0 { 0 } else { end - start + 1 };
    file.seek(std::io::SeekFrom::Start(start))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Vec<u8>, std::io::Error>>(4);
    tokio::spawn(async move {
        let mut remaining = content_len;
        let mut buf = vec![0u8; STREAM_CHUNK_SIZE];
        while remaining > 0 {
            let to_read = remaining.min(buf.len() as u64) as usize;
            match file.read(&mut buf[..to_read]).await {
                Ok(0) => break,
                Ok(n) => {
                    remaining -= n as u64;
                    if tx.send(Ok(buf[..n].to_vec())).await.is_err() {
                        break;
                    }
                }
                Err(err) => {
                    let _ = tx.send(Err(err)).await;
                    break;
                }
            }
        }
    });

    let body = Body::from_stream(ChannelStream(rx));
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, content_len.to_string());
    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total_len}"),
        );
    }
    builder
        .body(body)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

struct ChannelStream(tokio::sync::mpsc::Receiver<Result<Vec<u8>, std::io::Error>>);

impl futures_core::Stream for ChannelStream {
    type Item = Result<axum::body::Bytes, std::io::Error>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        match self.0.poll_recv(cx) {
            std::task::Poll::Ready(Some(Ok(chunk))) => {
                std::task::Poll::Ready(Some(Ok(axum::body::Bytes::from(chunk))))
            }
            std::task::Poll::Ready(Some(Err(e))) => std::task::Poll::Ready(Some(Err(e))),
            std::task::Poll::Ready(None) => std::task::Poll::Ready(None),
            std::task::Poll::Pending => std::task::Poll::Pending,
        }
    }
}

async fn find_asset_by_id(
    app: &AudioniaApp,
    asset_id: MediaAssetId,
) -> Result<Option<audionia_domain::MediaAsset>, String> {
    let works = app
        .library()
        .list_works()
        .await
        .map_err(|e| e.to_string())?;
    for w in works {
        let editions = app
            .library()
            .list_editions_for_work(w.id)
            .await
            .map_err(|e| e.to_string())?;
        for ed in editions {
            let assets = app
                .library()
                .list_media_assets_for_edition(ed.id)
                .await
                .map_err(|e| e.to_string())?;
            if let Some(found) = assets.into_iter().find(|a| a.id == asset_id) {
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

fn parse_byte_range(header_value: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = header_value.trim().strip_prefix("bytes=")?;
    let (start_str, end_str) = spec.split_once('-')?;
    let start_str = start_str.trim();
    let end_str = end_str.trim();

    if start_str.is_empty() {
        let suffix: u64 = end_str.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }

    let start: u64 = start_str.parse().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_str.is_empty() {
        total_len - 1
    } else {
        end_str.parse::<u64>().ok()?.min(total_len - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn content_type_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("m4b") | Some("m4a") | Some("mp4") => "audio/mp4",
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("ogg") => "audio/ogg",
        Some("opus") => "audio/opus",
        Some("wav") => "audio/wav",
        Some("epub") => "application/epub+zip",
        Some("pdf") => "application/pdf",
        Some("fb2") => "application/xml",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
