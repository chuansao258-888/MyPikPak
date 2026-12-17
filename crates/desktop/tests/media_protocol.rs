#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_desktop::{
    media_http_response,
    platform::credentials::FakeCredentialStore,
    wiring::{
        AppState, MEDIA_HANDLE_MAX_BYTES, MEDIA_HANDLE_MAX_ITEMS, MediaHandleRegistry,
        PlaybackAssembly, extract_media_handle, media_handle_url,
    },
};
use mypikpak_domain::playback::{PlaybackId, SessionKey, WindowLabel};
use mypikpak_provider_fake::auth::FakeAuth;
use std::sync::Arc;

fn sample_key(window: &str) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId("p-1".into()),
        window_label: WindowLabel(window.into()),
        generation: 1,
    }
}

fn state_with_handles() -> AppState {
    AppState::with_playback_services(
        "media-proto-test".into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(FakeCredentialStore::default()),
        None,
        PlaybackAssembly::disabled(None),
    )
    .unwrap()
}

#[test]
fn media_url_windows_and_other_forms() {
    let handle = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let win_uri: tauri::http::Uri = format!("http://mypikpak-media.localhost/{handle}")
        .parse()
        .unwrap();
    let other_uri: tauri::http::Uri = format!("mypikpak-media://localhost/{handle}")
        .parse()
        .unwrap();
    assert_eq!(extract_media_handle(&win_uri), Some(handle));
    assert_eq!(extract_media_handle(&other_uri), Some(handle));
    let built = media_handle_url(handle);
    let parsed: tauri::http::Uri = built.parse().unwrap();
    assert_eq!(extract_media_handle(&parsed), Some(handle));
}

#[tokio::test]
async fn protocol_serves_only_the_owning_window() {
    let state = state_with_handles();
    let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    let handle = state
        .media_handles
        .insert(
            "viewer-1",
            sample_key("viewer-1"),
            png.clone(),
            "image/png".to_owned(),
        )
        .unwrap();
    let uri: tauri::http::Uri = format!("http://mypikpak-media.localhost/{handle}")
        .parse()
        .unwrap();

    let ok_resp = media_http_response(&state, "viewer-1", &uri);
    assert_eq!(ok_resp.status(), 200);
    assert_eq!(ok_resp.headers().get("Cache-Control").unwrap(), "no-store");
    assert_eq!(ok_resp.headers().get("Content-Type").unwrap(), "image/png");
    assert_eq!(ok_resp.body(), &png);

    let other_resp = media_http_response(&state, "viewer-2", &uri);
    assert_eq!(other_resp.status(), 404);
    assert_eq!(
        other_resp.headers().get("Cache-Control").unwrap(),
        "no-store"
    );

    let ws_resp = media_http_response(&state, "workspace", &uri);
    assert_eq!(ws_resp.status(), 404);
}

#[tokio::test]
async fn protocol_unknown_released_or_evicted_handle_is_404() {
    let state = state_with_handles();
    let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();

    // Unknown valid-format handle -> 404.
    let unknown = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
    let unknown_uri: tauri::http::Uri = format!("http://mypikpak-media.localhost/{unknown}")
        .parse()
        .unwrap();
    assert_eq!(
        media_http_response(&state, "viewer-1", &unknown_uri).status(),
        404
    );

    // Released handle -> 404.
    let h1 = state
        .media_handles
        .insert(
            "viewer-1",
            sample_key("viewer-1"),
            png.clone(),
            "image/png".to_owned(),
        )
        .unwrap();
    let url1 = media_handle_url(&h1);
    assert!(state.media_handles.release_by_url(&url1, "viewer-1"));
    let uri1: tauri::http::Uri = url1.parse().unwrap();
    assert_eq!(media_http_response(&state, "viewer-1", &uri1).status(), 404);

    // Evicted handle (by item count) -> 404.
    let first = state
        .media_handles
        .insert(
            "viewer-1",
            sample_key("viewer-1"),
            png.clone(),
            "image/png".to_owned(),
        )
        .unwrap();
    for _ in 0..MEDIA_HANDLE_MAX_ITEMS {
        state
            .media_handles
            .insert(
                "viewer-1",
                sample_key("viewer-1"),
                png.clone(),
                "image/png".to_owned(),
            )
            .unwrap();
    }
    let first_uri: tauri::http::Uri = format!("http://mypikpak-media.localhost/{first}")
        .parse()
        .unwrap();
    assert_eq!(
        media_http_response(&state, "viewer-1", &first_uri).status(),
        404
    );
}

