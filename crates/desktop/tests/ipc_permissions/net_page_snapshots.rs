//! STU-B04/STU-B06: the network-only first pages persist a secret-free
//! snapshot per account and serve it before the server read.

use crate::ipc_common::*;

use mypikpak_core::page_snapshot::PageSnapshotStore;
use mypikpak_core::share::ShareRemote;
use mypikpak_core::trash::TrashRemote;
use mypikpak_desktop::wiring::SearchAssembly;
use mypikpak_provider_fake::share::{FakeShare, ShareScenario};
use mypikpak_provider_fake::trash::TrashScenario;

fn app_with_state(state: AppState) -> tauri::App<MockRuntime> {
    mock_builder()
        .manage(state)
        .invoke_handler(export::builder().invoke_handler())
        .build(tauri::generate_context!())
        .unwrap()
}

fn store_at(dir: &std::path::Path) -> Arc<SqliteTransferStore> {
    Arc::new(SqliteTransferStore::open(&dir.join("snapshots.sqlite")).unwrap())
}

fn state_with_snapshots(mut state: AppState, db: &Arc<SqliteTransferStore>) -> AppState {
    state.set_page_snapshots(db.clone());
    state
}

#[test]
fn stubb04_trash_snapshot_paints_first_and_excludes_secrets() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let db = store_at(dir.path());
        let (drive, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            TrashScenario::Normal,
        );
        let mut state = AppState::with_services(
            "net-snap-trash".into(),
            Some(Arc::new(FakeAuth::default())),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            true,
            Some(drive),
            Some(trash as Arc<dyn TrashRemote>),
            Some(Arc::new(|| Some("token-trash".into()))),
        )
        .unwrap();
        state = state_with_snapshots(state, &db);
        let app = app_with_state(state);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;

        let seeded = r#"{"items":[{"id":"seed-trash","name":"快照文件.pdf","kind":"file","category":"doc","sizeBytes":null,"deletedAt":null,"originalParentId":null,"originalPathLabel":"全部文件","retentionLabel":null}],"nextCursor":null,"discoveredTotalCount":1,"scopeEpoch":0}"#;
        PageSnapshotStore::save(db.as_ref(), "synthetic-a", "trash:first:all:desc", seeded)
            .unwrap();

        // Cold entry: the persisted snapshot answers before any server read.
        let cold = invoke(
            &workspace,
            "trash_snapshot",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(cold["items"][0]["id"], "seed-trash");
        assert_eq!(cold["discoveredTotalCount"], 1);

        // The first server page replaces the stored snapshot.
        invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        let stored = PageSnapshotStore::load(db.as_ref(), "synthetic-a", "trash:first:all:desc")
            .unwrap()
            .unwrap();
        assert!(stored.contains("trash-video-1"));
        assert!(!stored.contains("accessToken"));
        assert!(!stored.contains("token"));
        // STU-B06: a snapshot never leaks to another account.
        assert_eq!(
            PageSnapshotStore::load(db.as_ref(), "synthetic-b", "trash:first:all:desc").unwrap(),
            None
        );
        assert_eq!(cold["items"][0]["name"], "快照文件.pdf");
    });
}

#[test]
fn stubb04_shares_snapshot_excludes_share_urls_and_passcodes() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let db = store_at(dir.path());
        let share = Arc::new(FakeShare::new(ShareScenario::ListMixedStatuses));
        let drive = Arc::new(FakeDrive::new(DriveScenario::Normal));
        let mut state = AppState::with_share(
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            drive,
            Some(share as Arc<dyn ShareRemote>),
            Arc::new(|| Some("token-share".into())),
        )
        .unwrap();
        state = state_with_snapshots(state, &db);
        let app = app_with_state(state);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;

        let seeded = r#"{"items":[{"id":"seed-share","name":"快照分享.mp4","status":"active","expirationDisplayLabel":null,"createdAt":null,"modifiedAt":null,"sizeBytes":null,"viewCount":null,"saveCount":null,"followerCount":null,"fileCount":null}],"nextCursor":null,"counts":{"all":1,"active":1,"expired":0}}"#;
        PageSnapshotStore::save(
            db.as_ref(),
            "synthetic-a",
            "shares:first:all:created",
            seeded,
        )
        .unwrap();

        let cold = invoke(
            &workspace,
            "share_snapshot",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(cold["items"][0]["id"], "seed-share");

        invoke(
            &workspace,
            "share_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        let stored =
            PageSnapshotStore::load(db.as_ref(), "synthetic-a", "shares:first:all:created")
                .unwrap()
                .unwrap();
        for forbidden in [
            "shareUrl",
            "share_url",
            "passcode",
            "accessToken",
            "refreshToken",
            "DEMO-",
        ] {
            assert!(
                !stored.contains(forbidden),
                "snapshot leaked {forbidden}: {stored}"
            );
        }
        assert_eq!(
            PageSnapshotStore::load(db.as_ref(), "synthetic-b", "shares:first:all:created")
                .unwrap(),
            None
        );
    });
}

