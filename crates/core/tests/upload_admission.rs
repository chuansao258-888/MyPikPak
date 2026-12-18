#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod upload_common;

use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::transfers::ports::UploadPlan;
use mypikpak_domain::error::DomainError;
use upload_common::UploadFixture;

#[tokio::test]
async fn admission_is_single_flight_and_preserves_per_file_replay() {
    let fixture = UploadFixture::new(UploadPlan::InstantHit).await;
    let (left, right) = tokio::join!(
        fixture.admit(
            "batch",
            &[
                "one",
                "one",
                "directory",
                "same-name",
                "empty",
                "large",
                "denied"
            ]
        ),
        fixture.admit(
            "batch",
            &["one", "directory", "same-name", "empty", "large", "denied"]
        ),
    );
    let left = left.unwrap();
    assert_eq!(right.unwrap(), left);
    assert_eq!(fixture.source.resolves.load(Relaxed), 6);
    assert_eq!(left.expanded_file_count, 5);
    assert_eq!(left.empty_directory_count, 2);
    assert_eq!(
        left.items
            .iter()
            .filter(|item| item.upload_id.is_some())
            .count(),
        4
    );
    assert_eq!(
        left.items
            .iter()
            .filter(|item| item.error_code.is_some())
            .count(),
        2
    );
    assert_eq!(left.items[1].candidate.relative_dir, "folder/branch0");
    assert_eq!(left.items[2].candidate.relative_dir, "folder/branch1");
    assert!(left.items[4].empty_directory);
    assert_eq!(
        left.items[5].error_code.as_deref(),
        Some("upload_limit_exceeded")
    );
    assert_eq!(
        fixture.admit("batch", &["one"]).await.unwrap_err(),
        DomainError::RequestConflict
    );
    assert_eq!(
        fixture.download("batch").await.unwrap_err(),
        DomainError::RequestConflict
    );
    fixture.download("download-first").await.unwrap();
    assert_eq!(
        fixture.admit("download-first", &["one"]).await.unwrap_err(),
        DomainError::RequestConflict
    );
    assert_eq!(fixture.source.resolves.load(Relaxed), 6);
}
