use crate::ipc_common::*;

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
            json!({"shareId":"fixture-share-a","expiration":{"kind":"preset","days":"fourteen"},"requestId":"update"})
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
                json!({"shareId":"fixture-share-a","expiration":{"kind":"preset","days":"fourteen"},"requestId":"update"}),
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
        let create = json!({"entryIds":["fixture-video-1"],"expiration":{"kind":"preset","days":"thirty"},"requirePassword":true,"requestId":"request"});
        for input in [
            json!({"entryIds":[],"expiration":{"kind":"forever","days":0},"requirePassword":false,"requestId":"x"}),
            json!({"entryIds":[],"expiration":{"kind":"days","days":0.5},"requirePassword":false,"requestId":"x"}),
            json!({"entryIds":["fixture-video-1"],"expiration":{"kind":"custom","date":{"year":2020,"month":1,"day":1}},"requirePassword":false,"requestId":"x"}),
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
        // FB-13 user ruling 2026-12-19: active shares show the official
        // `{N}天后过期` formula in `expirationDisplayLabel` (the field the UI
        // renders in shareStatus.ts); there is no separate duration field.
        assert_eq!(created["record"]["expirationDisplayLabel"], "30天后过期");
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
        assert!(!list.to_string().contains("shareUrl") && !list.to_string().contains("passcode"));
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
                json!({"entryIds":["fixture-doc-1"],"expiration":{"kind":"preset","days":"seven"},"requirePassword":false,"requestId":"timeout"}),
            ),
            (
                ShareScenario::UpdateTimeoutUnknown,
                "share_update",
                json!({"shareId":"fixture-share-a","expiration":{"kind":"preset","days":"seven"},"requestId":"timeout"}),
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
                let root = call(&workspace, &session, "drive_list", json!({"parentId":null}))
                    .await
                    .unwrap();
                let landing_id = root["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|entry| entry["name"] == "Pack From Shared")
                    .and_then(|entry| entry["id"].as_str())
                    .expect("restored files keep the shared landing folder");
                let landing = call(
                    &workspace,
                    &session,
                    "drive_list",
                    json!({"parentId":landing_id}),
                )
                .await
                .unwrap();
                assert!(
                    landing["items"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|entry| entry["name"] == "行程计划.pdf")
                );
                let target = call(
                    &workspace,
                    &session,
                    "drive_list",
                    json!({"parentId":"fixture-folder-travel"}),
                )
                .await
                .unwrap();
                assert!(
                    !target["items"]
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
            assert_eq!(
                result,
                json!({"status":"unavailable","shareCode":code,"reason":reason})
            );
        }
        let input = json!({"shareCode":"DEMO-password"});
        assert_eq!(
            call(&workspace, &session, "share_resolve_code", input)
                .await
                .unwrap(),
            json!({"status":"passcode_required","shareCode":"DEMO-password"})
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
            json!({"shareCode":"https://mypikpak.com/s/DEMO-password?from=ui","passcode":"2468"}),
        )
        .await
        .unwrap();
        assert_eq!(result["status"], "ok");
        assert_eq!(result["shareCode"], "DEMO-password");
        assert!(result.get("passcode").is_none());
        let foreign = call(
            &workspace,
            &session,
            "share_resolve_code",
            json!({"shareCode":"https://evil.invalid/s/DEMO-external"}),
        )
        .await
        .unwrap_err();
        assert_eq!(foreign["code"], "invalid_input");
        assert_eq!(remote.write_calls(), 0);
        assert!(
            call(
                &workspace,
                &session,
                "share_save",
                json!({"shareCode":"DEMO-external","itemIds":["shared-1"],"requestId":"invalid"})
            )
            .await
            .is_err()
        );
        let input = json!({"shareCode":"DEMO-external","targetFolderId":null,"itemIds":["shared-1","shared-2"],"requestId":"save"});
        let result = call(&workspace, &session, "share_save", input.clone())
            .await
            .unwrap();
        assert_eq!(result["savedCount"], 1);
        assert_eq!(result["createdIds"].as_array().unwrap().len(), 1);
        assert_eq!(result["landedFolder"]["id"], Value::Null);
        assert_eq!(result["landedFolder"]["name"], "全部文件");
        assert_eq!(result["moveFailed"], false);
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

#[test]
fn lc116_the_browse_command_needs_the_workspace_and_a_handle() {
    scenario(async {
        let (app, _) = app(Some(ShareScenario::SavePartialFail));
        let login = window(&app, "login");
        let viewer = window(&app, "viewer");
        let workspace = window(&app, "workspace");
        let session = drive_session(&workspace).await;
        let browse_input = json!({"handle":"fake-DEMO-external","parentId":null,"cursor":null});

        for origin in [&login, &viewer] {
            acl_denied(
                "share_browse",
                call(origin, &session, "share_browse", browse_input.clone())
                    .await
                    .unwrap_err(),
            );
            let mut input = browse_input.clone();
            input["expectedSessionId"] = session.clone();
            let error = mypikpak_desktop::commands::share::share_browse(
                origin.clone(),
                app.state(),
                serde_json::from_value(input).unwrap(),
            )
            .await
            .err()
            .unwrap();
            assert_eq!(error.code, "permission_denied");
        }

        let resolved = call(
            &workspace,
            &session,
            "share_resolve_code",
            json!({"shareCode":"DEMO-external"}),
        )
        .await
        .unwrap();
        assert_eq!(resolved["status"], "ok");
        let handle = resolved["snapshot"]["handle"]
            .as_str()
            .expect("resolved snapshot carries a handle");
        assert!(!handle.is_empty());
        assert!(resolved["snapshot"]["items"][0]["category"].is_string());

        let missing = call(
            &workspace,
            &session,
            "share_browse",
            json!({"handle":"","parentId":null}),
        )
        .await
        .unwrap_err();
        assert_eq!(missing["code"], "invalid_input");

        let unknown = call(
            &workspace,
            &session,
            "share_browse",
            json!({"handle":"unknown-handle","parentId":null}),
        )
        .await
        .unwrap_err();
        assert_eq!(unknown["code"], "share_not_found");

        let page = call(
            &workspace,
            &session,
            "share_browse",
            json!({"handle":handle,"parentId":null}),
        )
        .await
        .unwrap();
        assert!(!page["items"].as_array().unwrap().is_empty());
        assert!(page["items"][0]["category"].is_string());
    });
}

#[test]
fn lc115_a_right_password_is_kept_for_the_save() {
    scenario(async {
        let (app, remote) = app(Some(ShareScenario::SavePartialFail));
        let workspace = window(&app, "workspace");
        let popup = window(&app, "clip-popup-1");
        let sid = drive_session(&workspace).await;
        let sid_str = sid.as_str().unwrap().to_owned();
        let state = app.state::<AppState>();
        let share =
            state.seed_clip_share_popup("clip-popup-1", &sid_str, "DEMO-password".into(), None);
        assert!(!share.has_passcode);

        // No passcode yet -> passcode_required.
        let required = call(
            &popup,
            &sid,
            "clip_share_open",
            json!({"grantId": share.grant_id}),
        )
        .await
        .unwrap();
        assert_eq!(required, json!({"status": "passcode_required"}));

        // Right passcode opens and is kept in the grant.
        let opened = call(
            &popup,
            &sid,
            "clip_share_open",
            json!({"grantId": share.grant_id, "passcode": "2468"}),
        )
        .await
        .unwrap();
        assert_eq!(opened["status"], "ok");
        assert!(opened["itemCount"].as_u64().unwrap() > 0);

        // LC-124 R6: clip_share_save is workspace-only; popup hands over its grant.
        acl_denied(
            "clip_share_save",
            call(
                &popup,
                &sid,
                "clip_share_save",
                json!({"grantId": share.grant_id, "targetFolderId": null, "requestId": "clip-save-popup"}),
            )
            .await
            .unwrap_err(),
        );

        let hand_over = invoke(
            &popup,
            "clip_popup_hand_over",
            json!({"input": {
                "expectedSessionId": sid,
                "targetFolderId": null,
                "targetFolderName": "Pack From Shared",
                "stayInShared": true,
                "title": "Test",
                "itemCount": 1
            }}),
        )
        .await;
        assert!(hand_over.is_ok(), "hand_over: {hand_over:?}");
        let orders = invoke(
            &workspace,
            "clip_popup_take_save_orders",
            json!({"input": {"expectedSessionId": sid}}),
        )
        .await
        .unwrap();
        let orders = orders.as_array().unwrap();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0]["kind"], "share");
        let ws_grant = orders[0]["share"]["grantId"].as_str().unwrap().to_owned();
        assert_ne!(ws_grant, share.grant_id);
        assert_eq!(orders[0]["share"]["hasPasscode"], true);

        // Save from workspace omits the passcode and reuses the remembered one.
        let saved = call(
            &workspace,
            &sid,
            "clip_share_save",
            json!({"grantId": ws_grant, "targetFolderId": null, "requestId": "clip-save-1"}),
        )
        .await
        .unwrap();
        assert_eq!(saved["savedCount"], 1);
        assert_eq!(remote.write_calls(), 1);
    });
}