#[test]
fn stubb04_cloud_snapshot_excludes_media_urls_and_reconciles_from_listing() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let db = store_at(dir.path());
        let fake_cloud = Arc::new(FakeCloud::new(CloudScenario::Normal));
        let mut state = AppState::with_cloud_services(
            "net-snap-cloud".into(),
            Arc::new(FakeAuth::default()),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            Arc::new(FakeDrive::new(DriveScenario::Normal)),
            TransferAssembly {
                remote: None,
                store: Some(db.clone() as Arc<dyn mypikpak_core::transfers::ports::TransferStore>),
                ledger: Some(
                    db.clone() as Arc<dyn mypikpak_core::ledger::ports::SubmissionLedgerStore>
                ),
                fs: Arc::new(DisabledFs),
                clock: Arc::new(MonotonicClock::new()),
                picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
                default_directory: None,
            },
            Some(fake_cloud as Arc<dyn CloudRemote>),
            None,
            SearchAssembly::new(None, None, None),
        )
        .unwrap();
        state = state_with_snapshots(state, &db);
        let app = app_with_state(state);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;

        let seeded = r#"{"tasks":[{"taskId":"seed-task","kind":"url","state":"running","fileName":"快照任务.bin","sizeBytes":1024,"progressPermille":300,"errorCode":null}],"nextCursor":null,"pending":[]}"#;
        PageSnapshotStore::save(db.as_ref(), "synthetic-a", "cloud:first", seeded).unwrap();

        let cold = invoke(
            &workspace,
            "cloud_tasks_snapshot",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(cold["tasks"][0]["taskId"], "seed-task");

        invoke(
            &workspace,
            "cloud_list_tasks",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        let stored = PageSnapshotStore::load(db.as_ref(), "synthetic-a", "cloud:first")
            .unwrap()
            .unwrap();
        for forbidden in [
            "thumbnailUrl",
            "thumbnail_url",
            "accessToken",
            "refreshToken",
            "https://",
            "magnet:",
        ] {
            assert!(
                !stored.contains(forbidden),
                "snapshot leaked {forbidden}: {stored}"
            );
        }
        assert_eq!(
            PageSnapshotStore::load(db.as_ref(), "synthetic-b", "cloud:first").unwrap(),
            None
        );
    });
}

#[test]
fn uxc_c_old_share_snapshot_without_kind_loads() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let db = store_at(dir.path());
        let share = Arc::new(FakeShare::new(ShareScenario::ListMixedStatuses));
        let drive = Arc::new(FakeDrive::new(DriveScenario::Normal));
        let mut state = AppState::with_share(
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            drive,
            Some(share as Arc<dyn ShareRemote>),
            Arc::new(|| Some("token-share".into())),
        )
        .unwrap();
        state = state_with_snapshots(state, &db);
        let app = app_with_state(state);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;

        // The pre-SHR-03 snapshot has no `entryKind`; serde default keeps it loadable.
        let seeded = r#"{"items":[{"id":"seed-share","name":"快照分享.mp4","status":"active","expirationDisplayLabel":null,"createdAt":null,"modifiedAt":null,"sizeBytes":null,"viewCount":null,"saveCount":null,"followerCount":null,"fileCount":null}],"nextCursor":null,"counts":{"all":1,"active":1,"expired":0}}"#;
        PageSnapshotStore::save(
            db.as_ref(),
            "synthetic-a",
            "shares:first:all:created",
            seeded,
        )
        .unwrap();

        let cold = invoke(
            &workspace,
            "share_snapshot",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(cold["items"][0]["id"], "seed-share");
        assert_eq!(cold["items"][0]["entryKind"], Value::Null);
    });
}
