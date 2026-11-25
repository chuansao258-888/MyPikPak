use super::*;

pub fn drive_app(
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

pub async fn drive_session(window: &Window) -> Value {
    invoke(window, "session_get", json!({})).await.unwrap()["sessionId"].clone()
}

pub fn services_app(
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

pub fn shared_fakes(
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
