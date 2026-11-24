use std::{collections::VecDeque, sync::Arc, time::Duration};

use mypikpak_core::session::CredentialStore;
use mypikpak_desktop::{
    commands::capability::read_snapshot,
    ipc::{access, export},
    platform::credentials::{FakeCredentialStore, StoreStep},
    wiring::{self, AppState},
};
use mypikpak_domain::error::DomainError;
use mypikpak_provider_fake::auth::{Account, AuthStep, FakeAuth};
use serde_json::{Value, json};
use tauri::{
    Manager, WebviewWindowBuilder,
    ipc::{CallbackFn, InvokeResponse},
    test::{INVOKE_KEY, MockRuntime, mock_builder},
    webview::InvokeRequest,
};
use tokio::sync::{mpsc, oneshot};

type Window = tauri::WebviewWindow<MockRuntime>;
struct Frames {
    receiver: mpsc::UnboundedReceiver<(String, u32, usize, Value)>,
    buffered: VecDeque<(String, u32, usize, Value)>,
}

impl Frames {
    fn try_recv(&mut self) -> Result<(String, u32, usize, Value), mpsc::error::TryRecvError> {
        self.buffered
            .pop_front()
            .map_or_else(|| self.receiver.try_recv(), Ok)
    }
}

#[cfg(windows)]
#[test]
fn upload_invokes_enforce_window_capability_and_opaque_sources() {
    use mypikpak_desktop::{
        platform::{
            clock::MonotonicClock,
            pickers::{FakeDirectoryPicker, FakePick},
            transfer_fs::DisabledFs,
        },
        wiring::{DesktopUploads, TransferAssembly},
    };
    use mypikpak_provider_fake::{
        drive::{DriveScenario, FakeDrive},
        transfers::{FakeUpload, UploadScenario},
    };
    use mypikpak_storage_sqlite::SqliteTransferStore;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("test-source.bin");
        std::fs::write(&source, b"synthetic upload").unwrap();
        let upload = Arc::new(FakeUpload::new(
            FakeDrive::new_shared_tree(),
            UploadScenario::ReconcileConfirmed,
        ));
        let picks = Arc::new(AtomicUsize::new(0));
        let calls = picks.clone();
        let path = source.clone();
        let state = AppState::with_upload_services(
            "upload-ipc".into(),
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
                remote: upload.clone(),
                source_change: false,
                picker: Arc::new(move |_| {
                    calls.fetch_add(1, Relaxed);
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
        let login = window(&app, "login");
        let third = window(&app, "third");
        let sid = invoke(&workspace, "session_get", json!({})).await.unwrap()["sessionId"].clone();
        let picker = json!({"input":{"mode":"files","expectedSessionId":sid}});
        let enqueue_dummy = json!({"input":{"requestId":"batch","sourceGrantIds":["id"],
            "targetFolderId":null,"expectedSessionId":sid}});
        let reconcile_dummy = json!({"input":{"uploadId":"id","expectedSessionId":sid}});
        let (disabled, _) = assemble(
            Arc::new(FakeAuth::default()),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            true,
        );
        let disabled_window = window(&disabled, "workspace");
        let disabled_sid = invoke(&disabled_window, "session_get", json!({}))
            .await
            .unwrap()["sessionId"]
            .clone();
        for (cmd, input) in [
            ("transfer_pick_upload_sources", picker.clone()),
            ("transfer_enqueue_upload", enqueue_dummy),
            ("transfer_reconcile_upload", reconcile_dummy),
        ] {
            for window in [&login, &third] {
                let denied = invoke(window, cmd, input.clone()).await.unwrap_err();
                assert!(
                    denied.as_str().unwrap().contains("not allowed"),
                    "{cmd}: {denied}"
                );
            }
            let mut disabled_input = input.clone();
            disabled_input["input"]["expectedSessionId"] = disabled_sid.clone();
            assert_eq!(
                invoke(&disabled_window, cmd, disabled_input)
                    .await
                    .unwrap_err()["code"],
                "unsupported_capability"
            );
            let mut stale = input;
            stale["input"]["expectedSessionId"] = json!("stale");
            assert_eq!(
                invoke(&workspace, cmd, stale).await.unwrap_err()["code"],
                "session_changed"
            );
        }
        let direct = mypikpak_desktop::commands::transfers::transfer_pick_upload_sources(
            login,
            app.state(),
            mypikpak_desktop::ipc::dto::UploadPickInput {
                expected_session_id: sid.as_str().unwrap().to_owned(),
                mode: mypikpak_desktop::ipc::dto::UploadPickMode::Files,
            },
        )
        .await
        .err()
        .expect("login window is denied at the Rust entry");
        assert_eq!(direct.code, "permission_denied");
        assert_eq!(upload.counts(), (0, 0, 0, 0));
        assert_eq!(picks.load(Relaxed), 0);
        let picked = invoke(&workspace, "transfer_pick_upload_sources", picker)
            .await
            .unwrap();
        assert_eq!(picked["candidates"][0]["displayName"], "test-source.bin");
        assert!(!picked.to_string().contains("sourcePath"));
        assert!(
            !picked
                .to_string()
                .contains(&source.display().to_string().replace('\\', "\\\\"))
        );
        assert!(!picked.to_string().contains("fingerprint"));
        let grant = &picked["candidates"][0]["sourceGrantId"];
        let input = json!({"input":{"requestId":"batch","sourceGrantIds":[grant,grant],
            "targetFolderId":null,"expectedSessionId":sid}});
        let admitted = invoke(&workspace, "transfer_enqueue_upload", input.clone())
            .await
            .unwrap();
        assert_eq!(admitted["acceptedCount"], 1);
        assert_eq!(
            invoke(&workspace, "transfer_enqueue_upload", input)
                .await
                .unwrap(),
            admitted
        );
        let id = &admitted["items"][0]["uploadId"];
        let snapshot = loop {
            let value = invoke(
                &workspace,
                "transfer_get_snapshot",
                json!({"input":{"expectedSessionId":sid}}),
            )
            .await
            .unwrap();
            if value["tasks"][0]["state"] == "failed" {
                break value;
            }
            tokio::task::yield_now().await;
        };
        assert_eq!(snapshot["tasks"][0]["queueKind"], "upload");
        assert_eq!(snapshot["tasks"][0]["error"]["code"], "outcome_unknown");
        assert_eq!(snapshot["tasks"][0]["error"]["retry"], "reconcile");
        let result = invoke(
            &workspace,
            "transfer_reconcile_upload",
            json!({"input":{"uploadId":id,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(result["outcome"], "confirmed");
        assert_eq!(upload.counts(), (1, 0, 1, 1));
    });
}

mod shares {
    use super::*;
    use mypikpak_provider_fake::{
        drive::{DriveScenario, FakeDrive},
        share::{FakeShare, ShareScenario},
    };

    fn app(mode: Option<ShareScenario>) -> (tauri::App<MockRuntime>, Arc<FakeShare>) {
        let tree = FakeDrive::new_shared_tree();
        let remote = Arc::new(FakeShare::with_tree(tree.clone(), mode.unwrap_or_default()));
        let sequence = std::sync::atomic::AtomicUsize::new(0);
        let state = AppState::with_share(
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            Arc::new(FakeDrive::with_tree(tree, DriveScenario::Normal)),
            mode.map(|_| remote.clone() as Arc<dyn mypikpak_core::share::ShareRemote>),
            Arc::new(move || {
                Some(format!(
                    "share-test-ticket-{}",
                    sequence.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                ))
            }),
        )
        .unwrap();
        let app = mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        (app, remote)
    }

    async fn call(
        window: &Window,
        session: &Value,
        command: &str,
        mut input: Value,
    ) -> Result<Value, Value> {
        input["expectedSessionId"] = session.clone();
        invoke(window, command, json!({ "input": input })).await
    }

    #[test]
    fn ten_share_commands_have_framework_and_rust_window_fences() {
        scenario(async {
            let (app, remote) = app(None);
            let login = window(&app, "login");
            let viewer = window(&app, "viewer");
            let workspace = window(&app, "workspace");
            let session = drive_session(&workspace).await;
            macro_rules! acl {
                ($command:ident, $input:expr) => {{
                    let body = $input;
                    for origin in [&login, &viewer] {
                        acl_denied(
                            stringify!($command),
                            call(origin, &session, stringify!($command), body.clone())
                                .await
                                .unwrap_err(),
                        );
                        let mut input = body.clone();
                        input["expectedSessionId"] = session.clone();
                        let error = mypikpak_desktop::commands::share::$command(
                            origin.clone(),
                            app.state(),
                            serde_json::from_value(input).unwrap(),
                        )
                        .await
                        .err()
                        .unwrap();
                        assert_eq!(error.code, "permission_denied");
                    }
                }};
            }
            acl!(
                share_create,
                json!({"entryIds":["fixture-video-1"],"expiration":{"kind":"forever"},"requirePassword":true,"requestId":"create"})
            );
            acl!(
                share_copy_link,
                json!({"shareUrl":"https://example.invalid/DEMO-test","passcode":null})
            );
            acl!(share_list, json!({"statusFilter":"all"}));
            acl!(share_get, json!({"shareId":"fixture-share-a"}));
            acl!(
                share_update,
                json!({"shareId":"fixture-share-a","expiration":{"kind":"days","days":14},"requestId":"update"})
            );
            acl!(
                share_issue_revoke_confirmation,
                json!({"shareIds":["fixture-share-a"]})
            );
            acl!(share_revoke, json!({"confirmationToken":"missing"}));
            acl!(
                share_reconcile_mutation,
                json!({"mutationReceiptId":"missing"})
            );
            acl!(share_resolve_code, json!({"shareCode":"DEMO-external"}));
            acl!(
                share_save,
                json!({"shareCode":"DEMO-external","itemIds":["shared-1"],"targetFolderId":null,"requestId":"save"})
            );
            for (command, input) in [
                (
                    "share_create",
                    json!({"entryIds":["fixture-video-1"],"expiration":{"kind":"forever"},"requirePassword":true,"requestId":"create"}),
                ),
                ("share_list", json!({"statusFilter":"all"})),
                ("share_get", json!({"shareId":"fixture-share-a"})),
                (
                    "share_update",
                    json!({"shareId":"fixture-share-a","expiration":{"kind":"days","days":14},"requestId":"update"}),
                ),
                ("share_resolve_code", json!({"shareCode":"DEMO-external"})),
                (
                    "share_save",
                    json!({"shareCode":"DEMO-external","itemIds":["shared-1"],"targetFolderId":null,"requestId":"save"}),
                ),
            ] {
                assert_eq!(
                    call(&workspace, &session, command, input)
                        .await
                        .unwrap_err()["code"],
                    "unsupported_capability"
                );
            }
            let token = call(
                &workspace,
                &session,
                "share_issue_revoke_confirmation",
                json!({"shareIds":["a"]}),
            )
            .await
            .unwrap();
            assert_eq!(
                call(
                    &workspace,
                    &session,
                    "share_revoke",
                    json!({"confirmationToken":token["confirmationToken"]})
                )
                .await
                .unwrap_err()["code"],
                "unsupported_capability"
            );
            assert_eq!(remote.write_calls(), 0);
            assert_eq!(remote.list_calls(), 0);
        });
    }

    #[test]
    fn share_create_list_update_copy_revoke_and_confirm_invalidation() {
        scenario(async {
            let (app, remote) = app(Some(ShareScenario::CreateOk));
            let workspace = window(&app, "workspace");
            let session = drive_session(&workspace).await;
            let create = json!({"entryIds":["fixture-video-1"],"expiration":{"kind":"days","days":365},"requirePassword":true,"requestId":"request"});
            for input in [
                json!({"entryIds":[],"expiration":{"kind":"forever","days":0},"requirePassword":false,"requestId":"x"}),
                json!({"entryIds":[],"expiration":{"kind":"days","days":0.5},"requirePassword":false,"requestId":"x"}),
                json!({"entryIds":["fixture-video-1"],"expiration":{"kind":"days","days":366},"requirePassword":false,"requestId":"x"}),
            ] {
                assert!(
                    call(&workspace, &session, "share_create", input)
                        .await
                        .is_err()
                );
            }
            assert_eq!(remote.write_calls(), 0);
            assert_eq!(
                call(&workspace, &json!("stale"), "share_create", create.clone())
                    .await
                    .unwrap_err()["code"],
                "session_changed"
            );
            assert_eq!(remote.write_calls(), 0);
            let created = call(&workspace, &session, "share_create", create.clone())
                .await
                .unwrap();
            let replay = call(&workspace, &session, "share_create", create)
                .await
                .unwrap();
            assert_eq!(created["record"], replay["record"]);
            assert_eq!(created["record"]["expirationDisplayLabel"], "365 天");
            assert_eq!(created["passcode"].as_str().map(str::len), Some(4));
            assert_eq!(created["clipboardCopied"], false);
            let copy = call(
                &workspace,
                &session,
                "share_copy_link",
                json!({"shareUrl":created["shareUrl"],"passcode":created["passcode"]}),
            )
            .await
            .unwrap();
            assert!(copy["copied"].is_boolean());
            assert_eq!(remote.write_calls(), 1);

            let list = call(
                &workspace,
                &session,
                "share_list",
                json!({"statusFilter":"all"}),
            )
            .await
            .unwrap();
            assert_eq!(list["counts"]["all"], 6);
            assert!(list["nextCursor"].is_string());
            assert!(
                !list.to_string().contains("shareUrl") && !list.to_string().contains("passcode")
            );
            let id = &created["record"]["id"];
            let detail = call(&workspace, &session, "share_get", json!({"shareId":id}))
                .await
                .unwrap();
            assert_eq!(detail["shareUrl"], created["shareUrl"]);
            let update = call(
                &workspace,
                &session,
                "share_update",
                json!({"shareId":id,"expiration":{"kind":"forever"},"requestId":"update"}),
            )
            .await
            .unwrap();
            assert_eq!(update["record"]["id"], *id);
            assert_eq!(update["record"]["expirationDisplayLabel"], "永久有效");
            assert!(update.get("shareUrl").is_none());
            let token = call(
                &workspace,
                &session,
                "share_issue_revoke_confirmation",
                json!({"shareIds":[id,id]}),
            )
            .await
            .unwrap();
            assert_eq!(token["shareIds"], json!([id]));
            let token = token["confirmationToken"].clone();
            let invalidated = call(
                &workspace,
                &json!("stale"),
                "share_revoke",
                json!({"confirmationToken":token}),
            )
            .await
            .unwrap_err();
            assert_eq!(invalidated["code"], "confirmation_invalidated");
            assert_eq!(invalidated["messageKey"], "share.confirmation_invalidated");
            assert_eq!(remote.write_calls(), 2);
            let response = call(
                &workspace,
                &session,
                "share_revoke",
                json!({"confirmationToken":token}),
            )
            .await
            .unwrap();
            assert_eq!(response["results"][0]["outcome"], "succeeded");
            assert_eq!(
                call(
                    &workspace,
                    &session,
                    "share_revoke",
                    json!({"confirmationToken":token})
                )
                .await
                .unwrap_err()["code"],
                "confirmation_invalidated"
            );
            assert_eq!(remote.write_calls(), 3);
        });
    }

    #[test]
    fn write_timeouts_reconcile_read_only_through_share_and_drive() {
        scenario(async {
            for (mode, command, input) in [
                (
                    ShareScenario::CreateTimeoutUnknown,
                    "share_create",
                    json!({"entryIds":["fixture-doc-1"],"expiration":{"kind":"days","days":7},"requirePassword":false,"requestId":"timeout"}),
                ),
                (
                    ShareScenario::UpdateTimeoutUnknown,
                    "share_update",
                    json!({"shareId":"fixture-share-a","expiration":{"kind":"days","days":7},"requestId":"timeout"}),
                ),
                (
                    ShareScenario::SaveTimeoutUnknown,
                    "share_save",
                    json!({"shareCode":"DEMO-external","itemIds":["shared-1","shared-2"],"targetFolderId":"fixture-folder-travel","requestId":"timeout"}),
                ),
            ] {
                let (app, remote) = app(Some(mode));
                let workspace = window(&app, "workspace");
                let session = drive_session(&workspace).await;
                let outcome = call(&workspace, &session, command, input.clone())
                    .await
                    .unwrap_err();
                assert_eq!(outcome["code"], "outcome_unknown");
                assert_eq!(outcome["retry"], "reconcile");
                assert_eq!(outcome["messageKey"], "share.mutation_unknown");
                assert!(outcome["operationId"].is_string());
                assert_eq!(
                    call(&workspace, &session, command, input)
                        .await
                        .unwrap_err(),
                    outcome
                );
                assert!(!outcome.to_string().contains("DEMO-"));
                let result = call(
                    &workspace,
                    &session,
                    "share_reconcile_mutation",
                    json!({"mutationReceiptId":outcome["operationId"]}),
                )
                .await
                .unwrap();
                assert_eq!(result["status"], "resolved");
                assert_eq!(result["results"][0]["outcome"], "succeeded");
                if mode == ShareScenario::SaveTimeoutUnknown {
                    assert_eq!(result["results"][1]["outcome"], "failed");
                    let drive = call(
                        &workspace,
                        &session,
                        "drive_list",
                        json!({"parentId":"fixture-folder-travel"}),
                    )
                    .await
                    .unwrap();
                    assert!(
                        drive["items"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|entry| entry["name"] == "行程计划.pdf")
                    );
                }
                assert_eq!(remote.write_calls(), 1);
            }
        });
    }

    #[test]
    fn external_resolve_and_save_preserve_discriminants_and_partial_results() {
        scenario(async {
            let (app, remote) = app(Some(ShareScenario::SavePartialFail));
            let workspace = window(&app, "workspace");
            let session = drive_session(&workspace).await;
            for (code, reason) in [
                ("DEMO-expired", "expired"),
                ("DEMO-revoked", "revoked"),
                ("DEMO-missing", "not_found"),
            ] {
                let result = call(
                    &workspace,
                    &session,
                    "share_resolve_code",
                    json!({"shareCode":code}),
                )
                .await
                .unwrap();
                assert_eq!(result, json!({"status":"unavailable","reason":reason}));
            }
            let input = json!({"shareCode":"DEMO-password"});
            assert_eq!(
                call(&workspace, &session, "share_resolve_code", input)
                    .await
                    .unwrap(),
                json!({"status":"passcode_required"})
            );
            let invalid = call(
                &workspace,
                &session,
                "share_resolve_code",
                json!({"shareCode":"DEMO-password","passcode":"TEST-secret"}),
            )
            .await
            .unwrap_err();
            assert_eq!(invalid["code"], "passcode_invalid");
            assert!(!invalid.to_string().contains("TEST-secret"));
            let result = call(
                &workspace,
                &session,
                "share_resolve_code",
                json!({"shareCode":"DEMO-password","passcode":"2468"}),
            )
            .await
            .unwrap();
            assert_eq!(result["status"], "ok");
            assert!(result.get("passcode").is_none());
            assert_eq!(remote.write_calls(), 0);
            assert!(call(&workspace,&session,"share_save",json!({"shareCode":"DEMO-external","itemIds":["shared-1"],"requestId":"invalid"})).await.is_err());
            let input = json!({"shareCode":"DEMO-external","targetFolderId":null,"itemIds":["shared-1","shared-2"],"requestId":"save"});
            let result = call(&workspace, &session, "share_save", input.clone())
                .await
                .unwrap();
            assert_eq!(result["savedCount"], 1);
            assert_eq!(result["results"][1]["outcome"], "failed");
            assert_eq!(
                call(&workspace, &session, "share_save", input)
                    .await
                    .unwrap(),
                result
            );
            assert_eq!(remote.write_calls(), 1);
        });
    }
}

fn request(window: &Window, cmd: &str, body: Value) -> oneshot::Receiver<Result<Value, Value>> {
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
    response
}

async fn invoke(window: &Window, cmd: &str, body: Value) -> Result<Value, Value> {
    request(window, cmd, body).await.unwrap()
}

fn assemble(
    auth: Arc<FakeAuth>,
    store: Arc<FakeCredentialStore>,
    enabled: bool,
) -> (tauri::App<MockRuntime>, Frames) {
    let (send, frames) = mpsc::unbounded_channel();
    let app = mock_builder()
        .manage(AppState::with_session("ipc-test".into(), Some(auth), store, enabled).unwrap())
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
    )
}

fn window(app: &tauri::App<MockRuntime>, label: &str) -> Window {
    WebviewWindowBuilder::new(app, label, Default::default())
        .build()
        .unwrap()
}

fn scenario(test: impl Future<Output = ()>) {
    tauri::async_runtime::block_on(async {
        tokio::time::timeout(Duration::from_secs(15), test)
            .await
            .expect("IPC scenario timed out");
    });
}

async fn frame(frames: &mut Frames, callback: u32) -> (String, usize, Value) {
    loop {
        let next = frames
            .buffered
            .iter()
            .position(|(_, id, _, _)| *id == callback);
        let (label, id, index, value) = if let Some(position) = next {
            frames.buffered.remove(position).unwrap()
        } else {
            frames.receiver.recv().await.unwrap()
        };
        if id == callback {
            return (label, index, value);
        }
        frames.buffered.push_back((label, id, index, value));
    }
}

fn channel(id: u32) -> String {
    format!("__CHANNEL__:{id}")
}

fn acl_denied(command: &str, error: Value) {
    let message = error.as_str().unwrap();
    assert!(
        message.starts_with(&format!("{command} not allowed"))
            || message == format!("Command {command} not allowed by ACL"),
        "{message}"
    );
}

#[test]
fn capability_checks_framework_acl_and_rust_caller() {
    scenario(async {
        let (app, _) = assemble(
            Arc::new(FakeAuth::default()),
            Arc::new(FakeCredentialStore::default()),
            true,
        );
        let state = app.state::<AppState>();
        let login = window(&app, "login");
        let workspace = window(&app, "workspace");
        let denied = window(&app, "denied");
        for window in [&login, &workspace] {
            let response = invoke(window, "capability_get", json!({})).await.unwrap();
            let enabled: Vec<_> = response["operations"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|op| op["enabled"] == true)
                .map(|op| &op["operationId"])
                .collect();
            assert_eq!(enabled, [&json!("auth.session.login")]);
        }
        acl_denied(
            "capability_get",
            invoke(&denied, "capability_get", json!({}))
                .await
                .unwrap_err(),
        );
        let error = read_snapshot(denied.label(), &state).unwrap_err();
        assert_eq!(
            serde_json::to_value(error).unwrap(),
            json!({
                "code": "permission_denied", "messageKey": "ipc.permission_denied", "retry": "none"
            })
        );
        assert_eq!(state.capability_reads(), 2);
        assert_eq!(
            wiring::data_dir(&app).unwrap(),
            app.path().data_dir().unwrap().join("com.mypikpak.dev")
        );
        assert_eq!(app.config().identifier, wiring::APP_IDENTIFIER);
    });
}

#[test]
fn session_acl_precedes_service_and_disabled_login_has_zero_provider_calls() {
    scenario(async {
        let auth = Arc::new(FakeAuth::default());
        let store = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
        let (app, mut frames) = assemble(auth.clone(), store.clone(), false);
        let login = window(&app, "login");
        let workspace = window(&app, "workspace");
        let unauthorized = window(&app, "viewer");
        for command in [
            "session_get",
            "session_subscribe",
            "session_start_login",
            "session_cancel_login",
            "session_logout",
        ] {
            acl_denied(
                command,
                invoke(&unauthorized, command, json!({})).await.unwrap_err(),
            );
            assert_eq!(
                access::session_window("viewer", false).unwrap_err().code,
                "permission_denied"
            );
        }
        for command in ["session_start_login", "session_cancel_login"] {
            acl_denied(
                command,
                invoke(&workspace, command, json!({})).await.unwrap_err(),
            );
            assert_eq!(
                access::session_window("workspace", true).unwrap_err().code,
                "permission_denied"
            );
        }
        assert!(store.calls().is_empty());
        assert_eq!(
            invoke(
                &login,
                "session_start_login",
                json!({"input": {}, "onEvent": channel(1)})
            )
            .await
            .unwrap_err()["code"],
            "unsupported_capability"
        );
        assert_eq!(
            invoke(
                &login,
                "session_cancel_login",
                json!({"input":{"attemptId":"old"}})
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );
        for (window, callback) in [(&login, 10), (&workspace, 11)] {
            let state = invoke(window, "session_get", json!({})).await.unwrap();
            assert_eq!(state["phase"], "signed_out");
            assert_eq!(state["session"], Value::Null);
            invoke(
                window,
                "session_subscribe",
                json!({"onEvent":channel(callback)}),
            )
            .await
            .unwrap();
            let (label, index, first) = frame(&mut frames, callback).await;
            assert_eq!((label.as_str(), index), (window.label(), 0));
            assert_eq!(first["kind"], "snapshot");
        }
        store.fail_next(StoreStep::Clear);
        store.fail_next(StoreStep::WriteRevocation);
        assert_eq!(
            invoke(&login, "session_logout", json!({"input":{}}))
                .await
                .unwrap_err()["code"],
            "storage_failed"
        );
        let state = invoke(&workspace, "session_get", json!({})).await.unwrap();
        invoke(
            &workspace,
            "session_logout",
            json!({"input":{"retryRevision":state["logoutFailure"]["revision"]}}),
        )
        .await
        .unwrap();
        assert_eq!(store.account_scope(), None);
        assert_eq!(auth.calls(AuthStep::Launch), 0);
        assert_eq!(auth.calls(AuthStep::Refresh), 0);
    });
}

#[test]
fn paused_credential_restore_orders_actual_login_window_invokes() {
    scenario(async {
        let auth = Arc::new(FakeAuth::default());
        let store = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
        let gate = store.pause_next(StoreStep::Load);
        let save_gate = store.pause_next(StoreStep::Save);
        let (app, mut frames) = assemble(auth.clone(), store.clone(), true);
        let login = window(&app, "login");
        let mut get1 = request(&login, "session_get", json!({}));
        gate.entered.await.unwrap();
        let mut get2 = request(&login, "session_get", json!({}));
        let mut subscribe = request(&login, "session_subscribe", json!({"onEvent":channel(20)}));
        let mut start = request(
            &login,
            "session_start_login",
            json!({"input":{},"onEvent":channel(21)}),
        );
        let mut cancel = request(
            &login,
            "session_cancel_login",
            json!({"input":{"attemptId":"stale"}}),
        );
        let mut logout = request(&login, "session_logout", json!({"input":{}}));
        for pending in [
            &mut get1,
            &mut get2,
            &mut subscribe,
            &mut start,
            &mut cancel,
            &mut logout,
        ] {
            assert!(matches!(
                pending.try_recv(),
                Err(oneshot::error::TryRecvError::Empty)
            ));
        }
        assert_eq!(store.calls(), [StoreStep::ReadRevocation, StoreStep::Load]);
        gate.release.send(()).unwrap();
        save_gate.entered.await.unwrap();
        assert!(matches!(
            logout.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        assert!(matches!(
            get1.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        assert!(!store.calls().contains(&StoreStep::Clear));
        save_gate.release.send(()).unwrap();
        let first = get1.await.unwrap().unwrap();
        assert_eq!(first, get2.await.unwrap().unwrap());
        assert_eq!(first["phase"], "authenticated");
        assert_eq!(first["session"].as_object().unwrap().len(), 2);
        assert!(!first.to_string().contains("synthetic-refresh"));
        subscribe.await.unwrap().unwrap();
        let (_, index, frame) = frame(&mut frames, 20).await;
        assert_eq!(index, 0);
        assert_eq!(frame["kind"], "snapshot");
        assert_eq!(frame["revision"], first["revision"]);
        assert_eq!(
            start.await.unwrap().unwrap_err()["code"],
            "request_conflict"
        );
        assert_eq!(
            cancel.await.unwrap().unwrap_err()["code"],
            "session_changed"
        );
        assert_eq!(logout.await.unwrap().unwrap_err()["code"], "invalid_input");
        assert_eq!(auth.calls(AuthStep::Refresh), 1);
        assert_eq!(auth.calls(AuthStep::Launch), 0);
        invoke(
            &login,
            "session_logout",
            json!({"input":{"expectedSessionId":first["sessionId"]}}),
        )
        .await
        .unwrap();
        assert_eq!(store.account_scope(), None);
    });
}

#[test]
fn cold_restore_saves_rotated_token_and_a_second_cold_start_authenticates() {
    scenario(async {
        use mypikpak_core::session::AuthRemote;

        let auth = Arc::new(FakeAuth::default().with_refresh_rotation());
        let seed = Account::A.credential();
        let store = Arc::new(FakeCredentialStore::new(Some(seed.clone())));
        for generation in 1..=2 {
            let (app, _) = assemble(auth.clone(), store.clone(), true);
            let login = window(&app, "login");
            let projection = invoke(&login, "session_get", json!({})).await.unwrap();
            assert_eq!(projection["phase"], "authenticated");
            let stored = store.load().await.unwrap().unwrap();
            assert!(stored.refresh_token == format!("{}-{generation}", seed.refresh_token));
        }
        assert!(matches!(
            auth.refresh_tokens(&seed.account_scope, &seed.refresh_token)
                .await,
            Err(DomainError::AuthExpired)
        ));
    });
}

#[test]
fn paused_tombstone_clear_orders_actual_login_window_invokes() {
    scenario(async {
        for fails in [false, true] {
            let auth = Arc::new(FakeAuth::default());
            auth.next_login(Account::B, None);
            let store = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
            store.write_revocation(&"synthetic-a".into()).await.unwrap();
            if fails {
                store.fail_next(StoreStep::Clear);
            }
            let gate = store.pause_next(StoreStep::Clear);
            let (app, mut frames) = assemble(auth.clone(), store.clone(), true);
            let login = window(&app, "login");
            let mut get1 = request(&login, "session_get", json!({}));
            gate.entered.await.unwrap();
            let mut get2 = request(&login, "session_get", json!({}));
            let mut sub = request(&login, "session_subscribe", json!({"onEvent":channel(30)}));
            let mut start = request(
                &login,
                "session_start_login",
                json!({"input":{},"onEvent":channel(31)}),
            );
            for pending in [&mut get1, &mut get2, &mut sub, &mut start] {
                assert!(matches!(
                    pending.try_recv(),
                    Err(oneshot::error::TryRecvError::Empty)
                ));
            }
            assert_eq!(
                store.calls(),
                [
                    StoreStep::WriteRevocation,
                    StoreStep::ReadRevocation,
                    StoreStep::Clear
                ]
            );
            gate.release.send(()).unwrap();
            let (a, b, started) = (get1.await, get2.await, start.await);
            sub.await.unwrap().unwrap();
            let (_, first_index, first) = frame(&mut frames, 30).await;
            assert_eq!(first_index, 0);
            assert_eq!(first["kind"], "snapshot");
            if fails {
                for failure in [a, b, started] {
                    assert_eq!(failure.unwrap().unwrap_err()["code"], "storage_failed");
                }
                assert_eq!(first["phase"], "signed_out");
                assert_eq!(
                    store
                        .calls()
                        .iter()
                        .filter(|&&step| step == StoreStep::Save)
                        .count(),
                    0
                );
                invoke(
                    &login,
                    "session_logout",
                    json!({"input":{"retryRevision": first["logoutFailure"]["revision"]}}),
                )
                .await
                .unwrap();
                invoke(
                    &login,
                    "session_start_login",
                    json!({"input":{},"onEvent":channel(31)}),
                )
                .await
                .unwrap();
            } else {
                // Concurrent calls may observe a later committed phase, but never account A.
                for response in [a, b] {
                    let value = response.unwrap().unwrap();
                    assert_ne!(value["session"]["accountLabel"], "合成账号 A");
                    assert!(value["revision"].as_u64().unwrap() >= 2);
                }
                started.unwrap().unwrap();
            }
            for step in ["waiting_browser", "verifying", "settled"] {
                let (_, _, event) = frame(&mut frames, 31).await;
                assert_eq!(event["kind"], step);
                if step == "settled" {
                    assert_eq!(event["result"]["session"]["accountLabel"], "合成账号 B");
                }
            }
            assert_eq!(store.account_scope().as_deref(), Some("synthetic-b"));
            let calls = store.calls();
            assert!(!calls.contains(&StoreStep::Load));
            assert!(
                calls
                    .iter()
                    .position(|step| *step == StoreStep::RemoveRevocation)
                    .unwrap()
                    < calls
                        .iter()
                        .position(|step| *step == StoreStep::Save)
                        .unwrap()
            );
            assert_eq!(auth.calls(AuthStep::Launch), 1);
        }
    });
}

#[test]
fn fake_failures_and_cancellation_have_one_redacted_terminal_frame() {
    scenario(async {
        let auth = Arc::new(FakeAuth::default());
        let store = Arc::new(FakeCredentialStore::default());
        let (app, mut frames) = assemble(auth.clone(), store.clone(), true);
        let login = window(&app, "login");
        let errors = [
            (Some(DomainError::LaunchFailed), "launch_failed"),
            (Some(DomainError::AuthDenied), "auth_denied"),
            (Some(DomainError::AuthExpired), "auth_expired"),
            (Some(DomainError::NetworkFailed), "network_failed"),
            (None, "storage_failed"),
        ];
        for (index, (upstream, code)) in errors.into_iter().enumerate() {
            let callback = 40 + index as u32;
            auth.next_login(Account::A, upstream);
            if upstream.is_none() {
                store.fail_next(StoreStep::Save);
            }
            let attempt = invoke(
                &login,
                "session_start_login",
                json!({"input":{},"onEvent":channel(callback)}),
            )
            .await
            .unwrap();
            let mut expected_index = 0;
            loop {
                let (label, index, value) = frame(&mut frames, callback).await;
                assert_eq!(label, "login");
                assert_eq!(index, expected_index);
                expected_index += 1;
                assert_eq!(value["seq"], expected_index);
                assert_eq!(value["attemptId"], attempt["attemptId"]);
                if value["kind"] == "settled" {
                    assert_eq!(value["result"]["error"]["code"], code);
                    assert!(!value.to_string().contains("synthetic-access"));
                    break;
                }
            }
            assert_eq!(
                invoke(&login, "session_get", json!({})).await.unwrap()["phase"],
                "failed"
            );
            assert_eq!(store.account_scope(), None);
        }
        let gate = auth.pause_next(AuthStep::BrowserReturn);
        let attempt = invoke(
            &login,
            "session_start_login",
            json!({"input":{},"onEvent":channel(50)}),
        )
        .await
        .unwrap();
        gate.entered.await.unwrap();
        assert_eq!(frame(&mut frames, 50).await.2["kind"], "waiting_browser");
        invoke(&login, "session_cancel_login", json!({"input":attempt}))
            .await
            .unwrap();
        let (_, index, terminal) = frame(&mut frames, 50).await;
        assert_eq!(index, 1);
        assert_eq!(terminal["result"]["error"]["code"], "cancelled");
        gate.release.send(()).unwrap();
        assert_eq!(
            invoke(&login, "session_get", json!({})).await.unwrap()["phase"],
            "signed_out"
        );
    });
}

fn drive_app(
    remote: Option<Arc<dyn mypikpak_core::drive::DriveRemote>>,
) -> tauri::App<MockRuntime> {
    mock_builder()
        .manage(
            AppState::with_drive(
                "drive-ipc-test".into(),
                Some(Arc::new(FakeAuth::default())),
                Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
                true,
                remote,
            )
            .unwrap(),
        )
        .invoke_handler(export::builder().invoke_handler())
        .build(tauri::generate_context!())
        .unwrap()
}

async fn drive_session(window: &Window) -> Value {
    invoke(window, "session_get", json!({})).await.unwrap()["sessionId"].clone()
}

#[test]
fn drive_invoke_requires_workspace_explicit_nullable_parent_and_current_scope() {
    scenario(async {
        use mypikpak_provider_fake::drive::FakeDrive;
        let fake = Arc::new(FakeDrive::default());
        let app = drive_app(Some(fake.clone()));
        let login = window(&app, "login");
        let workspace = window(&app, "workspace");
        let viewer = window(&app, "viewer");
        let input = json!({"input":{"parentId":null,"expectedSessionId":"not-committed"}});
        assert_eq!(
            invoke(&workspace, "drive_list", input.clone())
                .await
                .unwrap_err()["code"],
            "session_changed"
        );
        for origin in [&login, &viewer] {
            for cmd in ["drive_list", "drive_get"] {
                acl_denied(cmd, invoke(origin, cmd, input.clone()).await.unwrap_err());
            }
            let dto = serde_json::from_value(input["input"].clone()).unwrap();
            let error =
                mypikpak_desktop::commands::drive::drive_list(origin.clone(), app.state(), dto)
                    .await
                    .err()
                    .unwrap();
            assert_eq!(error.code, "permission_denied");
            let dto = serde_json::from_value(json!({"entryId":"item","expectedSessionId":"old"}))
                .unwrap();
            assert_eq!(
                mypikpak_desktop::commands::drive::drive_get(origin.clone(), app.state(), dto)
                    .await
                    .err()
                    .unwrap()
                    .code,
                "permission_denied"
            );
        }
        let sid = drive_session(&workspace).await;
        for input in [
            json!({"expectedSessionId":sid}),
            json!({"parentId":null,"expectedSessionId":sid,"unknown":true}),
            json!({"parentId":null,"expectedSessionId":sid,"filterCategory":"garbage"}),
            json!({"parentId":[],"expectedSessionId":sid}),
        ] {
            let rejected = invoke(&workspace, "drive_list", json!({"input":input}))
                .await
                .unwrap_err();
            assert!(
                rejected
                    .as_str()
                    .unwrap()
                    .starts_with("invalid args `input` for command `drive_list`:"),
                "{rejected}"
            );
        }
        assert_eq!(
            invoke(
                &workspace,
                "drive_list",
                json!({"input":{"parentId":null,"cursor":"forged","expectedSessionId":sid}})
            )
            .await
            .unwrap_err()["code"],
            "invalid_input"
        );
        assert_eq!(fake.calls(), 0);
        let first = invoke(
            &workspace,
            "drive_list",
            json!({"input":{"parentId":null,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(first["items"].as_array().unwrap().len(), 8);
        let cursor = &first["nextCursor"];
        assert!(cursor.as_str().unwrap().contains(':'));
        let next = invoke(&workspace, "drive_list", json!({"input":{
            "parentId":null,"expectedSessionId":sid,"cursor":cursor,
            "sortField": null, "sortDirection": "desc", "foldersFirst": true, "filterCategory":"all"
        }})).await.unwrap();
        assert_eq!(next["nextCursor"], Value::Null);
        let detail = invoke(
            &workspace,
            "drive_get",
            json!({"input":{"entryId":"travel-img-1","expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(
            detail["locationPath"],
            json!([{"id":null,"name":"全部文件"},{"id":"fixture-folder-travel","name":"旅行照片"}])
        );
        assert!(detail["sizeBytes"].is_u64());
        assert_eq!(fake.calls(), 3);
        let disabled = drive_app(None);
        let window_disabled = window(&disabled, "workspace");
        let sid = drive_session(&window_disabled).await;
        assert_eq!(
            invoke(
                &window_disabled,
                "drive_list",
                json!({"input":{"parentId":null,"expectedSessionId":sid}})
            )
            .await
            .unwrap_err()["code"],
            "unsupported_capability"
        );
    });
}

#[test]
fn drive_errors_use_operation_context() {
    scenario(async {
        use mypikpak_provider_fake::drive::{DriveScenario, FakeDrive};
        for (scene, key) in [
            (DriveScenario::RootFailOnce, "drive.load_failed"),
            (DriveScenario::AppendFailOnce, "drive.append_failed"),
            (DriveScenario::DetailsFailOnce, "drive.details_failed"),
        ] {
            let app = drive_app(Some(Arc::new(FakeDrive::new(scene))));
            let workspace = window(&app, "workspace");
            let sid = drive_session(&workspace).await;
            let first = json!({"input":{"parentId":null,"expectedSessionId":sid}});
            let (cmd, input, op) = match scene {
                DriveScenario::AppendFailOnce => {
                    let page = invoke(&workspace, "drive_list", first).await.unwrap();
                    (
                        "drive_list",
                        json!({"input":{"parentId":null,"expectedSessionId":sid,"cursor":page["nextCursor"]}}),
                        "drive.list.children",
                    )
                }
                DriveScenario::DetailsFailOnce => (
                    "drive_get",
                    json!({"input":{"entryId":"fixture-doc-1","expectedSessionId":sid}}),
                    "drive.item.get",
                ),
                _ => ("drive_list", first, "drive.list.children"),
            };
            assert_eq!(
                invoke(&workspace, cmd, input.clone()).await.unwrap_err(),
                json!({"code":"network_failed","messageKey":key,"retry":"manual","operationId":op})
            );
            assert!(invoke(&workspace, cmd, input).await.is_ok());
            let error = invoke(
                &workspace,
                "drive_get",
                json!({"input":{"entryId":"fixture-b-1","expectedSessionId":sid}}),
            )
            .await
            .unwrap_err();
            assert_eq!(error["code"], "drive_not_found");
            assert!(error.get("locationPath").is_none());
        }
    });
}

#[test]
fn drive_dto_safe_integer_limits_apply_to_size_and_each_statistic() {
    use mypikpak_desktop::ipc::dto::{DriveEntryDetailDto, DriveEntryDto};
    use mypikpak_domain::drive::{
        DriveEntry, DriveEntryDetail, EntryCategory, EntryId, EntryKind, FolderStats,
    };
    const MAX: u64 = 9_007_199_254_740_991;
    let entry = |size| DriveEntry {
        id: EntryId("synthetic".into()),
        name: "test".into(),
        kind: EntryKind::File,
        category: EntryCategory::Other,
        size_bytes: Some(size),
        modified_at: None,
        starred: false,
    };
    let dto = DriveEntryDto::try_from(entry(MAX)).unwrap();
    assert_eq!(serde_json::to_value(dto).unwrap()["sizeBytes"], MAX);
    assert_eq!(
        DriveEntryDto::try_from(entry(MAX + 1)).err(),
        Some(DomainError::DriveInvalidResponse)
    );
    for (folders, files) in [(MAX, MAX), (MAX + 1, 0), (0, MAX + 1)] {
        let dto = DriveEntryDetailDto::try_from(DriveEntryDetail {
            entry: entry(0),
            location_path: vec![],
            created_at: None,
            folder_stats: Some(FolderStats {
                folder_count: folders,
                file_count: files,
            }),
        });
        if folders == MAX {
            assert_eq!(
                serde_json::to_value(dto.unwrap()).unwrap()["folderStats"],
                json!({"folderCount":MAX,"fileCount":MAX})
            );
        } else {
            assert_eq!(dto.err(), Some(DomainError::DriveInvalidResponse));
        }
    }
}

fn services_app(
    drive: Option<Arc<dyn mypikpak_core::drive::DriveRemote>>,
    trash: Option<Arc<dyn mypikpak_core::trash::TrashRemote>>,
) -> tauri::App<MockRuntime> {
    mock_builder()
        .manage(
            AppState::with_services(
                "write-ipc-test".into(),
                Some(Arc::new(FakeAuth::default())),
                Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
                true,
                drive,
                trash,
                Some(Arc::new(|| Some("token-1".to_string()))),
            )
            .unwrap(),
        )
        .invoke_handler(export::builder().invoke_handler())
        .build(tauri::generate_context!())
        .unwrap()
}

fn shared_fakes(
    drive_scenario: mypikpak_provider_fake::drive::DriveScenario,
    trash_scenario: mypikpak_provider_fake::trash::TrashScenario,
) -> (
    Arc<mypikpak_provider_fake::drive::FakeDrive>,
    Arc<mypikpak_provider_fake::trash::FakeTrash>,
) {
    use mypikpak_provider_fake::drive::FakeDrive;
    use mypikpak_provider_fake::trash::FakeTrash;
    let tree = FakeDrive::new_shared_tree();
    (
        Arc::new(FakeDrive::with_tree(tree.clone(), drive_scenario)),
        Arc::new(FakeTrash::with_tree(tree, trash_scenario)),
    )
}

#[test]
fn write_and_trash_commands_require_workspace_acl_and_capability() {
    scenario(async {
        let (drive, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            mypikpak_provider_fake::trash::TrashScenario::Normal,
        );
        let app = services_app(Some(drive.clone()), Some(trash.clone()));
        let login = window(&app, "login");
        let viewer = window(&app, "viewer");
        for origin in [&login, &viewer] {
            for cmd in [
                "drive_create_folder",
                "drive_rename",
                "drive_set_starred",
                "drive_list_folders",
                "drive_move",
                "drive_copy",
                "drive_reconcile_mutation",
                "trash_move",
                "trash_list",
                "trash_restore",
                "trash_issue_confirmation",
                "trash_delete_permanently",
                "trash_empty",
                "trash_reconcile_mutation",
            ] {
                acl_denied(cmd, invoke(origin, cmd, json!({})).await.unwrap_err());
            }
        }
        assert_eq!(drive.calls(), 0);
        assert_eq!(trash.calls(), 0);
        let dto = serde_json::from_value(json!({
            "parentId": null, "name": "x", "expectedSessionId": "s", "requestId": "r"
        }))
        .unwrap();
        assert_eq!(
            mypikpak_desktop::commands::drive::drive_create_folder(login.clone(), app.state(), dto)
                .await
                .err()
                .unwrap()
                .code,
            "permission_denied"
        );
        let disabled = services_app(None, None);
        let workspace = window(&disabled, "workspace");
        let sid = drive_session(&workspace).await;
        for (cmd, body) in [
            (
                "drive_create_folder",
                json!({"parentId":null,"name":"x","expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "drive_rename",
                json!({"entryId":"fixture-doc-1","newName":"x","expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "drive_set_starred",
                json!({"entryIds":["a"],"starred":true,"expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "drive_list_folders",
                json!({"parentId":null,"expectedSessionId":sid}),
            ),
            (
                "drive_move",
                json!({"entryIds":["a"],"targetFolderId":null,"expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "drive_copy",
                json!({"entryIds":["a"],"targetFolderId":null,"expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "trash_move",
                json!({"entryIds":["a"],"expectedSessionId":sid,"requestId":"r"}),
            ),
            ("trash_list", json!({"expectedSessionId":sid})),
            (
                "trash_restore",
                json!({"entryIds":["a"],"expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "trash_issue_confirmation",
                json!({"scope":{"kind":"empty_all"},"expectedSessionId":sid}),
            ),
            (
                "trash_delete_permanently",
                json!({"confirmationToken":"t","expectedSessionId":sid}),
            ),
            (
                "trash_empty",
                json!({"confirmationToken":"t","expectedSessionId":sid}),
            ),
        ] {
            assert_eq!(
                invoke(&workspace, cmd, json!({"input":body}))
                    .await
                    .unwrap_err()["code"],
                "unsupported_capability",
                "{cmd}"
            );
        }
        for (cmd, operation) in [
            ("drive_reconcile_mutation", "drive.reconcile_mutation"),
            ("trash_reconcile_mutation", "trash.reconcile_mutation"),
        ] {
            assert_eq!(
                invoke(
                    &workspace,
                    cmd,
                    json!({"input":{"mutationReceiptId":format!("{sid}:999"),"expectedSessionId":sid}}),
                )
                .await
                .unwrap_err(),
                json!({"code":"operation_not_found","messageKey":"drive.operation_not_found","retry":"none","operationId":operation})
            );
        }
        assert_eq!(drive.calls(), 0);
        assert_eq!(trash.calls(), 0);
    });
}

#[test]
fn drive_create_folder_conflict_suggestion_and_name_validation() {
    scenario(async {
        use mypikpak_provider_fake::drive::FakeDrive;
        let fake = Arc::new(FakeDrive::default());
        let app = services_app(Some(fake.clone()), None);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let conflict = invoke(
            &workspace,
            "drive_create_folder",
            json!({"input":{"parentId":null,"name":"旅行照片","expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap();
        assert_eq!(
            conflict,
            json!({"status":"name_conflict","suggestedName":"旅行照片(1)"})
        );
        for name in ["  ", "..", "a/b", "a\\b", "a\u{7}b"] {
            assert_eq!(
                invoke(
                    &workspace,
                    "drive_create_folder",
                    json!({"input":{"parentId":null,"name":name,"expectedSessionId":sid,"requestId":"r1"}}),
                )
                .await
                .unwrap_err()["code"],
                "invalid_input",
                "{name:?}"
            );
        }
        assert_eq!(fake.calls(), 1);
        let missing = invoke(
            &workspace,
            "drive_create_folder",
            json!({"input":{"parentId":null,"expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap_err();
        assert!(
            missing
                .as_str()
                .unwrap()
                .starts_with("invalid args `input`"),
            "{missing}"
        );
        let unknown = invoke(
            &workspace,
            "drive_create_folder",
            json!({"input":{"parentId":null,"name":"x","expectedSessionId":sid,"requestId":"r1","extra":1}}),
        )
        .await
        .unwrap_err();
        assert!(
            unknown
                .as_str()
                .unwrap()
                .starts_with("invalid args `input`"),
            "{unknown}"
        );
        let created = invoke(
            &workspace,
            "drive_create_folder",
            json!({"input":{"parentId":null,"name":"新目录","expectedSessionId":sid,"requestId":"r2"}}),
        )
        .await
        .unwrap();
        assert_eq!(created["status"], "created");
        assert_eq!(created["entry"]["name"], "新目录");
        assert_eq!(created["entry"]["kind"], "folder");
        assert_eq!(fake.calls(), 2);
        let listing = invoke(
            &workspace,
            "drive_list",
            json!({"input":{"parentId":null,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert!(
            listing["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == created["entry"]["id"])
        );
    });
}

#[test]
fn drive_rename_star_and_request_replay_by_request_id() {
    scenario(async {
        use mypikpak_provider_fake::drive::FakeDrive;
        let fake = Arc::new(FakeDrive::default());
        let app = services_app(Some(fake.clone()), None);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let renamed = invoke(
            &workspace,
            "drive_rename",
            json!({"input":{"entryId":"fixture-doc-1","newName":"重命名.pdf","expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap();
        assert_eq!(renamed["status"], "renamed");
        assert_eq!(renamed["entry"]["name"], "重命名.pdf");
        let calls = fake.calls();
        let replay = invoke(
            &workspace,
            "drive_rename",
            json!({"input":{"entryId":"fixture-doc-1","newName":"重命名.pdf","expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap();
        assert_eq!(replay, renamed);
        assert_eq!(fake.calls(), calls);
        assert_eq!(
            invoke(
                &workspace,
                "drive_rename",
                json!({"input":{"entryId":"fixture-doc-1","newName":"别的名字.pdf","expectedSessionId":sid,"requestId":"r1"}}),
            )
            .await
            .unwrap_err()["code"],
            "request_conflict"
        );
        assert_eq!(
            invoke(
                &workspace,
                "drive_rename",
                json!({"input":{"entryId":"missing","newName":"x.pdf","expectedSessionId":sid,"requestId":"r3"}}),
            )
            .await
            .unwrap_err(),
            json!({"code":"drive_not_found","messageKey":"drive.not_found","retry":"none","operationId":"drive.entry.rename"})
        );
        let starred = invoke(
            &workspace,
            "drive_set_starred",
            json!({"input":{"entryIds":["fixture-doc-1","fixture-image-1"],"starred":true,"expectedSessionId":sid,"requestId":"r4"}}),
        )
        .await
        .unwrap();
        assert_eq!(
            starred,
            json!({"results":[
                {"entryId":"fixture-doc-1","name":"重命名.pdf","outcome":"succeeded"},
                {"entryId":"fixture-image-1","name":"海岸日出.jpg","outcome":"succeeded"}
            ]})
        );
        let detail = invoke(
            &workspace,
            "drive_get",
            json!({"input":{"entryId":"fixture-doc-1","expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(detail["starred"], true);
    });
}

#[test]
fn drive_list_folders_move_fences_and_batch_partial_failures() {
    scenario(async {
        use mypikpak_provider_fake::drive::DriveScenario;
        let (normal, _) = shared_fakes(
            DriveScenario::Normal,
            mypikpak_provider_fake::trash::TrashScenario::Normal,
        );
        let app = services_app(Some(normal.clone()), None);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let folders = invoke(
            &workspace,
            "drive_list_folders",
            json!({"input":{"parentId":null,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        let names: Vec<_> = folders["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "2026 夏季归档",
                "异常测试目录",
                "旅行照片",
                "空归档夹",
                "重复游标测试"
            ]
        );
        assert!(
            folders["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["kind"] == "folder")
        );
        assert_eq!(folders["nextCursor"], Value::Null);
        for target in ["fixture-folder-travel", "travel-folder-sub"] {
            assert_eq!(
                invoke(
                    &workspace,
                    "drive_move",
                    json!({"input":{"entryIds":["fixture-folder-travel"],"targetFolderId":target,"expectedSessionId":sid,"requestId":"m1"}}),
                )
                .await
                .unwrap_err(),
                json!({"code":"invalid_input","messageKey":"drive.move_into_subtree","retry":"none","operationId":"drive.entry.move"})
            );
        }
        assert_eq!(normal.calls(), 2);
        // Copying into the current parent numbers the duplicate instead of overwriting.
        let copied = invoke(
            &workspace,
            "drive_copy",
            json!({"input":{"entryIds":["fixture-doc-1"],"targetFolderId":null,"expectedSessionId":sid,"requestId":"c1"}}),
        )
        .await
        .unwrap();
        assert_eq!(copied["targetLabel"], "全部文件");
        assert_eq!(copied["results"][0]["outcome"], "succeeded");
        assert_eq!(copied["results"][0]["finalName"], "拍摄清单(1).pdf");
        let (partial, _) = shared_fakes(
            DriveScenario::WritePartialFail,
            mypikpak_provider_fake::trash::TrashScenario::Normal,
        );
        let app = services_app(Some(partial), None);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let moved = invoke(
            &workspace,
            "drive_move",
            json!({"input":{"entryIds":["fixture-doc-1","fixture-image-1"],"targetFolderId":"fixture-folder-travel","expectedSessionId":sid,"requestId":"m1"}}),
        )
        .await
        .unwrap();
        assert_eq!(moved["targetLabel"], "旅行照片");
        assert_eq!(moved["results"][0]["outcome"], "succeeded");
        assert_eq!(moved["results"][0].get("finalName"), None);
        assert_eq!(moved["results"][1]["outcome"], "failed");
        assert_eq!(moved["results"][1]["code"], "network_failed");
        assert_eq!(moved["results"][1].get("operationId"), None);
    });
}

#[test]
fn drive_write_timeout_unknown_carries_receipt_and_reconciles() {
    scenario(async {
        use mypikpak_provider_fake::drive::{DriveScenario, FakeDrive};
        let fake = Arc::new(FakeDrive::new(DriveScenario::WriteTimeoutUnknown));
        let app = services_app(Some(fake.clone()), None);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let input = json!({"input":{"entryIds":["fixture-doc-1"],"targetFolderId":"fixture-folder-travel","expectedSessionId":sid,"requestId":"m1"}});
        let first = invoke(&workspace, "drive_move", input.clone())
            .await
            .unwrap_err();
        assert_eq!(first["code"], "outcome_unknown");
        assert_eq!(first["messageKey"], "drive.mutation_unknown");
        assert_eq!(first["retry"], "reconcile");
        let receipt = first["operationId"].as_str().unwrap();
        assert!(receipt.contains(':'));
        let calls = fake.calls();
        assert_eq!(
            invoke(&workspace, "drive_move", input).await.unwrap_err(),
            first
        );
        assert_eq!(fake.calls(), calls);
        let resolved = invoke(
            &workspace,
            "drive_reconcile_mutation",
            json!({"input":{"mutationReceiptId":receipt,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(resolved["status"], "resolved");
        assert_eq!(resolved["results"][0]["outcome"], "succeeded");
        assert_eq!(
            invoke(
                &workspace,
                "drive_reconcile_mutation",
                json!({"input":{"mutationReceiptId":"missing:0","expectedSessionId":sid}}),
            )
            .await
            .unwrap_err()["code"],
            "operation_not_found"
        );
        let listing = invoke(
            &workspace,
            "drive_list",
            json!({"input":{"parentId":null,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert!(
            listing["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["id"] != "fixture-doc-1")
        );
    });
}

#[test]
fn trash_move_list_restore_purge_and_token_single_use() {
    scenario(async {
        let (drive, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            mypikpak_provider_fake::trash::TrashScenario::Normal,
        );
        let app = services_app(Some(drive), Some(trash.clone()));
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let moved = invoke(
            &workspace,
            "trash_move",
            json!({"input":{"entryIds":["fixture-doc-1"],"expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap();
        assert_eq!(
            moved,
            json!({"results":[{"entryId":"fixture-doc-1","name":"拍摄清单.pdf","outcome":"succeeded"}]})
        );
        let page = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(page["discoveredTotalCount"], 8);
        assert_eq!(page["items"].as_array().unwrap().len(), 8);
        assert!(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == "fixture-doc-1")
        );
        let ticket = invoke(
            &workspace,
            "trash_issue_confirmation",
            json!({"input":{"scope":{"kind":"delete_selected","targetIds":["trash-doc-1"]},"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(ticket["confirmationToken"], "token-1");
        assert_eq!(
            ticket["scope"],
            json!({"kind":"delete_selected","targetIds":["trash-doc-1"]})
        );
        let purged = invoke(
            &workspace,
            "trash_delete_permanently",
            json!({"input":{"confirmationToken":"token-1","expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(purged["results"][0]["outcome"], "succeeded");
        assert_eq!(purged["remainingTotalCount"], 7);
        for token in ["token-1", "forged"] {
            assert_eq!(
                invoke(
                    &workspace,
                    "trash_delete_permanently",
                    json!({"input":{"confirmationToken":token,"expectedSessionId":sid}}),
                )
                .await
                .unwrap_err(),
                json!({"code":"confirmation_invalidated","messageKey":"trash.confirmation_invalidated","retry":"none","operationId":"trash.entry.purge"})
            );
        }
        assert_eq!(
            invoke(
                &workspace,
                "trash_delete_permanently",
                json!({"input":{"confirmationToken":" ","expectedSessionId":sid}}),
            )
            .await
            .unwrap_err()["code"],
            "invalid_input"
        );
        assert_eq!(
            invoke(
                &workspace,
                "trash_empty",
                json!({"input":{"confirmationToken":"token-1","expectedSessionId":sid}}),
            )
            .await
            .unwrap_err()["code"],
            "confirmation_invalidated"
        );
        let after = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(after["discoveredTotalCount"], 7);
        // Restore in place brings the entry back into the drive tree.
        let restored = invoke(
            &workspace,
            "trash_restore",
            json!({"input":{"entryIds":["fixture-doc-1"],"expectedSessionId":sid,"requestId":"r2"}}),
        )
        .await
        .unwrap();
        assert_eq!(restored["status"], "restored");
        assert_eq!(restored["targetLabel"], "全部文件");
        assert_eq!(restored["results"][0]["outcome"], "succeeded");
        assert!(trash.calls() > 0);
    });
}

#[test]
fn trash_empty_all_covers_two_pages_and_scope_change_invalidates() {
    scenario(async {
        use mypikpak_provider_fake::trash::TrashScenario;
        let (_, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            TrashScenario::TrashTwoPagesSeven,
        );
        let app = services_app(None, Some(trash.clone()));
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let first = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(first["items"].as_array().unwrap().len(), 4);
        assert_eq!(first["discoveredTotalCount"], 7);
        let cursor = first["nextCursor"].clone();
        assert!(cursor.as_str().unwrap().contains(':'));
        let second = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid,"cursor":cursor}}),
        )
        .await
        .unwrap();
        assert_eq!(second["items"].as_array().unwrap().len(), 3);
        assert_eq!(second["nextCursor"], Value::Null);
        assert_eq!(second["discoveredTotalCount"], 7);
        let ticket = invoke(
            &workspace,
            "trash_issue_confirmation",
            json!({"input":{"scope":{"kind":"empty_all"},"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(
            ticket["scope"],
            json!({"kind":"empty_all","discoveredTotalCount":7,"scopeEpoch":0})
        );
        let emptied = invoke(
            &workspace,
            "trash_empty",
            json!({"input":{"confirmationToken":"token-1","expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(emptied["deletedTotalCount"], 7);
        assert!(emptied["newScopeEpoch"].as_u64().unwrap() >= 1);
        let after = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(after["items"].as_array().unwrap().len(), 0);
        assert_eq!(after["nextCursor"], Value::Null);

        let (_, scope_change) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            TrashScenario::TrashScopeMutatesDuringConfirm,
        );
        let app = services_app(None, Some(scope_change.clone()));
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        invoke(
            &workspace,
            "trash_issue_confirmation",
            json!({"input":{"scope":{"kind":"empty_all"},"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(
            invoke(
                &workspace,
                "trash_empty",
                json!({"input":{"confirmationToken":"token-1","expectedSessionId":sid}}),
            )
            .await
            .unwrap_err()["code"],
            "confirmation_invalidated"
        );
        let still = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(still["discoveredTotalCount"], 8);
    });
}

#[test]
fn trash_restore_original_parent_missing_then_targeted() {
    scenario(async {
        use mypikpak_provider_fake::trash::TrashScenario;
        let (drive, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            TrashScenario::TrashRestoreParentMissing,
        );
        let app = services_app(Some(drive), Some(trash.clone()));
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let missing = invoke(
            &workspace,
            "trash_restore",
            json!({"input":{"entryIds":["trash-video-1"],"expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap();
        assert_eq!(missing["status"], "original_parent_missing");
        assert_eq!(missing["missingEntryIds"], json!(["trash-video-1"]));
        assert_eq!(missing["originalPathLabel"], "全部文件/旅行照片");
        let restored = invoke(
            &workspace,
            "trash_restore",
            json!({"input":{"entryIds":["trash-video-1"],"targetFolderId":"fixture-folder-deep","expectedSessionId":sid,"requestId":"r2"}}),
        )
        .await
        .unwrap();
        assert_eq!(restored["status"], "restored");
        assert_eq!(restored["targetLabel"], "2026 夏季归档");
        assert_eq!(restored["results"][0]["outcome"], "succeeded");
    });
}

#[test]
fn session_mismatch_fences_all_write_commands_and_errors_stay_redacted() {
    scenario(async {
        let (drive, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            mypikpak_provider_fake::trash::TrashScenario::Normal,
        );
        let app = services_app(Some(drive.clone()), Some(trash.clone()));
        let workspace = window(&app, "workspace");
        for (cmd, body) in [
            (
                "drive_create_folder",
                json!({"parentId":null,"name":"x","expectedSessionId":"stale","requestId":"r"}),
            ),
            (
                "drive_rename",
                json!({"entryId":"a","newName":"x","expectedSessionId":"stale","requestId":"r"}),
            ),
            (
                "drive_set_starred",
                json!({"entryIds":["a"],"starred":true,"expectedSessionId":"stale","requestId":"r"}),
            ),
            (
                "drive_list_folders",
                json!({"parentId":null,"expectedSessionId":"stale"}),
            ),
            (
                "drive_move",
                json!({"entryIds":["a"],"targetFolderId":null,"expectedSessionId":"stale","requestId":"r"}),
            ),
            (
                "drive_copy",
                json!({"entryIds":["a"],"targetFolderId":null,"expectedSessionId":"stale","requestId":"r"}),
            ),
            (
                "trash_move",
                json!({"entryIds":["a"],"expectedSessionId":"stale","requestId":"r"}),
            ),
            ("trash_list", json!({"expectedSessionId":"stale"})),
            (
                "trash_restore",
                json!({"entryIds":["a"],"expectedSessionId":"stale","requestId":"r"}),
            ),
            (
                "trash_issue_confirmation",
                json!({"scope":{"kind":"empty_all"},"expectedSessionId":"stale"}),
            ),
            (
                "trash_delete_permanently",
                json!({"confirmationToken":"t","expectedSessionId":"stale"}),
            ),
            (
                "trash_empty",
                json!({"confirmationToken":"t","expectedSessionId":"stale"}),
            ),
            (
                "drive_reconcile_mutation",
                json!({"mutationReceiptId":"stale:0","expectedSessionId":"stale"}),
            ),
            (
                "trash_reconcile_mutation",
                json!({"mutationReceiptId":"stale:0","expectedSessionId":"stale"}),
            ),
        ] {
            let error = invoke(&workspace, cmd, json!({"input":body}))
                .await
                .unwrap_err();
            assert_eq!(error["code"], "session_changed", "{cmd}");
            let text = error.to_string();
            assert!(!text.contains("token-1"));
            assert!(!text.contains('\\'));
            assert!(!text.contains("synthetic-"));
        }
        assert_eq!(drive.calls(), 0);
        assert_eq!(trash.calls(), 0);
    });
}

mod transfers {
    use super::*;
    use mypikpak_core::transfers::{
        ControlAction, TransferEvent,
        ports::{Clock, TransferFuture, TransferRemote},
    };
    use mypikpak_desktop::{
        ipc::dto::TransferEventDto,
        platform::{
            clock::MonotonicClock,
            pickers::{
                DESTINATION_GRANT_TTL_MS, DestinationRegistry, FakeDirectoryPicker, FakePick,
            },
            transfer_fs::DisabledFs,
        },
        wiring::TransferAssembly,
    };
    use mypikpak_domain::transfers::TransferId;
    use mypikpak_provider_fake::transfers::{FakeTransfer, TransferScenario};
    use std::sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    };

    struct StepClock(AtomicU64);

    impl Clock for StepClock {
        fn now_ms(&self) -> u64 {
            self.0.load(Ordering::Relaxed)
        }

        fn sleep_until<'a>(&'a self, deadline_ms: u64) -> TransferFuture<'a, ()> {
            self.0.fetch_max(deadline_ms, Ordering::Relaxed);
            Box::pin(std::future::ready(Ok(())))
        }
    }

    fn picker(responses: Vec<FakePick>) -> Arc<FakeDirectoryPicker> {
        let picker = Arc::new(FakeDirectoryPicker::new(FakePick::Cancel));
        for response in responses {
            picker.push(response);
        }
        picker
    }

    fn disabled_assembly(
        clock: Arc<dyn Clock>,
        remote: Option<Arc<dyn TransferRemote>>,
    ) -> TransferAssembly {
        TransferAssembly {
            remote,
            store: None,
            ledger: None,
            fs: Arc::new(DisabledFs),
            clock,
            picker: picker(vec![]),
            default_directory: None,
        }
    }

    #[cfg(windows)]
    #[derive(Default)]
    struct RecordingRevealer(Mutex<Vec<std::path::PathBuf>>);

    #[cfg(windows)]
    impl mypikpak_desktop::platform::transfer_fs::Revealer for RecordingRevealer {
        fn reveal(
            &self,
            path: &std::path::Path,
        ) -> Result<
            mypikpak_core::transfers::ports::RevealOutcome,
            mypikpak_domain::error::DomainError,
        > {
            self.0.lock().unwrap().push(path.to_owned());
            Ok(mypikpak_core::transfers::ports::RevealOutcome::Revealed)
        }
    }

    #[cfg(windows)]
    fn transfer_app_in(
        dir: &std::path::Path,
        scenario: TransferScenario,
        enabled: bool,
        picker: Arc<FakeDirectoryPicker>,
    ) -> (tauri::App<MockRuntime>, Frames, Arc<FakeTransfer>) {
        transfer_app_in_with_revealer(
            dir,
            scenario,
            enabled,
            picker,
            Arc::new(RecordingRevealer::default()),
        )
    }

    #[cfg(windows)]
    fn transfer_app_in_with_revealer(
        dir: &std::path::Path,
        scenario: TransferScenario,
        enabled: bool,
        picker: Arc<FakeDirectoryPicker>,
        revealer: Arc<dyn mypikpak_desktop::platform::transfer_fs::Revealer>,
    ) -> (tauri::App<MockRuntime>, Frames, Arc<FakeTransfer>) {
        use mypikpak_desktop::platform::transfer_fs::WindowsTransferFs;
        use mypikpak_storage_sqlite::SqliteTransferStore;
        let clock: Arc<dyn Clock> = Arc::new(MonotonicClock::new());
        let fake = Arc::new(FakeTransfer::new(scenario, clock.clone()));
        let store = SqliteTransferStore::open(&dir.join("mypikpak.sqlite3")).unwrap();
        let downloads = dir.join("downloads");
        std::fs::create_dir_all(&downloads).unwrap();
        let (send, frames) = mpsc::unbounded_channel();
        let app = mock_builder()
            .manage(
                AppState::with_transfers(
                    "transfer-ipc-test".into(),
                    Some(Arc::new(FakeAuth::default())),
                    Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
                    true,
                    None,
                    TransferAssembly {
                        remote: enabled.then(|| fake.clone() as Arc<dyn TransferRemote>),
                        store: Some(Arc::new(store)),
                        ledger: None,
                        fs: Arc::new(WindowsTransferFs::new(dir.join("staging"), revealer)),
                        clock,
                        picker,
                        default_directory: Some((downloads, "下载".into())),
                    },
                )
                .unwrap(),
            )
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
            fake,
        )
    }

    async fn session_id(window: &Window) -> Value {
        invoke(window, "session_get", json!({})).await.unwrap()["sessionId"].clone()
    }

    async fn snapshot(window: &Window, sid: &Value) -> Value {
        invoke(
            window,
            "transfer_get_snapshot",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap()
    }

    async fn wait_task(window: &Window, sid: &Value, id: &str, state: &str) -> Value {
        loop {
            let current = snapshot(window, sid).await;
            if let Some(task) = current["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|task| task["transferId"] == id)
                && task["state"] == state
            {
                return task.clone();
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    }

    async fn wait_all_completed(window: &Window, sid: &Value) -> Value {
        loop {
            let current = snapshot(window, sid).await;
            let tasks = current["tasks"].as_array().unwrap();
            if !tasks.is_empty() && tasks.iter().all(|task| task["state"] == "completed") {
                return current;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    }

    async fn default_grant(window: &Window, sid: &Value) -> String {
        let picked = invoke(
            window,
            "transfer_pick_directory",
            json!({"input":{"expectedSessionId":sid,"pick":false}}),
        )
        .await
        .unwrap();
        picked["destination"]["destinationGrant"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn enqueue(
        window: &Window,
        sid: &Value,
        request_id: &str,
        entries: &[&str],
        grant: &str,
    ) -> Result<Value, Value> {
        invoke(
            window,
            "transfer_enqueue_download",
            json!({"input":{
                "entryIds": entries,
                "destinationGrant": grant,
                "expectedSessionId": sid,
                "requestId": request_id,
            }}),
        )
        .await
    }

    fn drain(frames: &mut Frames, callback: u32) -> Vec<Value> {
        let mut drained = Vec::new();
        while let Ok((_, id, _, value)) = frames.try_recv() {
            if id == callback {
                drained.push(value);
            }
        }
        drained
    }

    fn assert_no_local_path(value: &Value, dir: &std::path::Path) {
        let text = value.to_string();
        let raw = dir.to_string_lossy();
        assert!(!text.contains(raw.as_ref()), "{text}");
        assert!(!text.contains(&raw.replace('\\', "\\\\")), "{text}");
    }

    #[test]
    fn destination_grants_expire_and_bind_window_and_session() {
        let clock = Arc::new(StepClock(AtomicU64::new(1_000)));
        let registry = DestinationRegistry::new(clock.clone());
        let grant = registry.issue(
            "workspace",
            "s1",
            std::path::PathBuf::from("C:\\Users\\tester\\Downloads"),
            "下载".into(),
        );
        assert!(!grant.contains("Downloads") && !grant.contains("C:"));
        assert_eq!(
            registry.resolve(&grant, "workspace", "s1").unwrap().label,
            "下载"
        );
        for (window, session) in [("login", "s1"), ("workspace", "s2")] {
            assert_eq!(
                registry.resolve(&grant, window, session).err(),
                Some(DomainError::DestinationUnavailable)
            );
        }
        assert!(registry.resolve("forged", "workspace", "s1").is_err());
        clock
            .0
            .store(1_000 + DESTINATION_GRANT_TTL_MS, Ordering::Relaxed);
        assert!(registry.resolve(&grant, "workspace", "s1").is_err());
    }

    #[test]
    fn missing_store_maps_storage_failed_before_any_provider_call() {
        scenario(async {
            let clock: Arc<dyn Clock> = Arc::new(MonotonicClock::new());
            let fake = Arc::new(FakeTransfer::new(TransferScenario::Normal, clock.clone()));
            let app = mock_builder()
                .manage(
                    AppState::with_transfers(
                        "transfer-storage-test".into(),
                        Some(Arc::new(FakeAuth::default())),
                        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
                        true,
                        None,
                        disabled_assembly(clock, Some(fake.clone())),
                    )
                    .unwrap(),
                )
                .invoke_handler(export::builder().invoke_handler())
                .build(tauri::generate_context!())
                .unwrap();
            let workspace = window(&app, "workspace");
            let sid = session_id(&workspace).await;
            let grant = app.state::<AppState>().issue_destination(
                "workspace",
                sid.as_str().unwrap(),
                std::path::PathBuf::from("C:\\unused"),
                "下载".into(),
            );
            assert_eq!(
                enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &grant)
                    .await
                    .unwrap_err(),
                json!({
                    "code":"storage_failed","messageKey":"transfer.storage_failed",
                    "retry":"manual","operationId":"transfer.enqueue_download"
                })
            );
            assert_eq!(
                invoke(
                    &workspace,
                    "transfer_get_snapshot",
                    json!({"input":{"expectedSessionId":sid}})
                )
                .await
                .unwrap_err()["code"],
                "storage_failed"
            );
            assert_eq!(fake.calls(), 0);
        });
    }

    #[test]
    #[cfg(windows)]
    fn transfer_commands_require_workspace_and_current_session() {
        scenario(async {
            let temp = tempfile::tempdir().unwrap();
            let (app, _frames, fake) =
                transfer_app_in(temp.path(), TransferScenario::Normal, true, picker(vec![]));
            let login = window(&app, "login");
            let workspace = window(&app, "workspace");
            let viewer = window(&app, "viewer");
            let sid = session_id(&workspace).await;
            let control = json!({"input":{"transferIds":["t"],"expectedSessionId":sid}});
            let bodies = [
                (
                    "transfer_pick_directory",
                    json!({"input":{"expectedSessionId":sid,"pick":false}}),
                ),
                (
                    "transfer_enqueue_download",
                    json!({"input":{"entryIds":["fixture-doc-1"],"destinationGrant":"g","expectedSessionId":sid,"requestId":"r"}}),
                ),
                (
                    "transfer_get_snapshot",
                    json!({"input":{"expectedSessionId":sid}}),
                ),
                (
                    "transfer_subscribe",
                    json!({"input":{"expectedSessionId":sid},"onEvent":channel(80)}),
                ),
                ("transfer_pause", control.clone()),
                ("transfer_resume", control.clone()),
                ("transfer_retry", control.clone()),
                ("transfer_cancel", control.clone()),
                (
                    "transfer_remove",
                    json!({"input":{"transferIds":["t"],"deleteLocalFiles":false,"expectedSessionId":sid}}),
                ),
                (
                    "transfer_reveal",
                    json!({"input":{"transferId":"t","expectedSessionId":sid}}),
                ),
            ];
            for origin in [&login, &viewer] {
                for (command, body) in &bodies {
                    acl_denied(
                        command,
                        invoke(origin, command, body.clone()).await.unwrap_err(),
                    );
                }
            }
            let dto = serde_json::from_value(json!({"expectedSessionId":sid})).unwrap();
            assert_eq!(
                mypikpak_desktop::commands::transfers::transfer_get_snapshot(
                    viewer.clone(),
                    app.state(),
                    dto
                )
                .await
                .err()
                .unwrap()
                .code,
                "permission_denied"
            );
            let dto = serde_json::from_value(bodies[1].1["input"].clone()).unwrap();
            assert_eq!(
                mypikpak_desktop::commands::transfers::transfer_enqueue_download(
                    login.clone(),
                    app.state(),
                    dto
                )
                .await
                .err()
                .unwrap()
                .code,
                "permission_denied"
            );
            assert_eq!(
                invoke(
                    &workspace,
                    "transfer_get_snapshot",
                    json!({"input":{"expectedSessionId":"not-committed"}})
                )
                .await
                .unwrap_err()["code"],
                "session_changed"
            );
            assert_eq!(
                invoke(
                    &workspace,
                    "transfer_get_snapshot",
                    json!({"input":{"expectedSessionId":"  "}})
                )
                .await
                .unwrap_err()["code"],
                "invalid_input"
            );
            for input in [
                json!({"entryIds":["fixture-doc-1"],"destinationGrant":"g","expectedSessionId":sid,"requestId":"r","unknown":true}),
                json!({"entryIds":["fixture-doc-1"],"destinationGrant":"g","expectedSessionId":sid}),
                json!({"entryIds":"fixture-doc-1","destinationGrant":"g","expectedSessionId":sid,"requestId":"r"}),
            ] {
                let rejected = invoke(
                    &workspace,
                    "transfer_enqueue_download",
                    json!({"input":input}),
                )
                .await
                .unwrap_err();
                assert!(
                    rejected.as_str().unwrap().starts_with(
                        "invalid args `input` for command `transfer_enqueue_download`:"
                    ),
                    "{rejected}"
                );
            }
            assert_eq!(fake.calls(), 0);
        });
    }

    #[test]
    #[cfg(windows)]
    fn picker_cancel_and_grant_binding_never_leak_paths() {
        scenario(async {
            let temp = tempfile::tempdir().unwrap();
            let custom = temp.path().join("自定义目录");
            std::fs::create_dir_all(&custom).unwrap();
            let (app, _frames, fake) = transfer_app_in(
                temp.path(),
                TransferScenario::Normal,
                true,
                picker(vec![FakePick::Cancel, FakePick::Path(custom.clone())]),
            );
            let workspace = window(&app, "workspace");
            let sid = session_id(&workspace).await;
            let cancelled = invoke(
                &workspace,
                "transfer_pick_directory",
                json!({"input":{"expectedSessionId":sid,"pick":true}}),
            )
            .await
            .unwrap();
            assert_eq!(cancelled, json!({"cancelled":true}));
            assert_eq!(
                enqueue(&workspace, &sid, "req-forged", &["fixture-doc-1"], "forged")
                    .await
                    .unwrap_err(),
                json!({
                    "code":"destination_unavailable","messageKey":"transfer.destination_unavailable",
                    "retry":"manual","operationId":"transfer.enqueue_download"
                })
            );
            let picked = invoke(
                &workspace,
                "transfer_pick_directory",
                json!({"input":{"expectedSessionId":sid,"pick":false}}),
            )
            .await
            .unwrap();
            assert_eq!(picked["cancelled"], false);
            assert_eq!(picked["destination"]["destinationLabel"], "下载");
            assert_no_local_path(&picked, temp.path());
            let grant = picked["destination"]["destinationGrant"].as_str().unwrap();
            assert_eq!(
                enqueue(
                    &workspace,
                    &json!("other-session"),
                    "req-1",
                    &["fixture-doc-1"],
                    grant
                )
                .await
                .unwrap_err()["code"],
                "destination_unavailable"
            );
            assert!(
                app.state::<AppState>()
                    .resolve_destination(grant, "login", sid.as_str().unwrap())
                    .is_err()
            );
            let picked_custom = invoke(
                &workspace,
                "transfer_pick_directory",
                json!({"input":{"expectedSessionId":sid,"pick":true}}),
            )
            .await
            .unwrap();
            assert_eq!(
                picked_custom["destination"]["destinationLabel"],
                "自定义目录"
            );
            assert_no_local_path(&picked_custom, temp.path());
            assert_eq!(fake.calls(), 0);
        });
    }

    #[test]
    #[cfg(windows)]
    fn enqueue_replay_channel_frames_and_file_lifecycle() {
        scenario(async {
            let temp = tempfile::tempdir().unwrap();
            let revealer = Arc::new(RecordingRevealer::default());
            let (app, mut frames, fake) = transfer_app_in_with_revealer(
                temp.path(),
                TransferScenario::Normal,
                true,
                picker(vec![]),
                revealer.clone(),
            );
            let workspace = window(&app, "workspace");
            let sid = session_id(&workspace).await;
            invoke(
                &workspace,
                "transfer_subscribe",
                json!({"input":{"expectedSessionId":sid},"onEvent":channel(81)}),
            )
            .await
            .unwrap();
            let (label, index, first) = frame(&mut frames, 81).await;
            assert_eq!((label.as_str(), index), ("workspace", 0));
            assert_eq!(first["kind"], "snapshot");
            assert_eq!(first["sessionId"], sid);
            assert_eq!(first["tasks"], json!([]));
            assert_eq!(
                first["revision"],
                snapshot(&workspace, &sid).await["revision"]
            );
            let grant = default_grant(&workspace, &sid).await;
            let accepted = enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &grant)
                .await
                .unwrap();
            let ids = accepted["acceptedTransferIds"].as_array().unwrap().clone();
            assert_eq!(ids.len(), 1);
            let id = ids[0].as_str().unwrap().to_owned();
            assert_eq!(accepted["partialFailures"], json!([]));
            assert_eq!(accepted["snapshot"]["tasks"].as_array().unwrap().len(), 1);
            let task = &accepted["snapshot"]["tasks"][0];
            assert_eq!(task["name"], "拍摄清单.pdf");
            assert_eq!(task["category"], "doc");
            assert_eq!(task["totalBytes"], 100_000);
            assert_eq!(task["destinationLabel"], "下载");
            assert!(task["state"] == "queued" || task["state"] == "running");
            assert_no_local_path(&accepted, temp.path());
            assert!(!accepted.to_string().contains("fake-token"));
            let completed = wait_task(&workspace, &sid, &id, "completed").await;
            let calls_before_replay = fake.calls();
            let replayed = enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &grant)
                .await
                .unwrap();
            assert_eq!(replayed["acceptedTransferIds"], json!(ids));
            assert_eq!(replayed["snapshot"]["tasks"].as_array().unwrap().len(), 1);
            assert_eq!(fake.calls(), calls_before_replay);
            let other = temp.path().join("别处");
            std::fs::create_dir_all(&other).unwrap();
            let other_grant = app.state::<AppState>().issue_destination(
                "workspace",
                sid.as_str().unwrap(),
                other,
                "别处".into(),
            );
            assert_eq!(
                enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &other_grant)
                    .await
                    .unwrap_err(),
                json!({
                    "code":"request_conflict","messageKey":"ipc.request_conflict",
                    "retry":"none","operationId":"transfer.enqueue_download"
                })
            );
            assert_eq!(completed["transferredBytes"], 100_000);
            assert_eq!(completed["canDeleteLocalFile"], true);
            assert!(completed["completedAt"].as_str().unwrap().ends_with('Z'));
            assert!(completed.get("error").is_none());
            let file = temp.path().join("downloads").join("拍摄清单.pdf");
            assert_eq!(std::fs::metadata(&file).unwrap().len(), 100_000);
            let mut events = drain(&mut frames, 81);
            let saw_completed = |events: &[Value]| {
                events.iter().any(|event| {
                    event["kind"] == "delta"
                        && event["update"]["type"] == "task"
                        && event["update"]["task"]["transferId"] == id.as_str()
                        && event["update"]["task"]["state"] == "completed"
                })
            };
            for _ in 0..100 {
                if saw_completed(&events) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
                events.extend(drain(&mut frames, 81));
            }
            let mut last_revision = first["revision"].as_u64().unwrap();
            for event in &events {
                assert_eq!(event["sessionId"], sid);
                if event["kind"] == "delta" {
                    let revision = event["revision"].as_u64().unwrap();
                    assert!(revision > last_revision, "{event}");
                    last_revision = revision;
                }
            }
            assert!(saw_completed(&events), "{events:?}");
            assert_eq!(
                invoke(
                    &workspace,
                    "transfer_reveal",
                    json!({"input":{"transferId":id,"expectedSessionId":sid}})
                )
                .await
                .unwrap(),
                json!({"status":"revealed","targetName":"拍摄清单.pdf"})
            );
            assert_eq!(
                *revealer.0.lock().unwrap(),
                vec![file.clone()],
                "the test revealer must see only the completed file"
            );
            std::fs::remove_file(&file).unwrap();
            assert_eq!(
                invoke(
                    &workspace,
                    "transfer_reveal",
                    json!({"input":{"transferId":id,"expectedSessionId":sid}})
                )
                .await
                .unwrap(),
                json!({"status":"missing_or_replaced","targetName":"拍摄清单.pdf"})
            );
            let removed = invoke(
                &workspace,
                "transfer_remove",
                json!({"input":{"transferIds":[id],"deleteLocalFiles":true,"expectedSessionId":sid}}),
            )
            .await
            .unwrap();
            assert_eq!(removed["snapshot"]["tasks"], json!([]));
            assert_eq!(removed["missingLocalFileNames"], json!(["拍摄清单.pdf"]));
            assert_eq!(removed["failedFileDeletes"], json!([]));
            assert!(!file.exists());
            invoke(
                &workspace,
                "transfer_remove",
                json!({"input":{"transferIds":[id],"deleteLocalFiles":false,"expectedSessionId":sid}}),
            )
            .await
            .unwrap();
            assert_eq!(
                invoke(
                    &workspace,
                    "transfer_reveal",
                    json!({"input":{"transferId":id,"expectedSessionId":sid}})
                )
                .await
                .unwrap_err()["code"],
                "transfer_not_found"
            );
            assert_eq!(fake.resolve_calls(), 2);
        });
    }

    #[test]
    #[cfg(windows)]
    fn subscriber_lag_emits_resync_required() {
        scenario(async {
            let temp = tempfile::tempdir().unwrap();
            let (app, _frames, _fake) =
                transfer_app_in(temp.path(), TransferScenario::Slow, true, picker(vec![]));
            let workspace = window(&app, "workspace");
            let sid = session_id(&workspace).await;
            let state = app.state::<AppState>();
            let mut events = state
                .transfer
                .subscribe(sid.as_str().unwrap())
                .await
                .unwrap();
            let grant = default_grant(&workspace, &sid).await;
            let mut ids = Vec::new();
            for request in 0..12 {
                let accepted = enqueue(
                    &workspace,
                    &sid,
                    &format!("req-bulk-{request}"),
                    &["fixture-video-2"],
                    &grant,
                )
                .await
                .unwrap();
                ids.extend(
                    accepted["acceptedTransferIds"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|id| id.as_str().unwrap().to_owned()),
                );
            }
            assert_eq!(ids.len(), 12);
            for _ in 0..16 {
                state
                    .transfer
                    .control(
                        sid.as_str().unwrap(),
                        ControlAction::Pause,
                        ids.iter().cloned().map(TransferId).collect(),
                    )
                    .await
                    .unwrap();
                tokio::time::sleep(Duration::from_millis(300)).await;
                state
                    .transfer
                    .control(
                        sid.as_str().unwrap(),
                        ControlAction::Resume,
                        ids.iter().cloned().map(TransferId).collect(),
                    )
                    .await
                    .unwrap();
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
            // The never-drained subscriber is now full with resync_pending set;
            // free slots, then one more emit must deliver ResyncRequired first.
            for _ in 0..10 {
                events.try_recv().expect("buffered events before overflow");
            }
            state
                .transfer
                .control(
                    sid.as_str().unwrap(),
                    ControlAction::Pause,
                    ids.iter().cloned().map(TransferId).collect(),
                )
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            state
                .transfer
                .control(
                    sid.as_str().unwrap(),
                    ControlAction::Resume,
                    ids.iter().cloned().map(TransferId).collect(),
                )
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            let mut resync = None;
            let mut last_delta_revision = 0u64;
            while let Ok(event) = events.try_recv() {
                match &event {
                    TransferEvent::Delta { revision, .. } => {
                        assert!(*revision > last_delta_revision);
                        last_delta_revision = *revision;
                    }
                    TransferEvent::ResyncRequired { revision, .. } => {
                        assert!(*revision >= last_delta_revision);
                        resync = Some(event.clone());
                    }
                    TransferEvent::Snapshot(_) => {}
                }
            }
            let resync = resync.expect("subscriber lag must emit resync_required");
            let dto = TransferEventDto::try_from(resync).unwrap();
            let value = serde_json::to_value(dto).unwrap();
            assert_eq!(value["kind"], "resync_required");
            assert_eq!(value["sessionId"], sid);
            state
                .transfer
                .control(
                    sid.as_str().unwrap(),
                    ControlAction::Cancel,
                    ids.iter().cloned().map(TransferId).collect(),
                )
                .await
                .unwrap();
        });
    }

    #[test]
    #[cfg(windows)]
    fn transfer_errors_use_operation_context_and_retry_recovers() {
        scenario(async {
            let temp = tempfile::tempdir().unwrap();
            let (app, _frames, fake) = transfer_app_in(
                temp.path(),
                TransferScenario::MidStreamFailOnce,
                true,
                picker(vec![]),
            );
            let workspace = window(&app, "workspace");
            let sid = session_id(&workspace).await;
            let grant = default_grant(&workspace, &sid).await;
            let accepted = enqueue(&workspace, &sid, "req-1", &["fixture-archive-1"], &grant)
                .await
                .unwrap();
            let id = accepted["acceptedTransferIds"][0]
                .as_str()
                .unwrap()
                .to_owned();
            let failed = wait_task(&workspace, &sid, &id, "failed").await;
            assert_eq!(failed["transferredBytes"], 131_072);
            assert_eq!(
                failed["error"],
                json!({
                    "code":"network_failed","messageKey":"transfer.source_failed",
                    "retry":"manual","operationId":"transfer.task"
                })
            );
            invoke(
                &workspace,
                "transfer_retry",
                json!({"input":{"transferIds":[id],"expectedSessionId":sid}}),
            )
            .await
            .unwrap();
            wait_task(&workspace, &sid, &id, "completed").await;
            assert_eq!(
                std::fs::metadata(temp.path().join("downloads").join("配乐参考.zip"))
                    .unwrap()
                    .len(),
                524_288
            );
            let missing = enqueue(&workspace, &sid, "req-missing", &["missing-entry"], &grant)
                .await
                .unwrap();
            assert_eq!(missing["acceptedTransferIds"], json!([]));
            assert_eq!(
                missing["partialFailures"],
                json!([{"entryId":"missing-entry","name":"missing-entry","code":"drive_not_found"}])
            );
            // admission + first attempt + retry attempt + missing-entry admission
            assert_eq!(fake.resolve_calls(), 4);
        });
    }

    #[test]
    #[cfg(windows)]
    fn folder_partial_failure_and_link_expiry_refresh_once() {
        scenario(async {
            let temp = tempfile::tempdir().unwrap();
            let (app, _frames, fake) = transfer_app_in(
                temp.path(),
                TransferScenario::FolderPartial,
                true,
                picker(vec![]),
            );
            let workspace = window(&app, "workspace");
            let sid = session_id(&workspace).await;
            let grant = default_grant(&workspace, &sid).await;
            let accepted = enqueue(
                &workspace,
                &sid,
                "req-folder",
                &["fixture-folder-travel", "fixture-doc-1"],
                &grant,
            )
            .await
            .unwrap();
            assert_eq!(accepted["acceptedTransferIds"].as_array().unwrap().len(), 1);
            let failures = accepted["partialFailures"].as_array().unwrap();
            assert_eq!(failures.len(), 1);
            assert_eq!(failures[0]["entryId"], "fixture-folder-travel");
            assert_eq!(failures[0]["name"], "旅行照片");
            assert_eq!(failures[0]["code"], "network_failed");
            wait_all_completed(&workspace, &sid).await;
            let calls_before_replay = fake.calls();
            let replayed = enqueue(
                &workspace,
                &sid,
                "req-folder",
                &["fixture-folder-travel", "fixture-doc-1"],
                &grant,
            )
            .await
            .unwrap();
            assert_eq!(
                replayed["acceptedTransferIds"],
                accepted["acceptedTransferIds"]
            );
            // RequestItem persists no display name; replay falls back to the entry id.
            assert_eq!(replayed["partialFailures"].as_array().unwrap().len(), 1);
            assert_eq!(
                replayed["partialFailures"][0]["entryId"],
                "fixture-folder-travel"
            );
            assert_eq!(replayed["partialFailures"][0]["code"], "network_failed");
            assert_eq!(fake.calls(), calls_before_replay);

            let expired_temp = tempfile::tempdir().unwrap();
            let (expired_app, _frames, expired_fake) = transfer_app_in(
                expired_temp.path(),
                TransferScenario::LinkExpiredOnce,
                true,
                picker(vec![]),
            );
            let expired_workspace = window(&expired_app, "workspace");
            let expired_sid = session_id(&expired_workspace).await;
            let expired_grant = default_grant(&expired_workspace, &expired_sid).await;
            let accepted = enqueue(
                &expired_workspace,
                &expired_sid,
                "req-expire",
                &["fixture-image-1"],
                &expired_grant,
            )
            .await
            .unwrap();
            let id = accepted["acceptedTransferIds"][0].as_str().unwrap();
            wait_task(&expired_workspace, &expired_sid, id, "completed").await;
            // admission resolve + worker resolve + one refresh after expiry
            assert_eq!(expired_fake.resolve_calls(), 3);
            assert_eq!(expired_fake.open_calls(), 2);
        });
    }

    #[test]
    #[cfg(windows)]
    fn rebuilt_service_replays_from_store_and_capability_off_keeps_local_queue() {
        scenario(async {
            let temp = tempfile::tempdir().unwrap();
            let (first, _frames, _fake) =
                transfer_app_in(temp.path(), TransferScenario::Normal, true, picker(vec![]));
            let workspace = window(&first, "workspace");
            let sid = session_id(&workspace).await;
            let grant = default_grant(&workspace, &sid).await;
            let accepted = enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &grant)
                .await
                .unwrap();
            let ids = accepted["acceptedTransferIds"].clone();
            let id = ids[0].as_str().unwrap().to_owned();
            wait_task(&workspace, &sid, &id, "completed").await;
            drop(first);

            let (second, _frames, second_fake) =
                transfer_app_in(temp.path(), TransferScenario::Normal, true, picker(vec![]));
            let workspace = window(&second, "workspace");
            let sid = session_id(&workspace).await;
            let grant = default_grant(&workspace, &sid).await;
            let replayed = enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &grant)
                .await
                .unwrap();
            assert_eq!(replayed["acceptedTransferIds"], ids);
            assert_eq!(replayed["snapshot"]["tasks"].as_array().unwrap().len(), 1);
            assert_eq!(replayed["snapshot"]["tasks"][0]["state"], "completed");
            assert_eq!(second_fake.calls(), 0);
            drop(second);

            let (third, _frames, third_fake) =
                transfer_app_in(temp.path(), TransferScenario::Normal, false, picker(vec![]));
            let workspace = window(&third, "workspace");
            let sid = session_id(&workspace).await;
            let restored = snapshot(&workspace, &sid).await;
            assert_eq!(restored["tasks"].as_array().unwrap().len(), 1);
            assert_eq!(restored["tasks"][0]["state"], "completed");
            let grant = default_grant(&workspace, &sid).await;
            assert_eq!(
                enqueue(&workspace, &sid, "req-new", &["fixture-video-1"], &grant)
                    .await
                    .unwrap_err(),
                json!({
                    "code":"unsupported_capability","messageKey":"ipc.unsupported_capability",
                    "retry":"none","operationId":"transfer.enqueue_download"
                })
            );
            assert_eq!(
                invoke(
                    &workspace,
                    "transfer_retry",
                    json!({"input":{"transferIds":[id],"expectedSessionId":sid}})
                )
                .await
                .unwrap_err()["code"],
                "unsupported_capability"
            );
            assert_eq!(
                snapshot(&workspace, &sid).await["tasks"][0]["state"],
                "completed"
            );
            assert_eq!(third_fake.calls(), 0);
            invoke(
                &workspace,
                "transfer_remove",
                json!({"input":{"transferIds":[id],"deleteLocalFiles":false,"expectedSessionId":sid}}),
            )
            .await
            .unwrap();
            assert_eq!(snapshot(&workspace, &sid).await["tasks"], json!([]));
        });
    }
}

mod cloud_archive {
    use std::path::Path;

    use mypikpak_core::{
        cloud::ports::{ArchiveRemote, CloudRemote},
        ledger::{
            IssueOutcome, OperationKind, Submission, SubmissionStatus, ports::SubmissionLedgerStore,
        },
    };
    use mypikpak_desktop::{
        platform::{
            clock::MonotonicClock,
            pickers::{FakeDirectoryPicker, FakePick},
            transfer_fs::DisabledFs,
        },
        wiring::TransferAssembly,
    };
    use mypikpak_domain::{
        cloud::{TarTaskSnapshot, TarTaskState},
        transfers::OperationId,
    };
    use mypikpak_provider_fake::{
        cloud::{ArchiveScenario, CloudScenario, FakeArchive, FakeCloud},
        drive::{DriveScenario, FakeDrive},
    };
    use mypikpak_storage_sqlite::SqliteTransferStore;

    use super::*;

    fn app_in(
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

    fn restarted_desktop_app(data_dir: &Path, cloud: Arc<FakeCloud>) -> tauri::App<MockRuntime> {
        let store =
            Arc::new(SqliteTransferStore::open(&data_dir.join("mypikpak.sqlite3")).unwrap());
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
        )
        .unwrap();
        mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap()
    }

    async fn session(workspace: &Window) -> Value {
        invoke(workspace, "session_get", json!({})).await.unwrap()["sessionId"].clone()
    }

    fn command_bodies(sid: &Value) -> Vec<(&'static str, Value)> {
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
                json!({"input": {"expectedSessionId": sid, "taskId": "fixture-cloud-1"}}),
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

    #[test]
    fn cloud_archive_commands_gate_on_window_capability_and_session() {
        scenario(async {
            let enabled_dir = tempfile::tempdir().unwrap();
            let (app, _frames, cloud, archive) = app_in(
                enabled_dir.path(),
                Some(CloudScenario::Normal),
                Some(ArchiveScenario::ZipPlain),
            );
            let workspace = window(&app, "workspace");
            let login = window(&app, "login");
            let third = window(&app, "third");
            let sid = session(&workspace).await;
            for (command, body) in command_bodies(&sid) {
                for denied in [&login, &third] {
                    acl_denied(
                        command,
                        invoke(denied, command, body.clone()).await.unwrap_err(),
                    );
                }
                let mut stale = body;
                stale["input"]["expectedSessionId"] = json!("stale-session");
                assert_eq!(
                    invoke(&workspace, command, stale).await.unwrap_err()["code"],
                    "session_changed",
                    "{command}"
                );
            }
            let direct = mypikpak_desktop::commands::cloud::cloud_list_tasks(
                login,
                app.state(),
                mypikpak_desktop::ipc::dto::CloudListInput {
                    expected_session_id: sid.as_str().unwrap().to_owned(),
                    cursor: None,
                },
            )
            .await
            .err()
            .expect("login window is denied at the Rust entry");
            assert_eq!(
                serde_json::to_value(direct).unwrap()["code"],
                "permission_denied"
            );
            assert_eq!(cloud.counters(), (0, 0, 0, 0, 0));
            assert_eq!(archive.counters(), (0, 0, 0));

            let disabled_dir = tempfile::tempdir().unwrap();
            let (disabled, _frames, disabled_cloud, disabled_archive) =
                app_in(disabled_dir.path(), None, None);
            let disabled_window = window(&disabled, "workspace");
            let disabled_sid = session(&disabled_window).await;
            for (command, mut body) in command_bodies(&disabled_sid) {
                body["input"]["expectedSessionId"] = disabled_sid.clone();
                assert_eq!(
                    invoke(&disabled_window, command, body).await.unwrap_err()["code"],
                    "unsupported_capability",
                    "{command}"
                );
            }
            assert_eq!(disabled_cloud.counters(), (0, 0, 0, 0, 0));
            assert_eq!(disabled_archive.counters(), (0, 0, 0));
        });
    }

    #[test]
    fn cloud_precheck_create_replay_reconcile_list_and_remove() {
        scenario(async {
            let sandbox = tempfile::tempdir().unwrap();
            let (app, _frames, cloud, _archive) =
                app_in(sandbox.path(), Some(CloudScenario::Normal), None);
            let workspace = window(&app, "workspace");
            let sid = session(&workspace).await;

            let checks = invoke(
                &workspace,
                "cloud_precheck_links",
                json!({"input": {"expectedSessionId": sid, "lines": [
                    {"index": 0, "text": "https://example.com/file.bin"},
                    {"index": 1, "text": "magnet:?xt=urn:btih:secret-token"},
                    {"index": 2, "text": "not a link"}
                ]}}),
            )
            .await
            .unwrap();
            let statuses: Vec<_> = checks
                .as_array()
                .unwrap()
                .iter()
                .map(|check| check["status"].clone())
                .collect();
            assert_eq!(
                statuses,
                [
                    json!("valid_url"),
                    json!("valid_magnet"),
                    json!("invalid_format")
                ]
            );
            assert_eq!(checks[0]["displayHint"], "example.com");
            assert_eq!(checks[1]["displayHint"], "磁力链接");
            let text = checks.to_string();
            assert!(!text.contains("file.bin"));
            assert!(!text.contains("secret-token"));
            assert!(!text.contains("magnet:?"));

            let create = json!({"input": {"expectedSessionId": sid, "requestId": "req-cloud",
            "targetFolderId": null, "lines": [
                {"index": 0, "kind": "url",
                 "text": "https://example.com/file.bin", "operationId": "op-url"},
                {"index": 1, "kind": "magnet",
                 "text": "magnet:?xt=urn:btih:secret-token", "operationId": "op-magnet"}
            ]}});
            let admissions = invoke(&workspace, "cloud_create_tasks", create.clone())
                .await
                .unwrap();
            let admitted = admissions.as_array().unwrap();
            assert_eq!(admitted.len(), 2);
            assert_eq!(admitted[0]["index"], 0);
            assert_eq!(admitted[0]["operationId"], "op-url");
            assert_eq!(admitted[0]["outcome"], "confirmed");
            assert_eq!(admitted[0]["taskId"], "cloud-task-1");
            assert_eq!(admitted[1]["index"], 1);
            assert_eq!(admitted[1]["outcome"], "confirmed");
            assert_eq!(admitted[1]["taskId"], "cloud-task-2");
            let text = admissions.to_string();
            assert!(!text.contains("example.com"));
            assert!(!text.contains("urn:btih"));
            assert!(!text.contains("secret-token"));
            assert_eq!(cloud.counters().0, 2);

            let replayed = invoke(&workspace, "cloud_create_tasks", create.clone())
                .await
                .unwrap();
            assert_eq!(replayed, admissions);
            assert_eq!(cloud.counters().0, 2);
            let mut conflicting = create;
            conflicting["input"]["lines"][0]["text"] = json!("https://example.com/other.bin");
            assert_eq!(
                invoke(&workspace, "cloud_create_tasks", conflicting)
                    .await
                    .unwrap_err()["code"],
                "request_conflict"
            );
            assert_eq!(cloud.counters().0, 2);

            let reconciled = invoke(
                &workspace,
                "cloud_reconcile_submission",
                json!({"input": {"expectedSessionId": sid, "operationId": "op-url"}}),
            )
            .await
            .unwrap();
            assert_eq!(reconciled["outcome"], "confirmed");
            assert_eq!(reconciled["taskId"], "cloud-task-1");
            assert_eq!(cloud.counters().3, 0);

            let first = invoke(
                &workspace,
                "cloud_list_tasks",
                json!({"input": {"expectedSessionId": sid}}),
            )
            .await
            .unwrap();
            assert_eq!(first["tasks"].as_array().unwrap().len(), 3);
            assert_eq!(first["pending"], json!([]));
            let cursor = first["nextCursor"].as_str().unwrap().to_owned();
            let second = invoke(
                &workspace,
                "cloud_list_tasks",
                json!({"input": {"expectedSessionId": sid, "cursor": cursor}}),
            )
            .await
            .unwrap();
            assert_eq!(second["tasks"].as_array().unwrap().len(), 3);
            assert!(second["nextCursor"].is_null());
            let listing = first.to_string() + &second.to_string();
            assert!(!listing.contains("example.com") && !listing.contains("http"));

            let removed = invoke(
                &workspace,
                "cloud_remove_task",
                json!({"input": {"expectedSessionId": sid, "taskId": "cloud-task-1"}}),
            )
            .await
            .unwrap();
            assert_eq!(removed, json!({"removed": true}));
            assert_eq!(cloud.counters().4, 1);
            let after = invoke(
                &workspace,
                "cloud_list_tasks",
                json!({"input": {"expectedSessionId": sid}}),
            )
            .await
            .unwrap();
            let ids: Vec<_> = after["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|task| task["taskId"].clone())
                .collect();
            assert!(!ids.contains(&json!("cloud-task-1")));
        });
    }

    #[test]
    fn cloud_lost_receipt_stays_unknown_until_reconcile() {
        scenario(async {
            let sandbox = tempfile::tempdir().unwrap();
            let (app, _frames, cloud, _archive) =
                app_in(sandbox.path(), Some(CloudScenario::CreateLostReceipt), None);
            let workspace = window(&app, "workspace");
            let sid = session(&workspace).await;
            let admission = invoke(
                &workspace,
                "cloud_create_tasks",
                json!({"input": {"expectedSessionId": sid, "requestId": "req-lost",
                "targetFolderId": null, "lines": [
                    {"index": 0, "kind": "url",
                     "text": "https://example.com/lost.bin", "operationId": "op-lost"}
                ]}}),
            )
            .await
            .unwrap();
            assert_eq!(admission[0]["outcome"], "outcome_unknown");
            assert_eq!(admission[0]["errorCode"], "outcome_unknown");
            assert!(admission[0]["taskId"].is_null());

            let listing = invoke(
                &workspace,
                "cloud_list_tasks",
                json!({"input": {"expectedSessionId": sid}}),
            )
            .await
            .unwrap();
            assert_eq!(
                listing["pending"],
                json!([{"operationId": "op-lost", "lineIndex": 0}])
            );
            assert_eq!(cloud.counters(), (1, 1, 0, 0, 0));

            let reconciled = invoke(
                &workspace,
                "cloud_reconcile_submission",
                json!({"input": {"expectedSessionId": sid, "operationId": "op-lost"}}),
            )
            .await
            .unwrap();
            assert_eq!(reconciled["outcome"], "confirmed");
            assert_eq!(reconciled["taskId"], "cloud-task-1");
            assert_eq!(cloud.counters(), (1, 1, 0, 1, 0));

            let listing = invoke(
                &workspace,
                "cloud_list_tasks",
                json!({"input": {"expectedSessionId": sid}}),
            )
            .await
            .unwrap();
            assert_eq!(listing["pending"], json!([]));
        });
    }

    #[test]
    fn archive_listing_filters_hostile_paths_and_extract_reconciles() {
        scenario(async {
            let sandbox = tempfile::tempdir().unwrap();
            let (app, _frames, _cloud, archive) = app_in(
                sandbox.path(),
                Some(CloudScenario::Normal),
                Some(ArchiveScenario::ZipPlain),
            );
            let workspace = window(&app, "workspace");
            let sid = session(&workspace).await;

            let mut collected = Vec::new();
            let mut cursor: Option<String> = None;
            loop {
                let mut body = json!({"input": {
                    "expectedSessionId": sid, "archiveFileId": "fixture-archive-1"
                }});
                if let Some(value) = &cursor {
                    body["input"]["cursor"] = json!(value);
                }
                let page = invoke(&workspace, "archive_list_entries", body)
                    .await
                    .unwrap();
                assert_eq!(page["archiveName"], "归档包.zip");
                assert_eq!(page["encrypted"], false);
                assert_eq!(page["passwordRequired"], false);
                for entry in page["entries"].as_array().unwrap() {
                    let path = entry["path"].as_str().unwrap();
                    assert!(!path.contains(".."), "{path}");
                    assert!(!path.starts_with('/'), "{path}");
                    assert!(!path.contains(':'), "{path}");
                    assert!(!path.contains('\\'), "{path}");
                    collected.push(path.to_owned());
                }
                match page["nextCursor"].as_str() {
                    Some(next) => cursor = Some(next.to_owned()),
                    None => break,
                }
            }
            assert_eq!(
                collected,
                [
                    "docs",
                    "readme.txt",
                    "image-1.jpg",
                    "video-1.mp4",
                    "notes.md"
                ]
            );

            let docs = invoke(
                &workspace,
                "archive_list_entries",
                json!({"input": {"expectedSessionId": sid,
                    "archiveFileId": "fixture-archive-1", "innerPath": "docs"}}),
            )
            .await
            .unwrap();
            let paths: Vec<_> = docs["entries"]
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| entry["path"].as_str().unwrap().to_owned())
                .collect();
            assert_eq!(paths, ["docs/guide.pdf", "docs/sub"]);
            assert!(docs["nextCursor"].is_null());

            let required = invoke(
                &workspace,
                "archive_list_entries",
                json!({"input": {"expectedSessionId": sid, "archiveFileId": "fixture-archive-2"}}),
            )
            .await
            .unwrap_err();
            assert_eq!(required["code"], "archive_password_required");
            let wrong = invoke(
                &workspace,
                "archive_list_entries",
                json!({"input": {"expectedSessionId": sid,
                    "archiveFileId": "fixture-archive-2", "password": "wrong-guess"}}),
            )
            .await
            .unwrap_err();
            assert_eq!(wrong["code"], "archive_password_incorrect");
            assert!(!wrong.to_string().contains("wrong-guess"));
            let opened = invoke(
                &workspace,
                "archive_list_entries",
                json!({"input": {"expectedSessionId": sid,
                    "archiveFileId": "fixture-archive-2", "password": "synthetic-pass"}}),
            )
            .await
            .unwrap();
            assert_eq!(opened["encrypted"], true);
            assert_eq!(opened["passwordRequired"], true);
            assert_eq!(opened["entries"][0]["path"], "secret.txt");
            assert!(!opened.to_string().contains("synthetic-pass"));

            let issue = invoke(
                &workspace,
                "archive_issue_operation_id",
                json!({"input": {"expectedSessionId": sid, "archiveFileId": "fixture-archive-1",
                    "targetFolderId": "fixture-folder-target",
                    "selectedPaths": ["readme.txt", "docs"]}}),
            )
            .await
            .unwrap();
            let operation = issue["operationId"].as_str().unwrap().to_owned();
            assert!(operation.starts_with("extract-"));
            let start = json!({"input": {"expectedSessionId": sid, "operationId": operation,
                "archiveFileId": "fixture-archive-1",
                "targetFolderId": "fixture-folder-target",
                "selectedPaths": ["readme.txt", "docs"]}});
            let started = invoke(&workspace, "archive_start_extract", start.clone())
                .await
                .unwrap();
            assert_eq!(started["state"], "extracting");
            assert!(started["extractId"].is_string());
            assert_eq!(archive.counters().1, 1);
            let again = invoke(&workspace, "archive_start_extract", start)
                .await
                .unwrap();
            assert_eq!(again, started);
            assert_eq!(archive.counters().1, 1);

            let status_body = json!({"input": {"expectedSessionId": sid,
                "operationId": operation}});
            let first_status = invoke(&workspace, "archive_get_status", status_body.clone())
                .await
                .unwrap();
            assert_eq!(first_status["state"], "extracting");
            assert_eq!(first_status["totalCount"], 2);
            let second_status = invoke(&workspace, "archive_get_status", status_body)
                .await
                .unwrap();
            assert_eq!(second_status["state"], "completed");
            assert_eq!(second_status["completedCount"], 2);
            assert_eq!(archive.counters().2, 2);
            assert!(!second_status.to_string().contains("synthetic-pass"));

            let hostile = invoke(
                &workspace,
                "archive_issue_operation_id",
                json!({"input": {"expectedSessionId": sid, "archiveFileId": "fixture-archive-1",
                    "targetFolderId": "fixture-folder-target",
                    "selectedPaths": ["../escape.bin"]}}),
            )
            .await
            .unwrap_err();
            assert_eq!(hostile["code"], "invalid_input");
            let mismatch = invoke(
                &workspace,
                "archive_start_extract",
                json!({"input": {"expectedSessionId": sid, "operationId": operation,
                    "archiveFileId": "fixture-archive-1",
                    "targetFolderId": "fixture-folder-target",
                    "selectedPaths": ["notes.md"]}}),
            )
            .await
            .unwrap_err();
            assert_eq!(mismatch["code"], "request_conflict");
            assert_eq!(archive.counters().1, 1);
        });
    }

    #[test]
    fn cloud_subscribe_streams_snapshot_frames() {
        scenario(async {
            let sandbox = tempfile::tempdir().unwrap();
            let (app, mut frames, cloud, _archive) =
                app_in(sandbox.path(), Some(CloudScenario::Normal), None);
            let workspace = window(&app, "workspace");
            let sid = session(&workspace).await;
            invoke(
                &workspace,
                "cloud_subscribe",
                json!({"input": {"expectedSessionId": sid}, "onEvent": channel(90)}),
            )
            .await
            .unwrap();
            let (label, _, boot) = frame(&mut frames, 90).await;
            assert_eq!(label, "workspace");
            assert_eq!(boot["sessionId"], sid);
            let (label, _, first) = frame(&mut frames, 90).await;
            assert_eq!(label, "workspace");
            assert_eq!(first["sessionId"], sid);
            assert!(first["revision"].as_u64().unwrap() >= 1);
            assert_eq!(first["polling"], true);
            assert_eq!(first["unavailable"], false);
            let active: Vec<_> = first["active"]
                .as_array()
                .unwrap()
                .iter()
                .map(|task| task["taskId"].clone())
                .collect();
            assert_eq!(active, [json!("fixture-cloud-1"), json!("fixture-cloud-2")]);
            assert_eq!(first["completedCount"], 0);
            assert_eq!(first["failedCount"], 0);
            assert_eq!(first["totalBytes"], 1_572_864);
            assert!(!first.to_string().contains("http"));

            let polling = invoke(
                &workspace,
                "cloud_set_polling",
                json!({"input": {"expectedSessionId": sid, "enabled": false}}),
            )
            .await
            .unwrap();
            assert_eq!(polling, json!({"enabled": false}));
            let (_, _, second) = frame(&mut frames, 90).await;
            assert_eq!(second["polling"], false);
            assert!(second["revision"].as_u64().unwrap() > first["revision"].as_u64().unwrap());

            assert_eq!(
                invoke(
                    &workspace,
                    "cloud_subscribe",
                    json!({"input": {"expectedSessionId": "stale"}, "onEvent": channel(91)}),
                )
                .await
                .unwrap_err()["code"],
                "session_changed"
            );
            assert_eq!(cloud.counters().1, 1);
        });
    }

    #[test]
    fn cloud_subscribe_returns_with_first_frame_when_refresh_fails() {
        scenario(async {
            let sandbox = tempfile::tempdir().unwrap();
            let (app, mut frames, _cloud, _archive) = app_in(
                sandbox.path(),
                Some(CloudScenario::ListDuplicateToken),
                None,
            );
            let workspace = window(&app, "workspace");
            let sid = session(&workspace).await;
            tokio::time::timeout(
                std::time::Duration::from_secs(2),
                invoke(
                    &workspace,
                    "cloud_subscribe",
                    json!({"input": {"expectedSessionId": sid}, "onEvent": channel(92)}),
                ),
            )
            .await
            .expect("cloud_subscribe must return without hanging when refresh fails")
            .unwrap();
            let (label, _, first) = frame(&mut frames, 92).await;
            assert_eq!(label, "workspace");
            assert_eq!(first["sessionId"], sid);
        });
    }

    #[test]
    fn tar_cold_start_uses_runtime_database_and_original_operation_without_resubmission() {
        scenario(async {
            let sandbox = tempfile::tempdir().unwrap();
            let data_dir = sandbox.path().canonicalize().unwrap();
            // This is the debug runtime override consumed by wiring::setup.
            // The headless desktop harness uses the same absolute directory
            // and runtime filename, while app_in above deliberately retains
            // its own store.sqlite fixture filename.
            unsafe { std::env::set_var("MYPIKPAK_FAKE_DATA_DIR", &data_dir) };
            let runtime_database = data_dir.join("mypikpak.sqlite3");
            let operation_id = OperationId("tar-cold-start-operation".into());
            let seeded = SqliteTransferStore::open(&runtime_database).unwrap();
            assert_eq!(
                seeded
                    .issue_operation(&Submission {
                        account: "synthetic-a".into(),
                        operation_id: operation_id.clone(),
                        kind: OperationKind::Cloud,
                        request_id: "tar-cold-start-request".into(),
                        key: "tar:pack".into(),
                        digest: "tar:fixed-cold-start".into(),
                        status: SubmissionStatus::Pending,
                        attempts: 0,
                        remote_ids: vec![],
                        extract_id: None,
                        created_at: 1,
                        updated_at: 1,
                    })
                    .unwrap(),
                IssueOutcome::Inserted
            );
            drop(seeded);

            let cloud = Arc::new(FakeCloud::new(CloudScenario::Normal));
            cloud.seed_tar_status(TarTaskSnapshot {
                operation_id: operation_id.clone(),
                state: TarTaskState::Pending,
                file_name: Some("cold-start.tar".into()),
                origin_label: Some("恢复目录".into()),
                error_code: None,
            });

            // Construct, drop, and construct a second desktop host against
            // the same debug runtime directory to model an executable restart.
            let first = restarted_desktop_app(&data_dir, cloud.clone());
            drop(first);
            let restarted = restarted_desktop_app(&data_dir, cloud.clone());
            let workspace = window(&restarted, "workspace");
            let sid = session(&workspace).await;
            let status = invoke(
                &workspace,
                "cloud_get_tar_status",
                json!({"input": {"expectedSessionId": sid, "operationId": operation_id.0}}),
            )
            .await
            .unwrap();
            assert_eq!(status["operationId"], "tar-cold-start-operation");
            assert_eq!(status["state"], "running");
            let (creates, _lists, status_reads, _reconciles, _removes) = cloud.counters();
            assert_eq!(
                status_reads, 1,
                "the first post-restart read is one status call"
            );
            assert_eq!(creates, 0, "cold start must not submit a tar again");

            let reopened = SqliteTransferStore::open(&runtime_database).unwrap();
            assert!(
                reopened
                    .get_operation("synthetic-a", &operation_id)
                    .unwrap()
                    .is_some()
            );
            assert_eq!(
                reopened
                    .list_unresolved("synthetic-a", OperationKind::Cloud)
                    .unwrap()
                    .into_iter()
                    .filter(|row| row.key == "tar:pack")
                    .count(),
                1,
                "the restart must not add ledger rows"
            );
            unsafe { std::env::remove_var("MYPIKPAK_FAKE_DATA_DIR") };
        });
    }
}

mod m7a {
    use super::*;
    use mypikpak_core::search::SearchIndexStore;
    use mypikpak_desktop::wiring::SearchAssembly;
    use mypikpak_provider_fake::{
        drive::{DriveScenario, FakeDrive},
        search::{FakeSearchSource, SearchScenario},
        share::{FakeShare, ShareScenario},
    };
    use mypikpak_storage_sqlite::SqliteTransferStore;

    fn app() -> (tauri::App<MockRuntime>, Arc<FakeShare>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(SqliteTransferStore::open(&dir.path().join("m7a.sqlite")).unwrap());
        let tree = FakeDrive::new_shared_tree();
        let share = Arc::new(FakeShare::with_tree(tree.clone(), ShareScenario::default()));
        let state = AppState::with_search_services(
            "m7a-ipc".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            Arc::new(FakeDrive::with_tree(tree, DriveScenario::Normal)),
            Some(share.clone() as Arc<dyn mypikpak_core::share::ShareRemote>),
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
        (
            mock_builder()
                .manage(state)
                .invoke_handler(export::builder().invoke_handler())
                .build(tauri::generate_context!())
                .unwrap(),
            share,
            dir,
        )
    }

    const M7_COMMANDS: [&str; 8] = [
        "drive_list_facet",
        "search_query",
        "search_history_list",
        "search_history_remove",
        "search_history_clear",
        "search_index_status",
        "search_rebuild",
        "search_cancel_rebuild",
    ];

    fn fenced(cmd: &str, stale: bool) -> Value {
        let sid = if stale { "stale" } else { "current" };
        json!({"input": match cmd {
            "drive_list_facet" => json!({"facet":"recent","expectedSessionId":sid}),
            "search_query" => json!({"keyword":"海边","expectedSessionId":sid}),
            "search_history_remove" => json!({"keyword":"海边","expectedSessionId":sid}),
            _ => json!({"expectedSessionId":sid}),
        }})
    }

    #[test]
    fn m7a_commands_require_workspace_and_fence_the_session() {
        scenario(async {
            let (app, share, _dir) = app();
            let login = window(&app, "login");
            let viewer = window(&app, "viewer");
            let workspace = window(&app, "workspace");
            for origin in [&login, &viewer] {
                for cmd in M7_COMMANDS {
                    acl_denied(
                        cmd,
                        invoke(origin, cmd, fenced(cmd, true)).await.unwrap_err(),
                    );
                }
            }
            drive_session(&workspace).await;
            for cmd in M7_COMMANDS {
                assert_eq!(
                    invoke(&workspace, cmd, fenced(cmd, true))
                        .await
                        .unwrap_err()["code"],
                    "session_changed",
                    "{cmd}"
                );
            }
            assert_eq!(share.resolve_calls(), 0);
            assert_eq!(share.write_calls(), 0);
            assert_eq!(share.list_calls(), 0);
        });
    }

    #[test]
    fn local_index_facets_escapes_history_and_share_isolation_end_to_end() {
        scenario(async {
            let (app, share, _dir) = app();
            let workspace = window(&app, "workspace");
            let sid = drive_session(&workspace).await;
            let body = |extra: Value| json!({"input": extra});

            // The first status auto-builds once; poll until the generation activates.
            let mut phase = String::new();
            for _ in 0..400 {
                let status = invoke(
                    &workspace,
                    "search_index_status",
                    body(json!({"expectedSessionId": sid})),
                )
                .await
                .unwrap();
                phase = status["phase"].as_str().unwrap().to_owned();
                if phase == "active" {
                    assert!(
                        status["supportedFilters"]
                            .as_array()
                            .unwrap()
                            .contains(&json!("uploaded"))
                    );
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(phase, "active");

            // Literal metacharacters through the real SQL LIKE ESCAPE path.
            let percent = invoke(
                &workspace,
                "search_query",
                body(json!({"keyword": "%", "expectedSessionId": sid})),
            )
            .await
            .unwrap();
            let names: Vec<_> = percent["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["name"].as_str().unwrap().to_owned())
                .collect();
            let literal = |name: &str| name.contains('%');
            assert!(names.iter().all(|name| literal(name)), "{names:?}");
            assert!(names.contains(&"100%完成照片.jpg".to_owned()));
            let underscore = invoke(
                &workspace,
                "search_query",
                body(json!({"keyword": "a_b", "expectedSessionId": sid})),
            )
            .await
            .unwrap();
            assert_eq!(underscore["items"].as_array().unwrap().len(), 1);
            let backslash = invoke(
                &workspace,
                "search_query",
                body(json!({"keyword": "c\\d", "expectedSessionId": sid})),
            )
            .await
            .unwrap();
            assert_eq!(backslash["items"].as_array().unwrap().len(), 1);
            // Case-folded latin matching with UTF-16 ranges.
            let folded = invoke(
                &workspace,
                "search_query",
                body(json!({"keyword": "coastal", "expectedSessionId": sid})),
            )
            .await
            .unwrap();
            assert_eq!(folded["items"][0]["name"], "Coastal-ROUTES.pdf");
            assert_eq!(folded["items"][0]["matchedRanges"][0]["start"], 0);
            assert_eq!(folded["items"][0]["matchedRanges"][0]["end"], 7);
            assert_eq!(folded["coverage"]["source"], "local");
            assert_eq!(folded["coverage"]["completeness"], "complete");
            // The account-scoped index answers its own rows only.
            let b_only = invoke(
                &workspace,
                "search_query",
                body(json!({"keyword": "账号B私有文件", "expectedSessionId": sid})),
            )
            .await
            .unwrap();
            assert_eq!(b_only["items"].as_array().unwrap().len(), 0);
            // Empty keyword never reaches the store.
            assert_eq!(
                invoke(
                    &workspace,
                    "search_query",
                    body(json!({"keyword": "   ", "expectedSessionId": sid})),
                )
                .await
                .unwrap_err()["code"],
                "invalid_input"
            );
            // Foreign-generation cursors expire and only allow first-page reload.
            assert_eq!(
                invoke(
                    &workspace,
                    "search_query",
                    body(json!({"keyword":"海边","cursor":"sc1:99:0000000000000000:0:x","expectedSessionId":sid})),
                )
                .await
                .unwrap_err(),
                json!({"code":"search_cursor_expired","messageKey":"search.cursor_expired","retry":"none","operationId":"search_query"})
            );

            // History: records submitted keywords, dedupes, removes and clears.
            let mut keywords = json!([]);
            for _ in 0..100 {
                keywords = invoke(
                    &workspace,
                    "search_history_list",
                    body(json!({"expectedSessionId": sid})),
                )
                .await
                .unwrap()["keywords"]
                    .clone();
                if !keywords.as_array().unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(keywords.as_array().unwrap().contains(&json!("%")));
            let removed = invoke(
                &workspace,
                "search_history_remove",
                body(json!({"keyword": "%", "expectedSessionId": sid})),
            )
            .await
            .unwrap();
            assert!(
                !removed["keywords"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("%"))
            );
            // Idempotent removal of a never-submitted keyword.
            invoke(
                &workspace,
                "search_history_remove",
                body(json!({"keyword": "从未搜索", "expectedSessionId": sid})),
            )
            .await
            .unwrap();
            let cleared = invoke(
                &workspace,
                "search_history_clear",
                body(json!({"expectedSessionId": sid})),
            )
            .await
            .unwrap();
            assert_eq!(cleared["keywords"], json!([]));

            // Rebuild/cancel are registered, single-flight and cancel is idempotent.
            let rebuilt = invoke(
                &workspace,
                "search_rebuild",
                body(json!({"expectedSessionId": sid})),
            )
            .await
            .unwrap();
            assert!(["building", "active"].contains(&rebuilt["phase"].as_str().unwrap()));
            invoke(
                &workspace,
                "search_cancel_rebuild",
                body(json!({"expectedSessionId": sid})),
            )
            .await
            .unwrap();
            invoke(
                &workspace,
                "search_cancel_rebuild",
                body(json!({"expectedSessionId": sid})),
            )
            .await
            .unwrap();

            // Drive facets (M7-D02) on the real fake tree.
            let recent = invoke(
                &workspace,
                "drive_list_facet",
                body(json!({"facet": "recent", "expectedSessionId": sid})),
            )
            .await
            .unwrap();
            assert_eq!(recent["items"].as_array().unwrap().len(), 8);
            let times: Vec<_> = recent["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["modifiedAt"].as_str().unwrap_or("").to_owned())
                .collect();
            let mut sorted = times.clone();
            sorted.sort();
            sorted.reverse();
            assert_eq!(times, sorted, "recent is modification-time ordered");
            let cursor = recent["nextCursor"].clone();
            let next = invoke(
                &workspace,
                "drive_list_facet",
                body(json!({"facet":"recent","cursor":cursor,"expectedSessionId":sid})),
            )
            .await
            .unwrap();
            assert_eq!(next["items"].as_array().unwrap().len(), 8);
            assert_eq!(
                invoke(
                    &workspace,
                    "drive_list_facet",
                    body(json!({"facet":"recent","cursor":"999","expectedSessionId":sid})),
                )
                .await
                .unwrap_err()["code"],
                "invalid_input"
            );
            let starred = invoke(
                &workspace,
                "drive_list_facet",
                body(json!({"facet": "starred", "expectedSessionId": sid})),
            )
            .await
            .unwrap();
            assert!(starred["items"].as_array().unwrap().len() >= 2);
            assert!(
                starred["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|item| item["starred"] == true)
            );

            // AC-02: a full local search flow performs zero share calls.
            assert_eq!(share.resolve_calls(), 0);
            assert_eq!(share.write_calls(), 0);
            assert_eq!(share.list_calls(), 0);
        });
    }
}
