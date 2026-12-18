#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::{
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};

use mypikpak_core::{
    capability::CapabilityService,
    desktop_policy::CloseDecision,
    session::SessionService,
    transfers::{
        TransferService,
        ports::{
            Clock, TransferFuture, UploadPart, UploadPlan, UploadRemote, UploadResult, UploadWrite,
        },
    },
};
use mypikpak_desktop::{
    ipc::export,
    platform::{
        clock::MonotonicClock,
        credentials::FakeCredentialStore,
        pickers::{FakeDirectoryPicker, FakePick},
        power::PowerPort,
        transfer_fs::{DisabledFs, Revealer, WindowsTransferFs},
    },
    windows::workspace::evaluate_close_request,
    wiring::{AppState, DesktopUploads, TransferAssembly},
    wiring_power::wire_power,
};
use mypikpak_domain::{
    error::DomainError,
    session::AccountScope,
    transfers::{OperationId, UploadReceipt},
};
use mypikpak_provider_fake::{
    auth::{Account, FakeAuth},
    drive::{DriveScenario, FakeDrive},
    transfers::{FakeTransfer, FakeUpload, TransferScenario, UploadScenario},
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use serde_json::{Value, json};
use tauri::{
    Listener, WebviewWindowBuilder,
    ipc::{CallbackFn, InvokeResponse},
    test::{INVOKE_KEY, MockRuntime, mock_builder},
    webview::InvokeRequest,
};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};

type Window = tauri::WebviewWindow<MockRuntime>;

#[derive(Default)]
struct RecordingPowerPort(Mutex<Vec<bool>>);

impl PowerPort for RecordingPowerPort {
    fn set_active(&self, active: bool) {
        self.0.lock().unwrap().push(active);
    }
}

#[derive(Default)]
struct NoopRevealer;

impl Revealer for NoopRevealer {
    fn reveal(
        &self,
        _path: &std::path::Path,
    ) -> Result<mypikpak_core::transfers::ports::RevealOutcome, DomainError> {
        Ok(mypikpak_core::transfers::ports::RevealOutcome::Revealed)
    }
}

struct GatedUploadRemote {
    inner: FakeUpload,
    entered: AsyncMutex<Option<oneshot::Sender<()>>>,
    release: AsyncMutex<Option<oneshot::Receiver<()>>>,
}

impl GatedUploadRemote {
    fn new(entered: oneshot::Sender<()>, release: oneshot::Receiver<()>) -> Self {
        Self {
            inner: FakeUpload::new(
                FakeDrive::new_shared_tree(),
                UploadScenario::InstantMissWhole,
            ),
            entered: AsyncMutex::new(Some(entered)),
            release: AsyncMutex::new(Some(release)),
        }
    }
}

impl UploadRemote for GatedUploadRemote {
    fn probe_instant<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadPlan> {
        self.inner.probe_instant(account, request)
    }

    fn commit_instant<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadReceipt> {
        self.inner.commit_instant(account, request)
    }

    fn upload_whole<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        bytes: Vec<u8>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            if let Some(entered) = self.entered.lock().await.take() {
                let _ = entered.send(());
            }
            if let Some(release) = self.release.lock().await.take() {
                let _ = release.await;
            }
            self.inner.upload_whole(account, request, bytes).await
        })
    }

    fn upload_part<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        part: UploadPart<'a>,
    ) -> TransferFuture<'a, (String, u64, Option<UploadReceipt>)> {
        self.inner.upload_part(account, request, part)
    }

    fn get_upload_result<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, UploadResult> {
        self.inner.get_upload_result(account, operation)
    }
}

fn scenario(test: impl Future<Output = ()>) {
    tauri::async_runtime::block_on(async {
        tokio::time::timeout(Duration::from_secs(15), test)
            .await
            .expect("window close guard scenario timed out");
    });
}

async fn invoke(window: &Window, cmd: &str, body: Value) -> Result<Value, Value> {
    let (respond, response) = oneshot::channel();
    window.as_ref().clone().on_message(
        InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "http://tauri.localhost".parse().unwrap(),
            body: tauri::ipc::InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        },
        Box::new(move |_, _, reply, _, _| {
            let reply = match reply {
                InvokeResponse::Ok(body) => Ok(body.deserialize().unwrap()),
                InvokeResponse::Err(error) => Err(error.0),
            };
            let _ = respond.send(reply);
        }),
    );
    tokio::time::timeout(Duration::from_secs(5), response)
        .await
        .expect("invoke timed out")
        .unwrap()
}

