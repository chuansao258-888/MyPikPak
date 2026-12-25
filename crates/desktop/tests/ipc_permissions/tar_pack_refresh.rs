//! LC-5: after a tar pack answer the listing shows the converted entry without a
//! manual refresh, on every outcome that may have changed something.

use crate::ipc_common::*;

use mypikpak_core::{
    cloud::ports::{
        CloudClearRequest, CloudCreateRequest, CloudFuture, CloudListRequest, CloudPage,
        CloudReceipt, CloudTaskResult,
    },
    drive::DriveRemote,
    search::SearchIndexStore,
};
use mypikpak_desktop::wiring::SearchAssembly;
use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskRecord, TarPackReceipt, TarPackRequest},
    drive::EntryId,
    session::AccountScope,
};
use mypikpak_provider_fake::search::FakeSearchSource;

/// The server side of `files/pack`: the first folder is converted in place, then
/// the run ends with `answer`. The rename goes through its own drive handle, so
/// the app only learns about it by listing the folder again.
struct PackingCloud {
    inner: FakeCloud,
    server: FakeDrive,
    answer: Option<DomainError>,
}

impl CloudRemote for PackingCloud {
    fn create_tar_pack<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a TarPackRequest,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarPackReceipt> {
        Box::pin(async move {
            let id = EntryId(request.entry_ids[0].clone());
            DriveRemote::rename_entry(&self.server, account, &id, "converted.tar")
                .await
                .unwrap();
            match self.answer {
                Some(error) => Err(error),
                None => {
                    self.inner
                        .create_tar_pack(account, request, operation)
                        .await
                }
            }
        })
    }
    fn get_tar_status<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarTaskSnapshot> {
        self.inner.get_tar_status(account, operation)
    }
    fn create_task<'a>(
        &'a self,
        account: &'a AccountScope,
        request: CloudCreateRequest,
    ) -> CloudFuture<'a, CloudReceipt> {
        self.inner.create_task(account, request)
    }
    fn list_tasks<'a>(
        &'a self,
        account: &'a AccountScope,
        request: CloudListRequest,
    ) -> CloudFuture<'a, CloudPage> {
        self.inner.list_tasks(account, request)
    }
    fn get_task<'a>(
        &'a self,
        account: &'a AccountScope,
        task: &'a CloudTaskId,
    ) -> CloudFuture<'a, CloudTaskRecord> {
        self.inner.get_task(account, task)
    }
    fn get_task_result<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, CloudTaskResult> {
        self.inner.get_task_result(account, operation)
    }
    fn remove_task_record<'a>(
        &'a self,
        account: &'a AccountScope,
        task: &'a CloudTaskId,
        delete_files: bool,
    ) -> CloudFuture<'a, ()> {
        self.inner.remove_task_record(account, task, delete_files)
    }
    fn clear_tasks<'a>(
        &'a self,
        account: &'a AccountScope,
        request: CloudClearRequest,
    ) -> CloudFuture<'a, u32> {
        self.inner.clear_tasks(account, request)
    }
}

struct Desk {
    _app: tauri::App<MockRuntime>,
    _dir: tempfile::TempDir,
    workspace: Window,
    sid: Value,
    drive: Arc<FakeDrive>,
}

async fn desk(answer: Option<DomainError>) -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("pack.sqlite")).unwrap());
    let tree = FakeDrive::new_shared_tree();
    let drive = Arc::new(FakeDrive::with_tree(tree.clone(), DriveScenario::Normal));
    let source = {
        let clock = SearchAssembly::new(None, None, None).clock;
        FakeSearchSource::for_drive_tree(&tree.lock().unwrap(), clock)
    };
    let state = AppState::with_cloud_services(
        "tar-pack-refresh".into(),
        Arc::new(FakeAuth::default()),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        drive.clone(),
        TransferAssembly {
            remote: None,
            store: Some(store.clone()),
            ledger: Some(store.clone()),
            fs: Arc::new(DisabledFs),
            clock: Arc::new(MonotonicClock::new()),
            picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
            default_directory: None,
        },
        Some(Arc::new(PackingCloud {
            inner: FakeCloud::new(CloudScenario::Normal),
            server: FakeDrive::with_tree(tree, DriveScenario::Normal),
            answer,
        })),
        None,
        SearchAssembly::new(
            Some(Arc::new(source)),
            Some(store as Arc<dyn SearchIndexStore>),
            None,
        ),
    )
    .unwrap();
    let app = mock_builder()
        .manage(state)
        .invoke_handler(export::builder().invoke_handler())
        .build(tauri::generate_context!())
        .unwrap();
    let workspace = window(&app, "workspace");
    let sid = drive_session(&workspace).await;
    let mut phase = Value::Null;
    for _ in 0..400 {
        let status = invoke(
            &workspace,
            "search_index_status",
            json!({"input": {"expectedSessionId": sid}}),
        )
        .await
        .unwrap();
        phase = status["phase"].clone();
        if phase == "active" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(phase, "active", "the local index never became ready");
    Desk {
        _app: app,
        _dir: dir,
        workspace,
        sid,
        drive,
    }
}

