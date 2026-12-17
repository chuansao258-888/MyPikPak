#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::thumbnails::ThumbnailCancelToken;
use mypikpak_desktop::wiring::{ThumbnailHandleRegistry, thumb_handle_url};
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

/// THC-B02 (amended 2026-12-10): cancel_entries stops the in-flight token
/// only. The registration keeps its handle, and a re-insert returns the SAME
/// handle URL re-armed with the fresh cancel token.
#[test]
fn thc_b02_handle_survives_cancel() {
    let registry = ThumbnailHandleRegistry::default();
    let account = Account::A.credential().account_scope;
    let first_token = ThumbnailCancelToken::default();
    let handle = registry
        .insert(
            "workspace",
            "session",
            account.clone(),
            EntryId("e1".into()),
            None,
            first_token.clone(),
        )
        .unwrap();
    let url = thumb_handle_url(&handle);

    registry.cancel_entries("workspace", &[EntryId("e1".into())]);
    assert!(
        first_token.is_cancelled(),
        "cancel_entries stops the in-flight token"
    );
    assert!(
        registry.get_for_window(&handle, "workspace").is_some(),
        "the registration survives the cancel"
    );

    let fresh_token = ThumbnailCancelToken::default();
    let again = registry
        .insert(
            "workspace",
            "session",
            account,
            EntryId("e1".into()),
            None,
            fresh_token.clone(),
        )
        .unwrap();
    assert_eq!(again, handle, "the same key keeps the same handle");
    assert_eq!(thumb_handle_url(&again), url, "the handle URL is identical");

    let target = registry
        .get_for_window(&handle, "workspace")
        .expect("registration kept");
    assert!(
        !target.cancel_token.is_cancelled(),
        "the re-insert re-armed the registration with the fresh token"
    );
    fresh_token.cancel();
    assert!(
        target.cancel_token.is_cancelled(),
        "the stored token IS the freshly supplied one"
    );
}

/// THC-B02: re-inserting while the registration is still alive keeps the
/// EXISTING token, so an in-flight fetch that already took the target stays
/// cancellable through cancel_entries.
#[test]
fn thc_b02_alive_token_is_not_replaced_by_reinsert() {
    let registry = ThumbnailHandleRegistry::default();
    let account = Account::A.credential().account_scope;
    let live_token = ThumbnailCancelToken::default();
    let handle = registry
        .insert(
            "workspace",
            "session",
            account.clone(),
            EntryId("e1".into()),
            None,
            live_token.clone(),
        )
        .unwrap();

    // A fetch that takes the target now holds the live token.
    let in_flight = registry
        .get_for_window(&handle, "workspace")
        .expect("registration present");
    assert!(!in_flight.cancel_token.is_cancelled());

    let unused_token = ThumbnailCancelToken::default();
    let again = registry
        .insert(
            "workspace",
            "session",
            account,
            EntryId("e1".into()),
            None,
            unused_token,
        )
        .unwrap();
    assert_eq!(again, handle, "the same key keeps the same handle");

    registry.cancel_entries("workspace", &[EntryId("e1".into())]);
    assert!(
        in_flight.cancel_token.is_cancelled(),
        "the in-flight fetch must still be cancellable after a re-insert"
    );
}
