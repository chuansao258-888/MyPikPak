use std::{sync::Arc, time::Duration};

use mypikpak_core::thumbnails::{ThumbnailCacheStore, ThumbnailCancelToken};
use mypikpak_desktop::{
    platform::{credentials::FakeCredentialStore, thumbnail_cache::DiskThumbnailCache},
    thumb_http_response_async,
    wiring::{AppState, thumb_handle_url},
};
use mypikpak_domain::drive::{DriveEntry, EntryCategory, EntryId, EntryKind};
use mypikpak_provider_fake::auth::{Account, FakeAuth};

#[tokio::test]
async fn thumb_protocol_refuses_unknown_invalid_and_foreign_window_handles() {
    let creds = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
    let state = AppState::with_drive(
        "thumb-test".into(),
        Some(Arc::new(FakeAuth::default())),
        creds,
        true,
        None,
    )
    .unwrap();
    let snap = state.session.restore_or_get_session().await.unwrap();
    let sess = snap.session.as_ref().unwrap();

    let handle = state
        .thumbnail_handles
        .insert(
            "workspace",
            &sess.session_id,
            Account::A.credential().account_scope,
            EntryId("entry-1".into()),
            None,
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    let valid_uri: tauri::http::Uri = thumb_handle_url(&handle).parse().unwrap();

    // Foreign window must be refused (404).
    let foreign_res = thumb_http_response_async(&state, "viewer-1", &valid_uri).await;
    assert_eq!(foreign_res.status(), 404);

    // Unknown valid-shaped handle must be refused (404).
    let unknown_uri: tauri::http::Uri = thumb_handle_url(&"a".repeat(64)).parse().unwrap();
    let unknown_res = thumb_http_response_async(&state, "workspace", &unknown_uri).await;
    assert_eq!(unknown_res.status(), 404);

    // Invalid handle format must be refused (400).
    let bad_uri: tauri::http::Uri = thumb_handle_url("not-a-valid-handle").parse().unwrap();
    let bad_res = thumb_http_response_async(&state, "workspace", &bad_uri).await;
    assert_eq!(bad_res.status(), 400);
}

#[test]
fn drive_entry_dto_contains_no_url_fields() {
    let dto = mypikpak_desktop::ipc::dto::DriveEntryDto::try_from(DriveEntry {
        id: EntryId("f-1".into()),
        name: "photo.jpg".into(),
        kind: EntryKind::File,
        category: EntryCategory::Image,
        size_bytes: Some(128),
        modified_at: Some("2026-11-27T00:00:00Z".into()),
        created_at: None,
        starred: false,
    })
    .unwrap();
    let json = serde_json::to_value(&dto).unwrap();
    assert!(json.get("thumbnail_link").is_none());
    assert!(json.get("thumbnailLink").is_none());
    assert!(json.get("url").is_none());
}

#[test]
fn disk_thumbnail_cache_persists_by_modified_time_evicts_lru_and_clears_account() {
    let dir = tempfile::tempdir().unwrap();
    let cache1 = DiskThumbnailCache::new(dir.path().to_path_buf(), 16);
    cache1.put("acct-a", "e1", Some("2026-11-01T00:00:00Z"), b"12345678");
    std::thread::sleep(Duration::from_millis(20));
    cache1.put("acct-a", "e2", Some("2026-11-01T00:00:00Z"), b"abcdefgh");

    // Second session instance hits same key and misses changed modified_time.
    let cache2 = DiskThumbnailCache::new(dir.path().to_path_buf(), 16);
    assert_eq!(
        cache2.get("acct-a", "e1", Some("2026-11-01T00:00:00Z")),
        Some(b"12345678".to_vec())
    );
    assert_eq!(
        cache2.get("acct-a", "e1", Some("2026-11-02T00:00:00Z")),
        None
    );

    // Inserting a third entry evicts oldest beyond the 16-byte cap.
    std::thread::sleep(Duration::from_millis(20));
    cache2.put("acct-a", "e3", Some("2026-11-01T00:00:00Z"), b"ijklmnop");
    assert!(cache2.account_bytes("acct-a") <= 16);

    // Clearing account wipes all cached files for that account.
    cache2.clear_account("acct-a").unwrap();
    assert_eq!(cache2.account_bytes("acct-a"), 0);
}