impl Desk {
    async fn list(&self, parent: &str, cursor: Value) -> Value {
        invoke(
            &self.workspace,
            "drive_list",
            json!({"input": {"parentId": parent, "cursor": cursor, "sortField": "name",
                "sortDirection": "asc", "foldersFirst": true, "filterCategory": "all",
                "expectedSessionId": self.sid}}),
        )
        .await
        .unwrap()
    }

    /// Page 1 plus the revalidation the page asks for right after it, which
    /// starts the 30 s cooldown of the folder.
    async fn open(&self, parent: &str) {
        let first = self.list(parent, Value::Null).await;
        let cursor = first["nextCursor"].clone();
        assert!(cursor.is_string(), "a local page 1 asks to be revalidated");
        let calls = self.drive.calls();
        self.list(parent, cursor).await;
        assert!(self.drive.calls() > calls, "the folder was listed");
    }

    async fn unpack(&self, request_id: &str, origin: Value, ids: &[&str]) -> Value {
        invoke(
            &self.workspace,
            "cloud_unpack_tar",
            json!({"input": {"expectedSessionId": self.sid, "requestId": request_id,
                "entryIds": ids, "originFolderId": origin}}),
        )
        .await
        .unwrap()
    }

    async fn pack(&self, request_id: &str, origin: Value, ids: &[&str]) -> Value {
        invoke(
            &self.workspace,
            "cloud_create_tar_pack",
            json!({"input": {"expectedSessionId": self.sid, "requestId": request_id,
                "entryIds": ids, "originFolderId": origin, "fileName": ""}}),
        )
        .await
        .unwrap()
    }

    /// The name the page shows for `id`, read like the page reads it: page 1
    /// from the index, then the continuation. Every page 1 supersedes a refresh
    /// that is still listing, and the continuation takes its place. Without a
    /// refresh the 30 s cooldown of `open` holds and it answers from the index.
    async fn shown_name(&self, parent: &str, id: &str) -> String {
        let first = self.list(parent, Value::Null).await;
        let page = self.list(parent, first["nextCursor"].clone()).await;
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == id)
            .unwrap_or_else(|| panic!("{id} is missing: {page}"))["name"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn wait_converted(&self, parent: &str, id: &str, case: &str) {
        for _ in 0..300 {
            if self.shown_name(parent, id).await == "converted.tar" {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{case}: the listing still shows the folder");
    }
}

const REQUEST: &str = "6f0f9a53-6a3c-4c2f-9a39-0b7c4e1d2a51";

#[test]
fn lc5_every_pack_answer_refreshes_the_open_folder() {
    for (answer, state) in [
        (None, "pending"),
        (Some(DomainError::OutcomeUnknown), "outcome_unknown"),
        (Some(DomainError::NetworkFailed), "failed"),
    ] {
        scenario(async move {
            let desk = desk(answer).await;
            desk.open("fixture-folder-travel").await;
            let result = desk
                .pack(
                    REQUEST,
                    json!("fixture-folder-travel"),
                    &["travel-folder-sub"],
                )
                .await;
            assert_eq!(result["state"], state);
            desk.wait_converted("fixture-folder-travel", "travel-folder-sub", state)
                .await;

            // A replay changed nothing on the server, so nothing is listed again.
            let calls = desk.drive.calls();
            let replay = desk
                .pack(
                    REQUEST,
                    json!("fixture-folder-travel"),
                    &["travel-folder-sub"],
                )
                .await;
            assert_eq!(replay["replayed"], true);
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert_eq!(desk.drive.calls(), calls, "{state}");
        });
    }
}

/// LC-56: the way back refreshes the open folder the same way, and answers at
/// once with the ids it converted.
#[test]
fn lc56_an_unpack_refreshes_the_open_folder() {
    scenario(async {
        let desk = desk(None).await;
        desk.open("fixture-folder-travel").await;
        let result = desk
            .unpack(
                REQUEST,
                json!("fixture-folder-travel"),
                &["travel-folder-sub"],
            )
            .await;
        assert_eq!(result["state"], "confirmed");
        assert_eq!(result["convertedIds"], json!(["travel-folder-sub"]));
        assert_eq!(result["stoppedId"], Value::Null);
        desk.wait_converted("fixture-folder-travel", "travel-folder-sub", "unpack")
            .await;
    });
}

#[test]
fn lc5_a_pack_without_an_origin_refreshes_the_real_parent_once() {
    scenario(async {
        let desk = desk(None).await;
        let calls = desk.drive.calls();
        desk.pack(REQUEST, Value::Null, &["deep-level-3"]).await;
        // Nobody opened the parent folder: wait on the provider, not on a page.
        for _ in 0..300 {
            if desk.drive.calls() > calls {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(desk.drive.calls(), calls + 1, "one listing of one parent");
        assert_eq!(
            desk.shown_name("deep-level-2", "deep-level-3").await,
            "converted.tar"
        );
    });
}