fn build_app(transfer_scenario: TransferScenario) -> (tauri::App<MockRuntime>, tempfile::TempDir) {
    let sandbox = tempfile::tempdir().unwrap();
    let dest = sandbox.path().join("downloads");
    std::fs::create_dir_all(&dest).unwrap();
    let store = Arc::new(SqliteTransferStore::open(&sandbox.path().join("store.sqlite")).unwrap());
    let clock: Arc<dyn Clock> = Arc::new(MonotonicClock::new());
    let state = AppState::with_transfers(
        "window-close-test".into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        true,
        Some(Arc::new(FakeDrive::new(DriveScenario::Normal))),
        TransferAssembly {
            remote: Some(Arc::new(FakeTransfer::new(
                transfer_scenario,
                clock.clone(),
            ))),
            store: Some(store),
            ledger: None,
            fs: Arc::new(WindowsTransferFs::new(
                sandbox.path().join("staging"),
                Arc::new(NoopRevealer),
            )),
            clock,
            picker: Arc::new(FakeDirectoryPicker::new(FakePick::Path(dest.clone()))),
            default_directory: Some((dest, "下载".into())),
        },
    )
    .unwrap();
    let app = mock_builder()
        .manage(state)
        .invoke_handler(export::builder().invoke_handler())
        .build(tauri::generate_context!())
        .unwrap();
    (app, sandbox)
}

fn window(app: &tauri::App<MockRuntime>, label: &str) -> Window {
    WebviewWindowBuilder::new(app, label, Default::default())
        .build()
        .unwrap()
}

