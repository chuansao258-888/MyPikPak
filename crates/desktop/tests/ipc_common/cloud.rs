pub use std::path::Path;

pub use mypikpak_core::{
    cloud::ports::{ArchiveRemote, CloudRemote},
    ledger::{
        IssueOutcome, OperationKind, Submission, SubmissionStatus, ports::SubmissionLedgerStore,
    },
};
pub use mypikpak_desktop::{
    platform::{
        clock::MonotonicClock,
        pickers::{FakeDirectoryPicker, FakePick},
        transfer_fs::DisabledFs,
    },
    wiring::{SearchAssembly, TransferAssembly},
};
pub use mypikpak_domain::{
    cloud::{TarTaskSnapshot, TarTaskState},
    transfers::OperationId,
};
pub use mypikpak_provider_fake::{
    cloud::{ArchiveScenario, CloudScenario, FakeArchive, FakeCloud},
    drive::{DriveScenario, FakeDrive},
};
pub use mypikpak_storage_sqlite::SqliteTransferStore;

pub use super::*;

pub fn app_in(
    dir: &Path,
    cloud: Option<CloudScenario>,
    archive: Option<ArchiveScenario>,
) -> (
    tauri::App<MockRuntime>,
    Frames,
    Arc<FakeCloud>,
    Arc<FakeArchive>,
) {
    let (send, frames) = mpsc::unbounded_channel();
    let store = Arc::new(SqliteTransferStore::open(&dir.join("store.sqlite")).unwrap());
    let fake_cloud = Arc::new(FakeCloud::new(cloud.unwrap_or(CloudScenario::Normal)));
    let fake_archive = Arc::new(FakeArchive::new(
        archive.unwrap_or(ArchiveScenario::ZipPlain),
    ));
    let state = AppState::with_cloud_services(
        "cloud-ipc".into(),
        Arc::new(FakeAuth::default()),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        Arc::new(FakeDrive::new(DriveScenario::Normal)),
        TransferAssembly {
            remote: None,
            store: Some(store.clone()),
            ledger: Some(store),
            fs: Arc::new(DisabledFs),
            clock: Arc::new(MonotonicClock::new()),
            picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
            default_directory: None,
        },
        cloud.map(|_| fake_cloud.clone() as Arc<dyn CloudRemote>),
        archive.map(|_| fake_archive.clone() as Arc<dyn ArchiveRemote>),
        SearchAssembly::new(None, None, None),
    )
    .unwrap();
    let app = mock_builder()
        .manage(state)
        .invoke_handler(export::builder().invoke_handler())
        .channel_interceptor(move |window, callback, index, body| {
            let body = body.clone().deserialize().unwrap();
            let _ = send.send((window.label().into(), callback.0, index, body));
            true
        })
        .build(tauri::generate_context!())
        .unwrap();
    (
        app,
        Frames {
            receiver: frames,
            buffered: VecDeque::new(),
        },
        fake_cloud,
        fake_archive,
    )
}

pub fn restarted_desktop_app(data_dir: &Path, cloud: Arc<FakeCloud>) -> tauri::App<MockRuntime> {
    let store = Arc::new(SqliteTransferStore::open(&data_dir.join("mypikpak.sqlite3")).unwrap());
    let state = AppState::with_cloud_services(
        "cold-start-desktop".into(),
        Arc::new(FakeAuth::default()),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        Arc::new(FakeDrive::new(DriveScenario::Normal)),
        TransferAssembly {
            remote: None,
            store: Some(store.clone()),
            ledger: Some(store),
            fs: Arc::new(DisabledFs),
            clock: Arc::new(MonotonicClock::new()),
            picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
            default_directory: None,
        },
        Some(cloud),
        None,
        SearchAssembly::new(None, None, None),
    )
    .unwrap();
    mock_builder()
        .manage(state)
        .invoke_handler(export::builder().invoke_handler())
        .build(tauri::generate_context!())
        .unwrap()
}

pub async fn session(workspace: &Window) -> Value {
    invoke(workspace, "session_get", json!({})).await.unwrap()["sessionId"].clone()
}

pub fn command_bodies(sid: &Value) -> Vec<(&'static str, Value)> {
    vec![
        (
            "cloud_pick_torrent",
            json!({"input": {"expectedSessionId": sid}}),
        ),
        (
            "cloud_read_clipboard_magnet",
            json!({"input": {"expectedSessionId": sid}}),
        ),
        (
            "cloud_read_clipboard_share",
            json!({"input": {"expectedSessionId": sid}}),
        ),
        (
            "cloud_detect_clipboard_magnet",
            json!({"input": {"expectedSessionId": sid}}),
        ),
        (
            "cloud_take_pending_magnet",
            json!({"input": {"expectedSessionId": sid}}),
        ),
        (
            "cloud_precheck_links",
            json!({"input": {"expectedSessionId": sid, "lines": [
                {"index": 0, "text": "https://example.com/precheck.bin"}
            ]}}),
        ),
        (
            "cloud_create_tasks",
            json!({"input": {"expectedSessionId": sid, "requestId": "req-gate",
            "targetFolderId": null, "lines": [
                {"index": 0, "kind": "url",
                 "text": "https://example.com/precheck.bin", "operationId": "op-gate"}
            ]}}),
        ),
        (
            "cloud_reconcile_submission",
            json!({"input": {"expectedSessionId": sid, "operationId": "op-gate"}}),
        ),
        (
            "cloud_list_tasks",
            json!({"input": {"expectedSessionId": sid}}),
        ),
        (
            "cloud_subscribe",
            json!({"input": {"expectedSessionId": sid}, "onEvent": channel(70)}),
        ),
        (
            "cloud_set_polling",
            json!({"input": {"expectedSessionId": sid, "enabled": true}}),
        ),
        (
            "cloud_remove_task",
            json!({"input": {"expectedSessionId": sid, "taskId": "fixture-cloud-1",
                "deleteFiles": false}}),
        ),
        (
            "cloud_clear_tasks",
            json!({"input": {"expectedSessionId": sid, "scope": "active",
                "deleteFiles": false}}),
        ),
        (
            "archive_list_entries",
            json!({"input": {"expectedSessionId": sid, "archiveFileId": "fixture-archive-1"}}),
        ),
        (
            "archive_issue_operation_id",
            json!({"input": {"expectedSessionId": sid, "archiveFileId": "fixture-archive-1",
                "targetFolderId": "fixture-folder-target", "selectedPaths": ["readme.txt"]}}),
        ),
        (
            "archive_start_extract",
            json!({"input": {"expectedSessionId": sid, "operationId": "extract-gate",
                "archiveFileId": "fixture-archive-1", "targetFolderId": "fixture-folder-target",
                "selectedPaths": ["readme.txt"]}}),
        ),
        (
            "archive_get_status",
            json!({"input": {"expectedSessionId": sid, "operationId": "extract-gate"}}),
        ),
    ]
}
