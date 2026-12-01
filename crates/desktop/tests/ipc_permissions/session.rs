use crate::ipc_common::*;

/// Slice A: `session_start_login` requires a method; the tests keep the old
/// provider-browser flow.
fn start_input() -> Value {
    json!({"method": {"kind": "provider", "provider": "google"}})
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
            "session_submit_login_code",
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
        for command in [
            "session_start_login",
            "session_submit_login_code",
            "session_cancel_login",
        ] {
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
                json!({"input": start_input(), "onEvent": channel(1)})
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
            json!({"input":start_input(),"onEvent":channel(21)}),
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
        let first = get1.await.unwrap().unwrap();
        assert_eq!(first, get2.await.unwrap().unwrap());
        assert_eq!(first["phase"], "restoring");
        assert_eq!(first["session"].as_object().unwrap().len(), 2);
        assert!(!first.to_string().contains("synthetic-refresh"));
        subscribe.await.unwrap().unwrap();
        let (_, index, frame_snap) = frame(&mut frames, 20).await;
        assert_eq!(index, 0);
        assert_eq!(frame_snap["kind"], "snapshot");
        assert_eq!(frame_snap["revision"], first["revision"]);
        assert_eq!(
            start.await.unwrap().unwrap_err()["code"],
            "request_conflict"
        );
        assert_eq!(
            cancel.await.unwrap().unwrap_err()["code"],
            "session_changed"
        );
        assert_eq!(logout.await.unwrap().unwrap_err()["code"], "invalid_input");
        save_gate.entered.await.unwrap();
        assert!(!store.calls().contains(&StoreStep::Clear));
        save_gate.release.send(()).unwrap();
        let (_, _, authed) = frame(&mut frames, 20).await;
        assert_eq!(authed["kind"], "delta");
        assert_eq!(authed["phase"], "authenticated");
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
            let mut projection = invoke(&login, "session_get", json!({})).await.unwrap();
            let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
            while projection["phase"] == "restoring" {
                assert!(tokio::time::Instant::now() < deadline);
                tokio::time::sleep(Duration::from_millis(10)).await;
                projection = invoke(&login, "session_get", json!({})).await.unwrap();
            }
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
                json!({"input":start_input(),"onEvent":channel(31)}),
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
                    json!({"input":start_input(),"onEvent":channel(31)}),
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
                json!({"input":start_input(),"onEvent":channel(callback)}),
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
            json!({"input":start_input(),"onEvent":channel(50)}),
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
