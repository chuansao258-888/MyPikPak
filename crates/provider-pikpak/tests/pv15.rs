#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::{Fake, drive, resp, task_batch};
use mypikpak_core::{drive::DriveRemote, trash::TrashRemote};
use mypikpak_domain::{
    drive::{EntryId, MutationOutcome},
    error::DomainError,
};
use serde_json::json;
use std::time::Duration;

fn auth_expired() -> mypikpak_provider_pikpak::ApiResponse {
    resp(401, json!({"error":"unauthenticated","error_code":16}))
}

#[tokio::test]
async fn poll_auth_expired_after_accepted_write_is_unknown() {
    // PV-15 + PV2-09: after the write was accepted (task_id issued), an
    // AuthExpired poll answer ends the wait at once with the unknown
    // outcome — exactly one poll, no further budget spent, no definite error.
    let fake = Fake::ok(vec![task_batch("task-a"), auth_expired()]);
    let (d, delays) = drive(fake.clone());
    let results = tokio::time::timeout(
        Duration::from_secs(5),
        d.move_entries(
            &"acct".into(),
            &[EntryId("a".into()), EntryId("b".into())],
            Some(&EntryId("t".into())),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        results
            .iter()
            .all(|item| item.outcome == MutationOutcome::Unknown),
        "accepted move must not report failure: {results:?}"
    );
    assert_eq!(fake.count(), 2, "submit plus exactly one poll");
    assert!(
        delays.lock().unwrap().is_empty(),
        "no polling budget after a rejected session"
    );

    // Same for a permanent delete.
    let fake = Fake::ok(vec![task_batch("task-b"), auth_expired()]);
    let (d, delays) = drive(fake.clone());
    let results = d
        .delete_permanently(&"acct".into(), &[EntryId("a".into())])
        .await
        .unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Unknown);
    assert_eq!(fake.count(), 2);
    assert!(delays.lock().unwrap().is_empty());

    // And for the account-wide empty: unknown, so the reconcile path owns it.
    let fake = Fake::ok(vec![task_batch("task-c"), auth_expired()]);
    let (d, delays) = drive(fake.clone());
    assert_eq!(
        d.empty_trash(&"acct".into()).await,
        Err(DomainError::MutationUnknown)
    );
    assert_eq!(fake.count(), 2);
    assert!(delays.lock().unwrap().is_empty());
}
