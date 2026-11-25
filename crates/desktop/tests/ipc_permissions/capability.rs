use crate::ipc_common::*;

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
