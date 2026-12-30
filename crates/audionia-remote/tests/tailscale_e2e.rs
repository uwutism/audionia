use std::time::Duration;

use audionia_app::{AudioniaApp, Utc};
use audionia_remote::{
    is_tailscale_endpoint, normalize_http_server_url, AudioniaRemoteClient,
    EmbeddedTailscaleServer, PairingRequestInput, SyncListeningProgressRequest,
};

#[test]
fn url_normalization_and_tailscale_detection() {
    assert_eq!(
        normalize_http_server_url("100.78.60.25").unwrap(),
        "http://100.78.60.25:8095"
    );
    assert_eq!(
        normalize_http_server_url("http://100.78.60.25:9000/").unwrap(),
        "http://100.78.60.25:9000"
    );
    assert!(normalize_http_server_url("https://100.78.60.25:8095").is_err());
    assert!(normalize_http_server_url("   ").is_err());

    assert!(is_tailscale_endpoint("http://100.78.60.25:8095"));
    assert!(is_tailscale_endpoint("http://uwupc.tailnet.ts.net:8095"));
    assert!(!is_tailscale_endpoint("http://192.168.1.50:8095"));
    assert!(!is_tailscale_endpoint("http://127.0.0.1:8095"));
}

#[tokio::test]
async fn full_pairing_range_streaming_and_progress_sync_e2e() {
    let tmp = std::env::temp_dir().join(format!("audionia_remote_e2e_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    std::env::set_var("AUDIONIA_DATA_DIR", &tmp);

    let app = AudioniaApp::open_default().await.unwrap();
    let server = EmbeddedTailscaleServer::start(app.clone(), Some(0))
        .await
        .unwrap();
    let client = AudioniaRemoteClient::new(&server.local_url(), None).unwrap();

    // 1. Health endpoint open without auth
    let health = client.check_health().await.unwrap();
    assert_eq!(health.app, "Audionia Sync");
    assert!(health.pairing_v3);

    // 2. Unauthenticated /works must fail with 401
    let unauth = client.list_works().await;
    assert!(unauth.is_err());

    // 3. Pairing v3 handshake
    let cap = "ab".repeat(32);
    let created = client
        .submit_pairing(&PairingRequestInput {
            device_name: "Pixel Test".to_string(),
            device_type: "android".to_string(),
            client_capability: cap.clone(),
        })
        .await
        .unwrap();
    assert_eq!(created.status, "pending");
    assert_eq!(created.verification_code.len(), 6);

    let pending = server.pairing.list_pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].device_name, "Pixel Test");

    // Wrong capability denied
    assert!(client
        .poll_pairing(&created.request_id, &"cd".repeat(32))
        .await
        .is_err());

    // Approve on desktop
    let device = server.pairing.approve_request(&created.request_id).unwrap();
    let status = client
        .poll_pairing(&created.request_id, &cap)
        .await
        .unwrap();
    assert_eq!(status.status, "approved");
    let token = status.device_token.expect("token issued on approval");
    client.ack_pairing(&created.request_id, &cap).await.unwrap();
    assert!(server.pairing.list_pending().is_empty());

    // 4. Add a sample TXT book to the library, scan it, verify /works, chapters, blocks, Range 206, and progress sync
    let lib_dir = tmp.join("lib");
    std::fs::create_dir_all(&lib_dir).unwrap();
    let sample_txt = lib_dir.join("Author One").join("Range Book.txt");
    std::fs::create_dir_all(sample_txt.parent().unwrap()).unwrap();
    let sample_body = "Chapter 1\n\n".to_string() + &"Hello Tailscale reader! ".repeat(20);
    std::fs::write(&sample_txt, &sample_body).unwrap();

    let root = app
        .library()
        .add_local_root(
            &lib_dir.display().to_string(),
            audionia_domain::ContentHint::Mixed,
        )
        .await
        .unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    app.library()
        .scan_root(&root, &cancel, |_| {})
        .await
        .unwrap();

    let authed = client.with_token(token.clone());
    let works = authed.list_works().await.unwrap();
    assert_eq!(works.len(), 1);
    let eb_id = works[0].ebook_edition_id.clone().expect("ebook edition");

    let chapters = authed.list_chapters(&eb_id).await.unwrap();
    assert!(!chapters.is_empty());
    let blocks = authed.list_chapter_blocks(&chapters[0].id).await.unwrap();
    assert!(!blocks.is_empty());

    // Push listening progress via REST and verify SQLite persisted it
    authed
        .push_listening_progress(&SyncListeningProgressRequest {
            work_id: works[0].id.clone(),
            edition_id: eb_id.clone(),
            position_ms: 42_000,
            total_duration_ms: 100_000,
            playback_speed: 1.25,
            fraction: 0.42,
            updated_at: Utc::now(),
        })
        .await
        .unwrap();
    let works_after = authed.list_works().await.unwrap();
    assert_eq!(works_after[0].listening_position_ms, 42_000);

    // Real HTTP Range 206 streaming test using the asset ID
    let wid = audionia_domain::WorkId::parse(&works[0].id).unwrap();
    let eid = audionia_domain::EditionId::parse(&eb_id).unwrap();
    let asset = app
        .library()
        .list_media_assets_for_edition(eid)
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let range_resp = reqwest::Client::new()
        .get(authed.stream_url_for_asset(&asset.id.to_string()))
        .header("Range", "bytes=0-19")
        .send()
        .await
        .unwrap();
    assert_eq!(range_resp.status(), reqwest::StatusCode::PARTIAL_CONTENT);
    assert!(range_resp
        .headers()
        .get("content-range")
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("bytes 0-19/"));
    let slice = range_resp.bytes().await.unwrap();
    assert_eq!(slice.len(), 20);
    assert_eq!(&slice[..9], b"Chapter 1");

    // 4b. Cover download: 404 when no cover exists, 200 with exact bytes when attached
    let no_cover_err = authed.fetch_cover_bytes(&works[0].id).await.unwrap_err();
    match no_cover_err {
        audionia_remote::RemoteClientError::Status(code, _) => assert_eq!(code, 404),
        other => panic!("expected 404 Status error, got {other:?}"),
    }

    let fake_cover_bytes = b"\x89PNG\r\n\x1a\nfake-cover-payload".to_vec();
    let cover_path = tmp.join("sample_cover.png");
    std::fs::write(&cover_path, &fake_cover_bytes).unwrap();
    let mut work_row = app.library().get_work_by_id(wid).await.unwrap().unwrap();
    work_row.cover_cache_path = Some(cover_path.display().to_string());
    app.library().update_work_metadata(&work_row).await.unwrap();

    let downloaded = authed.fetch_cover_bytes(&works[0].id).await.unwrap();
    assert_eq!(downloaded, fake_cover_bytes);

    // 5. Revoke device -> 401
    assert!(server.pairing.revoke_device(&device.id).unwrap());
    assert!(authed.list_works().await.is_err());

    server.shutdown(Duration::from_secs(2)).await;
    app.shutdown().await;
    let _ = std::fs::remove_dir_all(&tmp);
}
