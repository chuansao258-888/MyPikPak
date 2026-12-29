use crate::ipc_common::*;
use mypikpak_core::{search::SearchIndexStore, session::CredentialStore};
use mypikpak_desktop::{platform::credentials::FakeCredentialStore, wiring::SearchAssembly};
use mypikpak_provider_fake::{
    drive::{DriveScenario, FakeDrive},
    search::{FakeSearchSource, SearchScenario},
};
use mypikpak_storage_sqlite::SqliteTransferStore;

fn app() -> (tauri::App<MockRuntime>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        Arc::new(SqliteTransferStore::open(&dir.path().join("duplicates-ipc.sqlite")).unwrap());
    let drive = Arc::new(FakeDrive::new(DriveScenario::Normal));
    let state = AppState::with_search_services(
        "duplicates-ipc".into(),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential())))
            as Arc<dyn CredentialStore>,
        drive,
        None,
        SearchAssembly::new(
            Some(Arc::new(FakeSearchSource::new(
                SearchScenario::Normal,
                None,
            ))),
            Some(store.clone() as Arc<dyn SearchIndexStore>),
            None,
        )
        .with_duplicates_store(Some(
            store as Arc<dyn mypikpak_core::duplicates::DuplicatesStore>,
        )),
    )
    .unwrap();
    (
        mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap(),
        dir,
    )
}

