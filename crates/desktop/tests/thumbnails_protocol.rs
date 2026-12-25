#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{
    drive::{DriveFuture, ThumbnailContentRemote},
    thumbnails::{ThumbnailCacheStore, ThumbnailCancelToken, ThumbnailSize},
};
use mypikpak_desktop::{
    platform::{credentials::FakeCredentialStore, thumbnail_cache::DiskThumbnailCache},
    thumb_http_response_async,
    wiring::{AppState, thumb_handle_url},
};
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    session::AccountScope,
};
use mypikpak_provider_fake::{
    auth::{Account, FakeAuth},
    drive::{DriveScenario, FakeDrive},
};

/// Minimal 1x1 PNG (magic checked by `sniff_thumbnail_mime`).
const PNG_1X1: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

#[derive(Default)]
struct StaticThumbRemote {
    calls: AtomicUsize,
}

impl ThumbnailContentRemote for StaticThumbRemote {
    fn known_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
        _size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, mypikpak_domain::settings::SecretText)>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
        _dead_url: &'a mypikpak_domain::settings::SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn thumbnail_bytes<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(PNG_1X1.to_vec())
        })
    }
}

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
        width: None,
        height: None,
        id: EntryId("f-1".into()),
        name: "photo.jpg".into(),
        kind: EntryKind::File,
        category: EntryCategory::Image,
        size_bytes: Some(128),
        content_hash: None,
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
    cache1.put(
        "acct-a",
        "e1",
        Some("2026-11-01T00:00:00Z"),
        ThumbnailSize::Grid,
        b"12345678",
    );
    std::thread::sleep(Duration::from_millis(20));
    cache1.put(
        "acct-a",
        "e2",
        Some("2026-11-01T00:00:00Z"),
        ThumbnailSize::Grid,
        b"abcdefgh",
    );

    // Second session instance hits same key and misses changed modified_time.
    let cache2 = DiskThumbnailCache::new(dir.path().to_path_buf(), 16);
    assert_eq!(
        cache2.get(
            "acct-a",
            "e1",
            Some("2026-11-01T00:00:00Z"),
            ThumbnailSize::Grid
        ),
        Some(b"12345678".to_vec())
    );
    assert_eq!(
        cache2.get(
            "acct-a",
            "e1",
            Some("2026-11-02T00:00:00Z"),
            ThumbnailSize::Grid
        ),
        None
    );

    // Inserting a third entry evicts oldest beyond the 16-byte cap.
    std::thread::sleep(Duration::from_millis(20));
    cache2.put(
        "acct-a",
        "e3",
        Some("2026-11-01T00:00:00Z"),
        ThumbnailSize::Grid,
        b"ijklmnop",
    );
    // THC-B09: eviction runs on a background worker, so wait for it to settle.
    let mut evicted = false;
    for _ in 0..400 {
        if cache2.account_bytes("acct-a") <= 16 {
            evicted = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        evicted,
        "inserting beyond the cap evicts back to it (acct-a holds {} bytes)",
        cache2.account_bytes("acct-a")
    );

    // Clearing account wipes all cached files for that account.
    cache2.clear_account("acct-a").unwrap();
    assert_eq!(cache2.account_bytes("acct-a"), 0);
}

#[test]
fn disk_thumbnail_cache_key_normalises_zulu_and_offset_spellings_of_one_instant() {
    // R59-F C1: the same thumbnail cached under the "…Z" row form must be found
    // after a restart under the "…+08:00" form of the same instant (temp dir).
    let dir = tempfile::tempdir().unwrap();
    let cache1 = DiskThumbnailCache::new(dir.path().to_path_buf(), 1024);
    cache1.put(
        "acct-a",
        "e1",
        Some("2026-11-01T00:00:00Z"),
        ThumbnailSize::Grid,
        b"png-one",
    );

    let cache2 = DiskThumbnailCache::new(dir.path().to_path_buf(), 1024);
    assert_eq!(
        cache2.get(
            "acct-a",
            "e1",
            Some("2026-11-01T08:00:00+08:00"),
            ThumbnailSize::Grid
        ),
        Some(b"png-one".to_vec())
    );
    assert!(cache2.contains(
        "acct-a",
        "e1",
        Some("2026-11-01T00:00:00Z"),
        ThumbnailSize::Grid
    ));
    // A different instant still misses.
    assert_eq!(
        cache2.get(
            "acct-a",
            "e1",
            Some("2026-10-31T08:00:00+08:00"),
            ThumbnailSize::Grid
        ),
        None
    );
    // Accounts stay separated.
    assert_eq!(
        cache2.get(
            "acct-b",
            "e1",
            Some("2026-11-01T00:00:00Z"),
            ThumbnailSize::Grid
        ),
        None
    );
}