#[test]
fn lc115_only_the_owner_window_may_use_the_grant() {
    scenario(async {
        let (app, remote) = app(Some(ShareScenario::SavePartialFail));
        let workspace = window(&app, "workspace");
        let owner = window(&app, "clip-popup-1");
        let other = window(&app, "clip-popup-2");
        let login = window(&app, "login");
        let sid = drive_session(&workspace).await;
        let sid_str = sid.as_str().unwrap().to_owned();
        let state = app.state::<AppState>();
        let share = state.issue_clip_share("clip-popup-1", &sid_str, "DEMO-external".into(), None);

        // Login window is rejected by ACL.
        acl_denied(
            "clip_share_open",
            call(
                &login,
                &sid,
                "clip_share_open",
                json!({"grantId": share.grant_id}),
            )
            .await
            .unwrap_err(),
        );

        // Another popup and workspace cannot use the owner popup's grant.
        // LC-124 R6: clip_share_save is also denied to popups by ACL.
        acl_denied(
            "clip_share_save",
            call(
                &other,
                &sid,
                "clip_share_save",
                json!({"grantId": share.grant_id, "targetFolderId": null, "requestId": "r"}),
            )
            .await
            .unwrap_err(),
        );
        for foreign in [&other, &workspace] {
            for (cmd, body) in [
                ("clip_share_open", json!({"grantId": share.grant_id})),
                ("clip_share_view", json!({"grantId": share.grant_id})),
            ] {
                let err = call(foreign, &sid, cmd, body).await.unwrap_err();
                assert_eq!(
                    err["code"],
                    "invalid_input",
                    "{cmd} from {}",
                    foreign.label()
                );
            }
        }
        let cross_save = call(
            &workspace,
            &sid,
            "clip_share_save",
            json!({"grantId": share.grant_id, "targetFolderId": null, "requestId": "r"}),
        )
        .await
        .unwrap_err();
        assert_eq!(cross_save["code"], "invalid_input");

        // The owner popup succeeds.
        let opened = call(
            &owner,
            &sid,
            "clip_share_open",
            json!({"grantId": share.grant_id}),
        )
        .await
        .unwrap();
        assert_eq!(opened["status"], "ok");
        assert_eq!(remote.write_calls(), 0);
    });
}