#[tokio::test]
async fn protocol_rejects_query_path_traversal_and_other_hosts() {
    let state = state_with_handles();
    let h = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let bad_uris = [
        format!("http://mypikpak-media.localhost/{h}?token=1"),
        format!("mypikpak-media://localhost/{h}?foo=bar"),
        format!("http://mypikpak-media.localhost/../{h}"),
        format!("http://mypikpak-media.localhost/sub/{h}"),
        format!("http://other.localhost/{h}"),
        format!("mypikpak-media://{h}"),
        "http://mypikpak-media.localhost/not-hex".to_owned(),
        "http://mypikpak-media.localhost/".to_owned(),
    ];
    for raw in bad_uris {
        let uri: tauri::http::Uri = raw.parse().unwrap();
        assert!(extract_media_handle(&uri).is_none(), "uri={raw}");
        let resp = media_http_response(&state, "viewer-1", &uri);
        assert_eq!(resp.status(), 400, "uri={raw}");
        assert_eq!(resp.headers().get("Cache-Control").unwrap(), "no-store");
    }
}

#[test]
fn handle_registry_is_bounded_by_items_and_bytes() {
    let reg = MediaHandleRegistry::default();
    let small = vec![1u8; 16];
    for _ in 0..(MEDIA_HANDLE_MAX_ITEMS + 25) {
        reg.insert(
            "viewer-1",
            sample_key("viewer-1"),
            small.clone(),
            "image/png".into(),
        )
        .unwrap();
    }
    assert_eq!(reg.len(), MEDIA_HANDLE_MAX_ITEMS);

    // Bound by bytes (256 MiB): insert 5 x 64 MiB chunks -> at most 4 chunks (256 MiB).
    let reg_bytes = MediaHandleRegistry::default();
    let chunk = vec![7u8; 64 * 1024 * 1024];
    for _ in 0..5 {
        reg_bytes
            .insert(
                "viewer-1",
                sample_key("viewer-1"),
                chunk.clone(),
                "image/png".into(),
            )
            .unwrap();
    }
    assert!(reg_bytes.total_bytes() <= MEDIA_HANDLE_MAX_BYTES);
    assert_eq!(reg_bytes.len(), 4);
}

#[test]
fn handle_contains_no_entry_or_link() {
    let reg = MediaHandleRegistry::default();
    let h = reg
        .insert(
            "viewer-1",
            sample_key("viewer-1"),
            b"\x89PNG\r\n\x1a\n".to_vec(),
            "image/png".into(),
        )
        .unwrap();
    assert_eq!(h.len(), 64);
    assert!(h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    let url = media_handle_url(&h);
    assert!(!url.contains("demo-image"));
    assert!(!url.contains("http://signed"));
    assert!(!url.contains("viewer-1"));
    assert!(!url.contains("p-1"));
}

#[tokio::test]
async fn protocol_serves_svg_avif_and_ico_with_their_sniffed_content_type() {
    // R58-D: the sniffed mime travels with the handle; an SVG must be served
    // as image/svg+xml so WebView2 renders it sandboxed inside <img>.
    let state = state_with_handles();
    let cases: [(&[u8], &str); 3] = [
        (
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
            "image/svg+xml",
        ),
        (
            b"\x00\x00\x00\x18ftypavif\x00\x00\x00\x00mif1miaf",
            "image/avif",
        ),
        (b"\x00\x00\x01\x00\x01\x00", "image/x-icon"),
    ];
    for (bytes, mime) in cases {
        let handle = state
            .media_handles
            .insert(
                "viewer-1",
                sample_key("viewer-1"),
                bytes.to_vec(),
                mime.to_owned(),
            )
            .unwrap();
        let uri: tauri::http::Uri = format!("http://mypikpak-media.localhost/{handle}")
            .parse()
            .unwrap();
        let resp = media_http_response(&state, "viewer-1", &uri);
        assert_eq!(resp.status(), 200, "{mime}");
        assert_eq!(resp.headers().get("Content-Type").unwrap(), mime);
        assert_eq!(resp.body(), bytes);
    }
}

#[test]
fn preview_unsupported_is_a_distinct_non_retryable_ipc_code() {
    use mypikpak_desktop::ipc::error::IpcError;
    use mypikpak_domain::error::{DomainError, RetryPolicy};

    let err = IpcError::playback(DomainError::PreviewUnsupported, "playback_read_image");
    assert_eq!(err.code, "preview_unsupported");
    assert_eq!(err.message_key, "playback.preview_unsupported");
    assert_eq!(err.retry, RetryPolicy::None);
    assert_eq!(err.operation_id.as_deref(), Some("playback_read_image"));

    let transient = IpcError::playback(DomainError::SourceUnreadable, "playback_read_image");
    assert_ne!(transient.code, err.code);
}