#[tokio::test]
async fn thumbnail_handles_are_stable_per_window_session_entry_and_modified_time() {
    // THC-B02 (amended 2026-12-10, supersedes R59-F C2): one registered
    // (window, session, entry, normalised modified time) keeps one URL while
    // its registration is in the registry — INCLUDING across cancel_entries;
    // a new window, session or modified time gets a fresh handle.
    let creds = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
    let state = AppState::with_drive(
        "thumb-stable-test".into(),
        Some(Arc::new(FakeAuth::default())),
        creds,
        true,
        None,
    )
    .unwrap();
    let snap = state.session.restore_or_get_session().await.unwrap();
    let sess = snap.session.as_ref().unwrap();

    let insert = |window: &str, session: &str, entry: &str, modified: Option<&str>| {
        state.thumbnail_handles.insert(
            window,
            session,
            Account::A.credential().account_scope,
            EntryId(entry.into()),
            modified.map(str::to_owned),
            ThumbnailCancelToken::default(),
        )
    };
    let zulu = "2026-11-01T00:00:00Z";
    let offset = "2026-11-01T08:00:00+08:00";

    let first = insert("workspace", &sess.session_id, "e1", Some(zulu)).unwrap();
    let again = insert("workspace", &sess.session_id, "e1", Some(offset)).unwrap();
    assert_eq!(
        first, again,
        "same instant must reuse the registered handle"
    );
    assert_ne!(
        first,
        insert(
            "workspace",
            &sess.session_id,
            "e1",
            Some("2026-11-02T00:00:00Z")
        )
        .unwrap(),
        "a different modified time gets a new handle"
    );
    assert_ne!(
        first,
        insert("viewer-1", &sess.session_id, "e1", Some(zulu)).unwrap(),
        "another window gets its own handle"
    );
    assert_ne!(
        first,
        insert("workspace", "other-session", "e1", Some(zulu)).unwrap(),
        "another session gets its own handle"
    );

    state
        .thumbnail_handles
        .cancel_entries("workspace", &[EntryId("e1".into())]);
    assert_eq!(
        first,
        insert("workspace", &sess.session_id, "e1", Some(zulu)).unwrap(),
        "cancel stops the in-flight token only; the registration keeps its handle"
    );
}

#[tokio::test]
async fn thumb_protocol_serves_bytes_with_an_immutable_cache_header() {
    // R59-F C2: a successful handle fetch is cacheable by WebView2 for a day;
    // refusals stay no-store and window fencing is unchanged.
    let creds = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
    let dir = tempfile::tempdir().unwrap();
    let remote = Arc::new(StaticThumbRemote::default());
    let state = AppState::with_thumbnail_services(
        "thumb-header-test".into(),
        Some(Arc::new(FakeAuth::default())),
        creds,
        Arc::new(FakeDrive::new(DriveScenario::Normal)),
        Some(remote.clone()),
        Some(dir.path().to_path_buf()),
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
            EntryId("file-image".into()),
            Some("2026-11-01T00:00:00Z".to_owned()),
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    let uri: tauri::http::Uri = thumb_handle_url(&handle).parse().unwrap();

    let res = thumb_http_response_async(&state, "workspace", &uri).await;
    assert_eq!(res.status(), 200);
    assert_eq!(
        res.headers()["Cache-Control"],
        "private, max-age=86400, immutable"
    );
    assert_eq!(res.headers()["Content-Type"], "image/png");
    assert_eq!(res.body(), PNG_1X1);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 1);

    // Repeated fetch for the same entry hits the backend cache (no new fetch).
    let again = thumb_http_response_async(&state, "workspace", &uri).await;
    assert_eq!(again.status(), 200);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 1);

    // A foreign window is still refused and the refusal stays no-store.
    let foreign = thumb_http_response_async(&state, "viewer-1", &uri).await;
    assert_eq!(foreign.status(), 404);
    assert_eq!(foreign.headers()["Cache-Control"], "no-store");
}

