use std::sync::OnceLock;
use std::time::Duration;

use thiserror::Error;

use crate::netdiag::normalize_http_server_url;
use crate::protocol::{
    HealthResponse, PairingRequestCreated, PairingRequestInput, PairingRequestStatus,
    RemoteChapterSummary, RemoteTextBlock, RemoteWorkSummary, SyncListeningProgressRequest,
    SyncReadingProgressRequest,
};

#[derive(Debug, Error)]
pub enum RemoteClientError {
    #[error("invalid server URL: {0}")]
    InvalidUrl(String),
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("server returned HTTP {0}: {1}")]
    Status(u16, String),
}

/// Pure-Rust HTTP client for connecting Audionia Sync Android/Desktop peers over Tailscale.
#[derive(Clone)]
pub struct AudioniaRemoteClient {
    base_url: String,
    token: Option<String>,
    http: reqwest::Client,
}

fn shared_http_client() -> Result<reqwest::Client, RemoteClientError> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c.clone());
    }
    let built = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .pool_idle_timeout(Duration::from_secs(60))
        .tcp_nodelay(true)
        .build()?;
    let _ = CLIENT.set(built.clone());
    Ok(CLIENT.get().cloned().unwrap_or(built))
}

impl AudioniaRemoteClient {
    pub fn new(raw_url: &str, token: Option<String>) -> Result<Self, RemoteClientError> {
        let base_url = normalize_http_server_url(raw_url).map_err(RemoteClientError::InvalidUrl)?;
        let http = shared_http_client()?;
        Ok(Self {
            base_url,
            token,
            http,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn with_token(&self, token: impl Into<String>) -> Self {
        let mut next = self.clone();
        next.token = Some(token.into());
        next
    }

    pub fn stream_url_for_asset(&self, asset_id: &str) -> String {
        match &self.token {
            Some(tok) => format!(
                "{}/api/v1/assets/{asset_id}/stream?token={tok}",
                self.base_url
            ),
            None => format!("{}/api/v1/assets/{asset_id}/stream", self.base_url),
        }
    }

    pub fn cover_url_for_work(&self, work_id: &str) -> String {
        match &self.token {
            Some(tok) => format!("{}/api/v1/works/{work_id}/cover?token={tok}", self.base_url),
            None => format!("{}/api/v1/works/{work_id}/cover", self.base_url),
        }
    }

    pub async fn check_health(&self) -> Result<HealthResponse, RemoteClientError> {
        let resp = self
            .http
            .get(format!("{}/api/v1/health", self.base_url))
            .send()
            .await?;
        parse_json(resp).await
    }

    pub async fn submit_pairing(
        &self,
        input: &PairingRequestInput,
    ) -> Result<PairingRequestCreated, RemoteClientError> {
        let resp = self
            .http
            .post(format!("{}/api/v1/pairing/requests", self.base_url))
            .json(input)
            .send()
            .await?;
        parse_json(resp).await
    }

    pub async fn poll_pairing(
        &self,
        request_id: &str,
        client_capability: &str,
    ) -> Result<PairingRequestStatus, RemoteClientError> {
        let resp = self
            .http
            .get(format!(
                "{}/api/v1/pairing/requests/{request_id}",
                self.base_url
            ))
            .bearer_auth(client_capability)
            .send()
            .await?;
        parse_json(resp).await
    }

    pub async fn ack_pairing(
        &self,
        request_id: &str,
        client_capability: &str,
    ) -> Result<(), RemoteClientError> {
        let resp = self
            .http
            .post(format!(
                "{}/api/v1/pairing/requests/{request_id}/ack",
                self.base_url
            ))
            .bearer_auth(client_capability)
            .send()
            .await?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(RemoteClientError::Status(code, text));
        }
        Ok(())
    }

    pub async fn list_works(&self) -> Result<Vec<RemoteWorkSummary>, RemoteClientError> {
        let mut req = self.http.get(format!("{}/api/v1/works", self.base_url));
        if let Some(tok) = &self.token {
            req = req.bearer_auth(tok);
        }
        parse_json(req.send().await?).await
    }

    pub async fn fetch_cover_bytes(&self, work_id: &str) -> Result<Vec<u8>, RemoteClientError> {
        let mut req = self
            .http
            .get(format!("{}/api/v1/works/{work_id}/cover", self.base_url));
        if let Some(tok) = &self.token {
            req = req.bearer_auth(tok);
        }
        let resp = req.send().await?;
        let status = resp.status();
        if !status.is_success() {
            let code = status.as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(RemoteClientError::Status(code, text));
        }
        Ok(resp.bytes().await?.to_vec())
    }

    pub async fn list_chapters(
        &self,
        edition_id: &str,
    ) -> Result<Vec<RemoteChapterSummary>, RemoteClientError> {
        let mut req = self.http.get(format!(
            "{}/api/v1/editions/{edition_id}/chapters",
            self.base_url
        ));
        if let Some(tok) = &self.token {
            req = req.bearer_auth(tok);
        }
        parse_json(req.send().await?).await
    }

    pub async fn list_chapter_blocks(
        &self,
        chapter_id: &str,
    ) -> Result<Vec<RemoteTextBlock>, RemoteClientError> {
        let mut req = self.http.get(format!(
            "{}/api/v1/chapters/{chapter_id}/blocks",
            self.base_url
        ));
        if let Some(tok) = &self.token {
            req = req.bearer_auth(tok);
        }
        parse_json(req.send().await?).await
    }

    pub async fn push_listening_progress(
        &self,
        payload: &SyncListeningProgressRequest,
    ) -> Result<(), RemoteClientError> {
        let mut req = self
            .http
            .post(format!("{}/api/v1/progress/listening", self.base_url))
            .json(payload);
        if let Some(tok) = &self.token {
            req = req.bearer_auth(tok);
        }
        let resp = req.send().await?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(RemoteClientError::Status(code, text));
        }
        Ok(())
    }

    pub async fn push_reading_progress(
        &self,
        payload: &SyncReadingProgressRequest,
    ) -> Result<(), RemoteClientError> {
        let mut req = self
            .http
            .post(format!("{}/api/v1/progress/reading", self.base_url))
            .json(payload);
        if let Some(tok) = &self.token {
            req = req.bearer_auth(tok);
        }
        let resp = req.send().await?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(RemoteClientError::Status(code, text));
        }
        Ok(())
    }
}

async fn parse_json<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
) -> Result<T, RemoteClientError> {
    let status = resp.status();
    if !status.is_success() {
        let code = status.as_u16();
        let text = resp.text().await.unwrap_or_default();
        return Err(RemoteClientError::Status(code, text));
    }
    Ok(resp.json::<T>().await?)
}
