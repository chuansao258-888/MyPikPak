#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use mypikpak_core::search::NameCheckItem;
use mypikpak_domain::{drive::EntryKind, error::DomainError};
use search_common::Fixture;

#[tokio::test]
async fn names_taken_validates_batch_size_and_session_before_the_store() {
    let fixture = Fixture::new();
    let session = fixture.login("synthetic-a").await;
    let item = NameCheckItem {
        name: "新建".into(),
        kind: EntryKind::Folder,
    };

    assert_eq!(
        fixture.service.names_taken(&session, None, None, &[]),
        Err(DomainError::InvalidInput)
    );
    let too_many = vec![item.clone(); 501];
    assert_eq!(
        fixture.service.names_taken(&session, None, None, &too_many),
        Err(DomainError::InvalidInput)
    );
    assert_eq!(
        fixture
            .service
            .names_taken("stale-session", None, None, &[item]),
        Err(DomainError::SessionChanged)
    );
}