#[tokio::test]
async fn thc_b07_settings_clear_local_index_cache_clears_index_disk_and_memory_caches() {
    use mypikpak_core::{
        capability::CapabilityService,
        search::{SearchClock, SearchIndexStore, SearchService},
        settings::SearchCachePort,
    };
    use mypikpak_desktop::wiring::settings::DesktopSearchCachePort;
    use mypikpak_domain::search::SearchIndexPhase;
    use mypikpak_provider_fake::search::{FakeSearchSource, SearchScenario};
    use mypikpak_storage_sqlite::SqliteTransferStore;

    struct TestClock;
    impl SearchClock for TestClock {
        fn now_ms(&self) -> i64 {
            1_762_000_000_000
        }
    }

    let creds = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
    let dir = tempfile::tempdir().unwrap();
    let db_store = Arc::new(SqliteTransferStore::open(&dir.path().join("index.sqlite")).unwrap());
    let remote = Arc::new(StaticThumbRemote::default());
    let state = AppState::with_thumbnail_services(
        "thumb-clear-test".into(),
        Some(Arc::new(FakeAuth::default())),
        creds,
        Arc::new(FakeDrive::new(DriveScenario::Normal)),
        Some(remote.clone()),
        Some(dir.path().to_path_buf()),
        None,
    )
    .unwrap();
    let capability = Arc::new(
        CapabilityService::new(
            include_str!("../../../specs/providers/pikpak/catalog.json"),
            &[],
        )
        .unwrap(),
    );
    let search = Arc::new(SearchService::new(
        capability,
        state.session.clone(),
        Some(Arc::new(FakeSearchSource::new(
            SearchScenario::Normal,
            None,
        ))),
        Some(db_store as Arc<dyn SearchIndexStore>),
        None,
        Arc::new(TestClock),
    ));
    let cache_port = DesktopSearchCachePort::new(search.clone(), state.thumbnails.clone());
    let snap = state.session.restore_or_get_session().await.unwrap();
    let sess = snap.session.as_ref().unwrap();
    let account = Account::A.credential().account_scope;

    // 1. Populate local search index for Account A via SearchService build.
    for _ in 0..200 {
        if search.status(&sess.session_id).unwrap().phase == SearchIndexPhase::Active {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        search.status(&sess.session_id).unwrap().phase,
        SearchIndexPhase::Active
    );
    search.set_cache_bytes_debounce_for_test(Duration::from_millis(1));
    let _ = search.cache_bytes(&sess.session_id).unwrap();
    let mut initial_bytes = None;
    for _ in 0..500 {
        if let Some(bytes) = search.cache_bytes(&sess.session_id).unwrap() {
            initial_bytes = Some(bytes);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        initial_bytes.is_some_and(|b| b > 0),
        "search index should have non-zero cache bytes before clear"
    );

    // 2. Populate thumbnail in-memory + disk cache via thumb protocol fetch.
    let handle = state
        .thumbnail_handles
        .insert(
            "workspace",
            &sess.session_id,
            account.clone(),
            EntryId("file-image".into()),
            Some("2026-11-01T00:00:00Z".to_owned()),
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    let uri: tauri::http::Uri = thumb_handle_url(&handle).parse().unwrap();
    let res = thumb_http_response_async(&state, "workspace", &uri).await;
    assert_eq!(res.status(), 200);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
    let disk_probe = DiskThumbnailCache::new(dir.path().to_path_buf(), 512 * 1024 * 1024);
    // THC-B09: the response no longer waits for the disk write, so wait here for
    // the fire-and-forget put to land before clearing.
    let mut written = false;
    for _ in 0..400 {
        if disk_probe.account_bytes(&account) > 0 {
            written = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(written, "a fetched thumbnail must reach the disk cache");
    assert!(disk_probe.account_bytes(&account) > 0);
    assert!(
        state
            .thumbnails
            .cache_bytes_for_session(&sess.session_id)
            .unwrap()
            > 0
    );

    // 3. Trigger Settings "清理本地索引缓存" (DesktopSearchCachePort::clear_account).
    let remaining_bytes = cache_port.clear_account(&sess.session_id).await.unwrap();
    assert_eq!(remaining_bytes, 0);

    // 4. Verify index, disk cache, and in-memory thumbnail cache are all cleared.
    assert_eq!(search.cache_bytes(&sess.session_id).unwrap(), Some(0));
    assert_eq!(disk_probe.account_bytes(&account), 0);
    assert_eq!(
        state
            .thumbnails
            .cache_bytes_for_session(&sess.session_id)
            .unwrap(),
        0
    );
}

/// DSP-B06: `folder_display_modes` lives in the same database as the search
/// index, but it is user preference, not derived cache — the Settings
/// "清理本地索引缓存" path must empty the index and leave every mode row.
#[tokio::test]
async fn dsp_f1_settings_clear_local_index_cache_keeps_folder_display_modes() {
    use mypikpak_core::{
        capability::CapabilityService,
        drive::FolderDisplayStore,
        search::{SearchClock, SearchIndexStore, SearchService},
        settings::SearchCachePort,
    };
    use mypikpak_desktop::wiring::settings::DesktopSearchCachePort;
    use mypikpak_domain::{
        drive::{FolderDisplayModeUpdate, SortDirection, SortField, ViewType},
        search::SearchIndexPhase,
    };
    use mypikpak_provider_fake::search::{FakeSearchSource, SearchScenario};
    use mypikpak_storage_sqlite::SqliteTransferStore;

    struct TestClock;
    impl SearchClock for TestClock {
        fn now_ms(&self) -> i64 {
            1_762_000_000_000
        }
    }

    let creds = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
    let dir = tempfile::tempdir().unwrap();
    let db_store =
        Arc::new(SqliteTransferStore::open(&dir.path().join("display-and-index.sqlite")).unwrap());
    let remote = Arc::new(StaticThumbRemote::default());
    let state = AppState::with_thumbnail_services(
        "dsp-f1-clear-test".into(),
        Some(Arc::new(FakeAuth::default())),
        creds,
        Arc::new(FakeDrive::new(DriveScenario::Normal)),
        Some(remote),
        Some(dir.path().to_path_buf()),
        None,
    )
    .unwrap();
    let capability = Arc::new(
        CapabilityService::new(
            include_str!("../../../specs/providers/pikpak/catalog.json"),
            &[],
        )
        .unwrap(),
    );
    let search = Arc::new(SearchService::new(
        capability,
        state.session.clone(),
        Some(Arc::new(FakeSearchSource::new(
            SearchScenario::Normal,
            None,
        ))),
        Some(db_store.clone() as Arc<dyn SearchIndexStore>),
        None,
        Arc::new(TestClock),
    ));
    let cache_port = DesktopSearchCachePort::new(search.clone(), state.thumbnails.clone());
    let snap = state.session.restore_or_get_session().await.unwrap();
    let sess = snap.session.as_ref().unwrap();
    let account = state.session.committed_account(&sess.session_id).unwrap();

    for _ in 0..200 {
        if search.status(&sess.session_id).unwrap().phase == SearchIndexPhase::Active {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        search.status(&sess.session_id).unwrap().phase,
        SearchIndexPhase::Active
    );
    search.set_cache_bytes_debounce_for_test(Duration::from_millis(1));
    let _ = search.cache_bytes(&sess.session_id).unwrap();
    let mut initial_bytes = None;
    for _ in 0..500 {
        if let Some(bytes) = search.cache_bytes(&sess.session_id).unwrap() {
            initial_bytes = Some(bytes);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(initial_bytes.is_some_and(|b| b > 0));

    for (folder_key, view_type) in [("folder:docs", ViewType::List), ("global", ViewType::Grid)] {
        db_store
            .set(
                &account,
                &FolderDisplayModeUpdate {
                    folder_key: folder_key.to_owned(),
                    sort_field: Some(SortField::Name),
                    sort_direction: Some(SortDirection::Asc),
                    pin_folders_top: Some(true),
                    view_type: Some(view_type),
                    order_setting_global: None,
                    view_setting_global: None,
                    updated_at_ms: 100,
                },
            )
            .unwrap();
    }
    assert_eq!(db_store.list(&account).unwrap().len(), 2);

    let remaining_bytes = cache_port.clear_account(&sess.session_id).await.unwrap();
    assert_eq!(remaining_bytes, 0);
    assert_eq!(search.cache_bytes(&sess.session_id).unwrap(), Some(0));

    let kept = db_store.list(&account).unwrap();
    assert_eq!(kept.len(), 2, "display modes must survive a cache clear");
    let folder = db_store.get(&account, "folder:docs").unwrap().unwrap();
    assert_eq!(folder.sort_field, Some(SortField::Name));
    assert_eq!(folder.sort_direction, Some(SortDirection::Asc));
    assert_eq!(folder.pin_folders_top, Some(true));
    assert_eq!(folder.view_type, Some(ViewType::List));
}

// --- THC-S14: direct grid links in the handles DTO -------------------------

use mypikpak_desktop::ipc::dto::drive::{
    DriveThumbnailHandlesInputDto, DriveThumbnailRequestItemDto, DriveThumbnailSizeDto,
};
use std::collections::HashMap;

/// Remote with controllable grid links and dead-link reports.
#[derive(Default)]
struct DirectLinkRemote {
    links: std::sync::Mutex<HashMap<String, String>>,
    bytes_calls: AtomicUsize,
    refresh_calls: AtomicUsize,
    dead: std::sync::Mutex<Vec<(String, String)>>,
}

impl ThumbnailContentRemote for DirectLinkRemote {
    fn thumbnail_bytes<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.bytes_calls.fetch_add(1, Ordering::SeqCst);
            Ok(PNG_1X1.to_vec())
        })
    }
    fn refresh_thumbnail_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
    ) -> DriveFuture<'a, ()> {
        Box::pin(async move {
            self.refresh_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
    fn known_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_ids: &'a [EntryId],
        size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, mypikpak_domain::settings::SecretText)>> {
        Box::pin(async move {
            if size != ThumbnailSize::Grid {
                return Ok(Vec::new());
            }
            let links = self.links.lock().unwrap();
            Ok(entry_ids
                .iter()
                .filter_map(|id| {
                    links.get(&id.0).map(|url| {
                        (
                            id.clone(),
                            mypikpak_domain::settings::SecretText::new(url.clone()),
                        )
                    })
                })
                .collect())
        })
    }
    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_id: &'a EntryId,
        dead_url: &'a mypikpak_domain::settings::SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async move {
            self.dead
                .lock()
                .unwrap()
                .push((entry_id.0.clone(), dead_url.expose().to_owned()));
            Ok(())
        })
    }
}

fn thumb_entry(entry_id: &str, retry: Option<bool>) -> DriveThumbnailRequestItemDto {
    DriveThumbnailRequestItemDto {
        entry_id: entry_id.to_owned(),
        modified_at: None,
        retry,
        upgrade: None,
    }
}

fn upgrade_entry(entry_id: &str) -> DriveThumbnailRequestItemDto {
    DriveThumbnailRequestItemDto {
        entry_id: entry_id.to_owned(),
        modified_at: None,
        retry: None,
        upgrade: Some(true),
    }
}

async fn thumb_state(
    instance: &str,
    dir: &tempfile::TempDir,
    remote: Arc<DirectLinkRemote>,
) -> (mypikpak_desktop::wiring::AppState, String) {
    let state = AppState::with_thumbnail_services(
        instance.into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        Arc::new(FakeDrive::new(DriveScenario::Normal)),
        Some(remote),
        Some(dir.path().to_path_buf()),
        None,
    )
    .unwrap();
    let snap = state.session.restore_or_get_session().await.unwrap();
    let sid = snap.session.as_ref().unwrap().session_id.clone();
    (state, sid)
}

/// THC-S14 (PR-4/PR-5): for the GRID rendition, an entry with a known valid
/// link is answered with the CDN URL itself (no handle), and the issued URL is
/// remembered per window for a later dead-report. Large entries always keep a
/// handle.
#[tokio::test]
async fn thc_s14_handles_dto_direct_url_for_grid_only() {
    let remote = Arc::new(DirectLinkRemote::default());
    let dir = tempfile::tempdir().unwrap();
    remote.links.lock().unwrap().insert(
        "img-1".into(),
        "https://sg-thumbnail-drive.mypikpak.com/s/img-1?sig=a&expire=99999999999".into(),
    );
    let (state, sid) = thumb_state("s14-grid", &dir, remote.clone()).await;

    // Grid: img-1 known => direct URL; img-2 unknown => handle.
    let dto = DriveThumbnailHandlesInputDto {
        expected_session_id: sid.clone(),
        entries: vec![thumb_entry("img-1", None), thumb_entry("img-2", None)],
        size: None,
    };
    let out = mypikpak_desktop::commands::drive::issue_thumbnail_handles(&state, "workspace", &dto)
        .await
        .unwrap();
    let img1 = out.iter().find(|h| h.entry_id == "img-1").unwrap();
    assert_eq!(
        img1.url, "https://sg-thumbnail-drive.mypikpak.com/s/img-1?sig=a&expire=99999999999",
        "the known grid link is returned directly (THC-S14)"
    );
    let img2 = out.iter().find(|h| h.entry_id == "img-2").unwrap();
    assert!(
        img2.url.starts_with("http://mypikpak-thumb.localhost/")
            || img2.url.starts_with("mypikpak-thumb://localhost/"),
        "an unknown grid entry still gets a handle: {}",
        img2.url
    );
    assert_eq!(remote.bytes_calls.load(Ordering::SeqCst), 0);

    // Large rendition: never a direct URL, always a handle.
    let large = DriveThumbnailHandlesInputDto {
        expected_session_id: sid.clone(),
        entries: vec![thumb_entry("img-1", None)],
        size: Some(DriveThumbnailSizeDto::Large),
    };
    let out =
        mypikpak_desktop::commands::drive::issue_thumbnail_handles(&state, "workspace", &large)
            .await
            .unwrap();
    assert!(
        out[0].url.contains("mypikpak-thumb"),
        "a large entry is a handle: {}",
        out[0].url
    );
}

/// THC-S14 (PR-4): the retry entry is served by the handle path and reports
/// the URL the host issued as dead.
#[tokio::test]
async fn thc_s14_retry_reports_the_issued_link() {
    let remote = Arc::new(DirectLinkRemote::default());
    let issued = "https://z01a-thumbnail-drive.mypikpak.com/s/img-1?sig=a&expire=99999999999";
    remote
        .links
        .lock()
        .unwrap()
        .insert("img-1".into(), issued.to_owned());
    let dir = tempfile::tempdir().unwrap();
    let (state, sid) = thumb_state("s14-retry", &dir, remote.clone()).await;

    // First request: direct issuance remembers the URL for this window.
    let direct = DriveThumbnailHandlesInputDto {
        expected_session_id: sid.clone(),
        entries: vec![thumb_entry("img-1", None)],
        size: None,
    };
    let out =
        mypikpak_desktop::commands::drive::issue_thumbnail_handles(&state, "workspace", &direct)
            .await
            .unwrap();
    assert_eq!(out[0].url, issued);
    assert!(
        state
            .thumbnail_handles
            .has_direct_link_for_test("workspace", &sid, "img-1")
    );

    // Retry: no remembered URL is handed back; the entry goes to a handle and
    // the host reports the dead URL to the provider.
    let retry = DriveThumbnailHandlesInputDto {
        expected_session_id: sid.clone(),
        entries: vec![thumb_entry("img-1", Some(true))],
        size: None,
    };
    let out =
        mypikpak_desktop::commands::drive::issue_thumbnail_handles(&state, "workspace", &retry)
            .await
            .unwrap();
    assert!(
        out[0].url.contains("mypikpak-thumb"),
        "retry is the handle path: {}",
        out[0].url
    );
    assert_eq!(
        remote.dead.lock().unwrap().as_slice(),
        &[("img-1".to_owned(), issued.to_owned())],
        "report_dead_link is called with the remembered URL"
    );
    // The remembered URL is consumed: a second retry has nothing to report.
    let _ = mypikpak_desktop::commands::drive::issue_thumbnail_handles(&state, "workspace", &retry)
        .await
        .unwrap();
    assert_eq!(remote.dead.lock().unwrap().len(), 1);
}

/// THC-S16: a grid upgrade entry answered Direct is served the CDN URL; one
/// answered non-Direct (link not yet known) gets NO DTO entry, NO new handle
/// and NO prepare — the UI keeps its existing live handle.
#[tokio::test]
async fn thc_s16_upgrade_remote_issues_no_handle_and_no_prepare() {
    let remote = Arc::new(DirectLinkRemote::default());
    remote.links.lock().unwrap().insert(
        "known".into(),
        "https://sg-thumbnail-drive.mypikpak.com/s/known?sig=a&expire=99999999999".into(),
    );
    let dir = tempfile::tempdir().unwrap();
    let (state, sid) = thumb_state("s16-upgrade", &dir, remote.clone()).await;

    let input = DriveThumbnailHandlesInputDto {
        expected_session_id: sid.clone(),
        entries: vec![upgrade_entry("known"), upgrade_entry("unknown")],
        size: None,
    };
    let out =
        mypikpak_desktop::commands::drive::issue_thumbnail_handles(&state, "workspace", &input)
            .await
            .unwrap();
    // Only the Direct-answered upgrade comes back, with the CDN URL.
    assert_eq!(
        out.len(),
        1,
        "the non-direct upgrade echoes no entry: {} entries",
        out.len()
    );
    assert_eq!(out[0].entry_id, "known");
    assert!(
        out[0]
            .url
            .starts_with("https://sg-thumbnail-drive.mypikpak.com/"),
        "a known-link upgrade is served the direct URL: {}",
        out[0].url
    );
    // "unknown" got no handle slot and no prepare: give any (mistakenly)
    // spawned prepare task a chance to run before counting.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(remote.refresh_calls.load(Ordering::SeqCst), 0);
    assert_eq!(remote.bytes_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn aph_r1_actor_photo_handles_are_versioned_and_protocol_serves_jpeg() {
    use mypikpak_core::library::{LibraryService, LibraryStore};
    use mypikpak_desktop::wiring::ThumbnailHandleRegistry;
    use mypikpak_storage_sqlite::SqliteTransferStore;

    let creds = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("photos.sqlite")).unwrap());
    let mut state = AppState::with_drive(
        "actor-photo-protocol".into(),
        Some(Arc::new(FakeAuth::default())),
        creds,
        true,
        None,
    )
    .unwrap();
    let snap = state.session.restore_or_get_session().await.unwrap();
    let sess = snap.session.as_ref().unwrap();
    let account = sess.account_scope.clone();
    rusqlite::Connection::open(dir.path().join("photos.sqlite"))
        .unwrap()
        .execute_batch(&format!(
            "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name,work_count)
             VALUES (7,'{account}','actor','Ada','ada',1);"
        ))
        .unwrap();
    let jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];
    store
        .save_actor_photo(&account, "ada", "ok", 1234, 1, Some(&jpeg))
        .unwrap();
    state.library = Some(Arc::new(LibraryService::new(
        state.session.clone(),
        store.clone(),
    )));

    let registry = ThumbnailHandleRegistry::default();
    let first = registry
        .insert_actor_photo(
            "workspace",
            &sess.session_id,
            account.clone(),
            7,
            1234,
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    let again = registry
        .insert_actor_photo(
            "workspace",
            &sess.session_id,
            account.clone(),
            7,
            1234,
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    assert_eq!(first, again, "the same photo keeps its handle");
    let newer = registry
        .insert_actor_photo(
            "workspace",
            &sess.session_id,
            account.clone(),
            7,
            2000,
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    assert_ne!(first, newer, "a new photoAt gets a new handle");

    let handle = state
        .thumbnail_handles
        .insert_actor_photo(
            "workspace",
            &sess.session_id,
            account.clone(),
            7,
            1234,
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    let uri: tauri::http::Uri = thumb_handle_url(&handle).parse().unwrap();
    let res = thumb_http_response_async(&state, "workspace", &uri).await;
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers()["Content-Type"], "image/jpeg");
    assert_eq!(
        res.headers()["Cache-Control"],
        "private, max-age=86400, immutable"
    );
    assert_eq!(res.body().as_slice(), jpeg.as_slice());

    // A stale version has no row -> 404, foreign window -> 404.
    let stale_handle = state
        .thumbnail_handles
        .insert_actor_photo(
            "workspace",
            &sess.session_id,
            account.clone(),
            7,
            9999,
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    let stale_uri: tauri::http::Uri = thumb_handle_url(&stale_handle).parse().unwrap();
    assert_eq!(
        thumb_http_response_async(&state, "workspace", &stale_uri)
            .await
            .status(),
        404
    );
    assert_eq!(
        thumb_http_response_async(&state, "viewer-1", &uri)
            .await
            .status(),
        404
    );
}

#[tokio::test]
async fn aph_r8_actor_photo_log_lines_carry_no_name_or_address() {
    use mypikpak_core::library::{LibraryService, LibraryStore};
    use mypikpak_desktop::platform::diag::{init_file_logger, set_debug_enabled};
    use mypikpak_storage_sqlite::SqliteTransferStore;

    let creds = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("photos.sqlite")).unwrap());
    let mut state = AppState::with_drive(
        "actor-photo-logs".into(),
        Some(Arc::new(FakeAuth::default())),
        creds,
        true,
        None,
    )
    .unwrap();
    let snap = state.session.restore_or_get_session().await.unwrap();
    let sess = snap.session.as_ref().unwrap();
    let account = sess.account_scope.clone();
    rusqlite::Connection::open(dir.path().join("photos.sqlite"))
        .unwrap()
        .execute_batch(&format!(
            "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name,work_count)
             VALUES (9,'{account}','actor','UniqueActorName','uniqueactorname',1);"
        ))
        .unwrap();
    let jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 4, 5, 6];
    store
        .save_actor_photo(&account, "uniqueactorname", "ok", 4321, 1, Some(&jpeg))
        .unwrap();
    state.library = Some(Arc::new(LibraryService::new(
        state.session.clone(),
        store.clone(),
    )));

    let logs = tempfile::tempdir().unwrap();
    init_file_logger(logs.path());
    set_debug_enabled(true);

    let handle = state
        .thumbnail_handles
        .insert_actor_photo(
            "workspace",
            &sess.session_id,
            account.clone(),
            9,
            4321,
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    let uri: tauri::http::Uri = thumb_handle_url(&handle).parse().unwrap();
    let res = thumb_http_response_async(&state, "workspace", &uri).await;
    assert_eq!(res.status(), 200);

    let log = std::fs::read_to_string(logs.path().join("logs").join("mypikpak.log")).unwrap();
    assert!(
        log.contains("kind=actor_photo"),
        "the actor photo request must be logged: {log}"
    );
    for secret in [
        "UniqueActorName",
        "uniqueactorname",
        "https://c0.jdbstatic.com",
        "https://awsimgsrc.dmm.co.jp",
    ] {
        assert!(
            !log.contains(secret),
            "actor photo logs must not carry {secret}: {log}"
        );
    }
}

#[test]
fn aph_r1_actor_photo_handles_200_actors_and_eviction_past_4096() {
    use mypikpak_desktop::wiring::ThumbnailHandleRegistry;

    let registry = ThumbnailHandleRegistry::default();
    let mut handles = std::collections::HashSet::new();
    for entity in 1..=200 {
        let handle = registry
            .insert_actor_photo(
                "workspace",
                "s",
                "a".into(),
                entity,
                100,
                ThumbnailCancelToken::default(),
            )
            .unwrap();
        assert!(handles.insert(handle.clone()));
        assert_eq!(
            handle,
            registry
                .insert_actor_photo(
                    "workspace",
                    "s",
                    "a".into(),
                    entity,
                    100,
                    ThumbnailCancelToken::default(),
                )
                .unwrap()
        );
    }
    let mut oldest = None;
    for entity in 201..=4_300 {
        let handle = registry
            .insert_actor_photo(
                "workspace",
                "s",
                "a".into(),
                entity,
                100,
                ThumbnailCancelToken::default(),
            )
            .unwrap();
        if entity == 201 {
            oldest = Some(handle);
        }
    }
    assert!(
        registry
            .get_for_window(oldest.as_deref().unwrap(), "workspace")
            .is_none(),
        "inserts beyond 4,096 evict the oldest handle"
    );
    assert!(
        registry
            .insert_actor_photo(
                "workspace",
                "s",
                "a".into(),
                4_300,
                100,
                ThumbnailCancelToken::default(),
            )
            .is_some()
    );
}
