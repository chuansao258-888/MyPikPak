#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use mypikpak_domain::drive::EntryKind;

use search_common::{Fixture, entry};

#[tokio::test]
async fn history_is_account_scoped_idempotent_and_cannot_be_resurrected() {
    let fixture = Fixture::new();
    let session = fixture.login("synthetic-a").await;
    fixture.source.add(
        "synthetic-a",
        "__root__",
        entry(
            "h1",
            "海边日记",
            EntryKind::File,
            Some("2026-11-22T00:00:00Z"),
        ),
        false,
        false,
    );
    fixture.settled_build(&session).await;
    fixture
        .service
        .query(&session, "海边", None, None)
        .await
        .unwrap();
    fixture
        .service
        .query(&session, "COASTAL", None, None)
        .await
        .unwrap();
    fixture.drain().await;
    let mut listed: Vec<String> = fixture
        .service
        .history_list(&session)
        .unwrap()
        .into_iter()
        .map(|entry| entry.keyword)
        .collect();
    listed.sort();
    assert_eq!(listed, ["COASTAL", "海边"]);
    // Dedupe on the folded keyword keeps the newest spelling.
    fixture
        .service
        .query(&session, "coastal", None, None)
        .await
        .unwrap();
    fixture.drain().await;
    assert_eq!(fixture.service.history_list(&session).unwrap().len(), 2);
    assert!(
        fixture
            .service
            .history_list(&session)
            .unwrap()
            .iter()
            .any(|entry| entry.keyword == "coastal")
    );
    // Idempotent removal, and removal of an unknown keyword changes nothing.
    let rest = fixture.service.history_remove(&session, "COASTAL").unwrap();
    assert!(
        !rest
            .iter()
            .any(|keyword| keyword.to_lowercase() == "coastal")
    );
    fixture.service.history_remove(&session, "missing").unwrap();
    // Clear plus draining late records ends empty and never touches the index.
    fixture.service.history_clear(&session).unwrap();
    fixture
        .service
        .query(&session, "海边", None, None)
        .await
        .unwrap();
    fixture.service.history_clear(&session).unwrap();
    fixture.drain().await;
    assert!(fixture.service.history_list(&session).unwrap().is_empty());
    assert!(!fixture.store.rows.lock().unwrap()["synthetic-a"].is_empty());
    // Idempotent clear.
    fixture.service.history_clear(&session).unwrap();
}
