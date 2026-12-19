#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! FB-24: local PC download skips entries whose final destination already exists
//! (port-level `inspect_candidate`, no `std::fs` in core).

#[path = "transfer_common.rs"]
mod common;

use common::Fixture;
use mypikpak_domain::drive::EntryCategory;

#[tokio::test]
async fn local_download_skips_existing_final_files_and_counts_them() {
    let f = Fixture::new();
    f.fs.put_final("synthetic-destination/already.bin", 10, None);
    f.remote
        .add_file("already", "already.bin", EntryCategory::Other, 10);
    f.remote
        .add_file("fresh", "fresh.bin", EntryCategory::Other, 20);
    let sid = f.login("synthetic-a").await;

    let outcome = f
        .enqueue(&sid, "req-fb24", &["already", "fresh"])
        .await
        .unwrap();
    assert_eq!(outcome.skipped_existing_count, 1);
    assert_eq!(outcome.accepted_transfer_ids.len(), 1);
    let task = f.store.task(&outcome.accepted_transfer_ids[0]).unwrap();
    assert_eq!(task.display_name, "fresh.bin");
    // The existing file is never auto-renamed locally.
    assert!(
        f.fs.final_entry("synthetic-destination/already.bin")
            .is_some()
    );

    let all_existing = f.enqueue(&sid, "req-fb24-all", &["already"]).await.unwrap();
    assert_eq!(all_existing.skipped_existing_count, 1);
    assert!(all_existing.accepted_transfer_ids.is_empty());
}