#[test]
fn window_close_commands_enforce_workspace_acl_and_close_guard_flow() {
    scenario(async {
        let (app, _sandbox) = build_app(TransferScenario::Slow);
        let workspace = window(&app, "workspace");
        let login = window(&app, "login");
        let third = window(&app, "third");

        let (tx, mut events) = mpsc::unbounded_channel::<Value>();
        workspace.listen("close_requested", move |event| {
            let payload: Value = serde_json::from_str(event.payload()).unwrap();
            let _ = tx.send(payload);
        });

        for cmd in [
            "window_ack_close_request",
            "window_confirm_close",
            "window_cancel_close",
        ] {
            for denied_win in [&login, &third] {
                let err = invoke(denied_win, cmd, json!({ "input": { "generation": 1 } }))
                    .await
                    .unwrap_err();
                assert!(
                    err.as_str().unwrap().contains("not allowed"),
                    "{cmd}: {err}"
                );
            }
            let stale = invoke(&workspace, cmd, json!({ "input": { "generation": 99 } }))
                .await
                .unwrap_err();
            assert_eq!(stale["code"], "stale_request", "{cmd}: {stale}");
        }

        let sid = invoke(&workspace, "session_get", json!({})).await.unwrap()["sessionId"].clone();
        assert_eq!(
            evaluate_close_request(app.handle(), "workspace"),
            Some(CloseDecision::Allow)
        );
        assert!(events.try_recv().is_err());

        let picked = invoke(
            &workspace,
            "transfer_pick_directory",
            json!({ "input": { "expectedSessionId": sid, "pick": false } }),
        )
        .await
        .unwrap();
        let grant_id = picked["destination"]["destinationGrant"].as_str().unwrap();
        let enqueued = invoke(
            &workspace,
            "transfer_enqueue_download",
            json!({
                "input": {
                    "entryIds": ["fixture-doc-1"],
                    "destinationGrant": grant_id,
                    "requestId": "req-close-1",
                    "expectedSessionId": sid
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(enqueued["acceptedTransferIds"].as_array().unwrap().len(), 1);

        assert_eq!(
            evaluate_close_request(app.handle(), "workspace"),
            Some(CloseDecision::Request {
                generation: 1,
                attempt: 1,
            })
        );
        let payload = tokio::time::timeout(Duration::from_secs(2), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(payload, json!({ "generation": 1, "activeCount": 1 }));

        // Ack first, then simulate duplicate close request (e.g. WebView reloaded/crashed):
        // Pending must re-emit with the same generation and arm a new timer attempt.
        invoke(
            &workspace,
            "window_ack_close_request",
            json!({ "input": { "generation": 1 } }),
        )
        .await
        .unwrap();
        assert_eq!(
            evaluate_close_request(app.handle(), "workspace"),
            Some(CloseDecision::Pending {
                generation: 1,
                attempt: 2,
            })
        );
        let re_emitted = tokio::time::timeout(Duration::from_secs(2), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(re_emitted, json!({ "generation": 1, "activeCount": 1 }));

        assert_eq!(
            invoke(
                &workspace,
                "window_cancel_close",
                json!({ "input": { "generation": 2 } })
            )
            .await
            .unwrap_err()["code"],
            "stale_request"
        );
        invoke(
            &workspace,
            "window_cancel_close",
            json!({ "input": { "generation": 1 } }),
        )
        .await
        .unwrap();

        assert_eq!(
            evaluate_close_request(app.handle(), "workspace"),
            Some(CloseDecision::Request {
                generation: 2,
                attempt: 3,
            })
        );
        let payload2 = tokio::time::timeout(Duration::from_secs(2), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(payload2, json!({ "generation": 2, "activeCount": 1 }));

        assert_eq!(
            invoke(
                &workspace,
                "window_confirm_close",
                json!({ "input": { "generation": 1 } })
            )
            .await
            .unwrap_err()["code"],
            "stale_request"
        );
        invoke(
            &workspace,
            "window_confirm_close",
            json!({ "input": { "generation": 2 } }),
        )
        .await
        .unwrap();
        assert_eq!(
            evaluate_close_request(app.handle(), "workspace"),
            Some(CloseDecision::Allow)
        );
    });
}

#[test]
fn active_upload_triggers_close_guard_synchronously() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("upload-source.bin");
        std::fs::write(&source, b"synthetic upload payload").unwrap();
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        let upload = Arc::new(GatedUploadRemote::new(entered_tx, release_rx));
        let path = source.clone();
        let state = AppState::with_upload_services(
            "upload-close-test".into(),
            Arc::new(FakeAuth::default()),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            Arc::new(FakeDrive::new(DriveScenario::Normal)),
            TransferAssembly {
                remote: None,
                store: Some(Arc::new(
                    SqliteTransferStore::open(&sandbox.path().join("store.sqlite")).unwrap(),
                )),
                ledger: None,
                fs: Arc::new(DisabledFs),
                clock: Arc::new(MonotonicClock::new()),
                picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
                default_directory: None,
            },
            DesktopUploads {
                remote: upload,
                source_change: false,
                picker: Arc::new(move |_| {
                    let path = path.clone();
                    Box::pin(async move { Ok(vec![path]) })
                }),
            },
        )
        .unwrap();
        let app = mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        let workspace = window(&app, "workspace");
        let sid = invoke(&workspace, "session_get", json!({})).await.unwrap()["sessionId"].clone();

        let picked = invoke(
            &workspace,
            "transfer_pick_upload_sources",
            json!({ "input": { "mode": "files", "expectedSessionId": sid } }),
        )
        .await
        .unwrap();
        let grant_id = picked["candidates"][0]["sourceGrantId"].as_str().unwrap();

        invoke(
            &workspace,
            "transfer_enqueue_upload",
            json!({
                "input": {
                    "requestId": "req-upload-close-1",
                    "sourceGrantIds": [grant_id],
                    "targetFolderId": null,
                    "expectedSessionId": sid
                }
            }),
        )
        .await
        .unwrap();

        tokio::time::timeout(Duration::from_secs(5), entered_rx)
            .await
            .expect("upload did not enter upload_whole")
            .unwrap();

        assert_eq!(
            evaluate_close_request(app.handle(), "workspace"),
            Some(CloseDecision::Request {
                generation: 1,
                attempt: 1,
            })
        );
        let _ = release_tx.send(());
    });
}

#[test]
fn power_wiring_emits_false_and_exits_when_last_service_arc_drops() {
    scenario(async {
        let catalog = include_str!("../../../specs/providers/pikpak/catalog.json");
        let capability = Arc::new(CapabilityService::new(catalog, &[]).unwrap());
        let session = Arc::new(SessionService::new(
            "power-drop-test".into(),
            capability.clone(),
            None,
            Arc::new(FakeCredentialStore::default()),
        ));
        let transfer = TransferService::new(
            capability,
            session,
            None,
            None,
            Arc::new(DisabledFs),
            Arc::new(MonotonicClock::new()),
            0,
        );

        let port = Arc::new(RecordingPowerPort::default());
        let recorded = port.clone();
        let handle = wire_power(transfer.observe_power(), move |active| {
            recorded.set_active(active);
        });

        tokio::time::timeout(Duration::from_secs(2), async {
            while port.0.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("initial power state was not recorded");

        // `set_prevent_sleep` enables the policy only; it does not fabricate
        // an active transfer.  With no queued worker the published state must
        // remain false, which is the close-guard contract this harness owns.
        transfer.set_prevent_sleep(true);
        tokio::task::yield_now().await;
        assert_eq!(*port.0.lock().unwrap(), vec![false]);
        drop(transfer);
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("wire_power task did not exit after TransferService drop")
            .unwrap();

        assert_eq!(*port.0.lock().unwrap(), vec![false]);
    });
}
