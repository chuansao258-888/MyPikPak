use mypikpak_core::thumbnails::ThumbnailCancelToken;
use mypikpak_desktop::wiring::ThumbnailHandleRegistry;
use mypikpak_domain::{drive::EntryId, settings::SecretText};
use mypikpak_provider_fake::auth::Account;

#[test]
fn thc_b11_protocol_read_refreshes_handle_lru() {
    let registry = ThumbnailHandleRegistry::default();
    let insert = |id: &str| {
        registry
            .insert(
                "workspace",
                "session",
                Account::A.credential().account_scope,
                EntryId(id.into()),
                None,
                ThumbnailCancelToken::default(),
            )
            .unwrap()
    };
    let first = insert("first");
    let second = insert("second");
    for i in 2..4096 {
        insert(&format!("entry-{i}"));
    }
    assert!(registry.get_for_window(&first, "workspace").is_some());
    insert("overflow");
    assert!(registry.get_for_window(&first, "workspace").is_some());
    assert!(registry.get_for_window(&second, "workspace").is_none());
}

#[test]
fn thc_b11_registry_cleared_on_session_change() {
    let registry = ThumbnailHandleRegistry::default();
    let first = registry
        .insert(
            "workspace",
            "session-a",
            Account::A.credential().account_scope,
            EntryId("entry-a".into()),
            None,
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    let preview = registry
        .insert_preview(
            "workspace",
            "session-a",
            Account::A.credential().account_scope,
            "task-a",
            SecretText::new("https://example.invalid/preview"),
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    assert!(registry.get_for_window(&first, "workspace").is_some());
    assert!(registry.get_for_window(&preview, "workspace").is_some());

    registry.clear_all();

    assert!(registry.get_for_window(&first, "workspace").is_none());
    assert!(registry.get_for_window(&preview, "workspace").is_none());
    let reissued = registry
        .insert(
            "workspace",
            "session-b",
            Account::B.credential().account_scope,
            EntryId("entry-a".into()),
            None,
            ThumbnailCancelToken::default(),
        )
        .unwrap();
    assert_ne!(reissued, first);
    assert!(registry.get_for_window(&reissued, "workspace").is_some());
}
