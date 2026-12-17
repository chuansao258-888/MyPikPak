#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use mypikpak_core::search::{LEGACY_EPOCH_THRESHOLD_MS, SearchIndexStore};
use mypikpak_desktop::{
    platform::credentials::FakeCredentialStore,
    wiring::{AppState, SearchAssembly},
};
use mypikpak_domain::{drive::FolderCreateOutcome, search::SearchIndexPhase};
use mypikpak_provider_fake::{
    auth::Account,
    drive::{DriveScenario, FakeDrive},
    search::{FakeSearchSource, SearchScenario},
};
use mypikpak_storage_sqlite::SqliteTransferStore;

#[test]
fn drive_write_through_reaches_app_state_search_service() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(SqliteTransferStore::open(&dir.path().join("search.sqlite")).unwrap());
        let tree = FakeDrive::new_shared_tree();
        let state = AppState::with_search_services(
            "search-wiring-test".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            Arc::new(FakeDrive::with_tree(tree, DriveScenario::Normal)),
            None,
            SearchAssembly::new(
                Some(Arc::new(FakeSearchSource::new(
                    SearchScenario::Normal,
                    None,
                ))),
                Some(store as Arc<dyn SearchIndexStore>),
                None,
            ),
        )
        .unwrap();

        let projection = state.session.restore_or_get_session().await.unwrap();
        let sid = projection.session.unwrap().session_id;

        let mut ready = false;
        for _ in 0..400 {
            let status = state.search.status(&sid).unwrap();
            if status.phase == SearchIndexPhase::Active {
                ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(ready, "search index did not become ready");

        let outcome = state
            .drive
            .create_folder(&sid, "req-wiring-1", None, "WiredSearchFolder".into())
            .await
            .unwrap();
        assert!(matches!(outcome, FolderCreateOutcome::Created(_)));

        let page = state
            .search
            .query(&sid, "WiredSearchFolder", None, None)
            .await
            .unwrap();
        assert!(
            page.hits
                .iter()
                .any(|hit| hit.entry.name == "WiredSearchFolder"),
            "expected drive write-through to reach AppState.search, got {:?}",
            page.hits
        );
    });
}

#[test]
fn search_clock_wiring_uses_wall_clock_utc_epoch_ms() {
    let before = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let assembly = SearchAssembly::new(None, None, None);
    let clock_now = assembly.clock.now_ms();
    let monotonic = assembly.clock.monotonic_ms();
    let after = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;

    assert!(
        clock_now >= LEGACY_EPOCH_THRESHOLD_MS,
        "expected epoch ms >= 10^12, got {clock_now}"
    );
    assert!(
        clock_now >= before && clock_now <= after + 1_000,
        "expected search clock ({clock_now}) ~= SystemTime::now() ({before}..={after})"
    );
    assert!(
        monotonic < LEGACY_EPOCH_THRESHOLD_MS,
        "expected monotonic_ms to remain process-relative, got {monotonic}"
    );
}
