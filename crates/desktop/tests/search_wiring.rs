use std::{sync::Arc, time::Duration};

use mypikpak_core::search::SearchIndexStore;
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