#[test]
fn duplicates_commands_require_workspace_and_fence_session() {
    scenario(async {
        let (app, _dir) = app();
        let login = window(&app, "login");
        let viewer = window(&app, "viewer");
        let workspace = window(&app, "workspace");
        for origin in [&login, &viewer] {
            for command in [
                "duplicates_find",
                "duplicates_cancel",
                "duplicates_verify",
                "duplicates_keep_rules_get",
                "duplicates_keep_rules_set",
            ] {
                acl_denied(
                    command,
                    invoke(
                        origin,
                        command,
                        json!({"input": {
                            "expectedSessionId":"stale", "searchId":"s-1", "scope":{"kind":"all"},
                            "entryIds":["missing"], "rules":[]
                        }}),
                    )
                    .await
                    .unwrap_err(),
                );
            }
        }
        let session_id = drive_session(&workspace).await;
        assert_eq!(
            invoke(
                &workspace,
                "duplicates_find",
                json!({"input": {
                    "expectedSessionId":"stale", "scope":{"kind":"all"}
                }})
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );
        assert_eq!(
            invoke(
                &workspace,
                "duplicates_cancel",
                json!({"input": {
                    "expectedSessionId":"stale", "searchId":"s-1"
                }})
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );
        assert_eq!(
            invoke(
                &workspace,
                "duplicates_verify",
                json!({"input": {
                    "expectedSessionId":"stale", "entryIds":["missing"]
                }})
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );
        assert_eq!(
            invoke(
                &workspace,
                "duplicates_keep_rules_get",
                json!({"input": {"expectedSessionId":"stale"}})
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );
        assert_eq!(
            invoke(
                &workspace,
                "duplicates_keep_rules_set",
                json!({"input": {"expectedSessionId":"stale", "rules":[]}})
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );

        let found = invoke(
            &workspace,
            "duplicates_find",
            json!({"input": {
                "expectedSessionId":session_id, "searchId":"s-find", "scope":{"kind":"all"}
            }}),
        )
        .await
        .unwrap();
        assert_eq!(found["groups"], json!([]));
        assert_eq!(found["folders"], json!([]));
        invoke(
            &workspace,
            "duplicates_cancel",
            json!({"input": {
                "expectedSessionId":session_id, "searchId":"s-unknown"
            }}),
        )
        .await
        .unwrap();
        let rules = invoke(
            &workspace,
            "duplicates_keep_rules_get",
            json!({"input": {"expectedSessionId":session_id}}),
        )
        .await
        .unwrap();
        assert_eq!(rules.as_array().unwrap().len(), 4);
        let saved = invoke(
            &workspace,
            "duplicates_keep_rules_set",
            json!({"input": {"expectedSessionId":session_id, "rules":[
                {"kind":"deleteRoot","folder":null}
            ]}}),
        )
        .await
        .unwrap();
        assert_eq!(saved[0]["kind"], "deleteRoot");
        let checked = invoke(
            &workspace,
            "duplicates_verify",
            json!({"input": {
                "expectedSessionId":session_id, "entryIds":["missing"]
            }}),
        )
        .await
        .unwrap();
        assert_eq!(checked[0]["exists"], false);
        assert_eq!(checked[0]["trashed"], true);
    });
}

struct ThreadRecordingDuplicatesStore {
    seen_thread: Arc<std::sync::Mutex<Option<std::thread::ThreadId>>>,
    started: std::sync::mpsc::Sender<()>,
    release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl mypikpak_core::duplicates::DuplicateRulesStore for ThreadRecordingDuplicatesStore {
    fn keep_rules(
        &self,
        _: &str,
    ) -> Result<Vec<mypikpak_domain::duplicates::KeepRule>, mypikpak_domain::error::DomainError>
    {
        Ok(mypikpak_domain::duplicates::default_keep_rules())
    }

    fn set_keep_rules(
        &self,
        _: &str,
        _: &[mypikpak_domain::duplicates::KeepRule],
    ) -> Result<(), mypikpak_domain::error::DomainError> {
        Ok(())
    }
}

impl mypikpak_core::duplicates::DuplicatesStore for ThreadRecordingDuplicatesStore {
    fn duplicates(
        &self,
        _: &str,
        _: &mypikpak_domain::duplicates::DuplicateQuery,
        cancel: &mypikpak_core::duplicates::CancelFlag,
    ) -> Result<mypikpak_domain::duplicates::DuplicateResult, mypikpak_domain::error::DomainError>
    {
        *self.seen_thread.lock().unwrap() = Some(std::thread::current().id());
        let _ = self.started.send(());
        let _ = self
            .release
            .lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(5));
        if cancel.is_cancelled() {
            return Err(mypikpak_domain::error::DomainError::Cancelled);
        }
        Ok(mypikpak_domain::duplicates::DuplicateResult {
            generation: None,
            coverage: Default::default(),
            groups: Vec::new(),
            folders: Vec::new(),
        })
    }
}

#[test]
fn lc123_the_search_does_not_run_on_the_calling_thread() {
    let caller_thread = std::thread::current().id();
    let seen_thread = Arc::new(std::sync::Mutex::new(None));
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let store = Arc::new(ThreadRecordingDuplicatesStore {
        seen_thread: seen_thread.clone(),
        started: started_tx,
        release: std::sync::Mutex::new(release_rx),
    });
    let dir = tempfile::tempdir().unwrap();
    let search_store =
        Arc::new(SqliteTransferStore::open(&dir.path().join("duplicates-thread.sqlite")).unwrap());
    let drive = Arc::new(FakeDrive::new(DriveScenario::Normal));
    let state = AppState::with_search_services(
        "duplicates-thread-test".into(),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential())))
            as Arc<dyn CredentialStore>,
        drive,
        None,
        SearchAssembly::new(
            Some(Arc::new(FakeSearchSource::new(
                SearchScenario::Normal,
                None,
            ))),
            Some(search_store as Arc<dyn SearchIndexStore>),
            None,
        )
        .with_duplicates_store(Some(
            store as Arc<dyn mypikpak_core::duplicates::DuplicatesStore>,
        )),
    )
    .unwrap();
    let app = mock_builder()
        .manage(state)
        .invoke_handler(export::builder().invoke_handler())
        .build(tauri::generate_context!())
        .unwrap();

    scenario(async move {
        let workspace = window(&app, "workspace");
        let session_id = drive_session(&workspace).await;
        let find_window = workspace.clone();
        let find_session = session_id.clone();
        let task = tokio::spawn(async move {
            invoke(
                &find_window,
                "duplicates_find",
                json!({"input": {
                    "expectedSessionId": find_session,
                    "searchId": "s-thread",
                    "scope": {"kind": "all"}
                }}),
            )
            .await
        });
        started_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("search started on blocking pool");
        // Another command answers while the search is held in the store.
        invoke(
            &workspace,
            "duplicates_cancel",
            json!({"input": {
                "expectedSessionId": session_id,
                "searchId": "s-thread"
            }}),
        )
        .await
        .expect("cancel answered while search was blocked");
        let _ = release_tx.send(());
        let error = task.await.unwrap().unwrap_err();
        assert_eq!(error["code"], "cancelled");
        assert_ne!(
            *seen_thread.lock().unwrap(),
            Some(caller_thread),
            "store read must run on a blocking worker thread"
        );
    });
}
