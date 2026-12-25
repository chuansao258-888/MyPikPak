#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! SPC-B01/B03/B04 on the library write job: the row keeps the shared quota
//! code and the job stops at the first refusal with its results intact.

#[allow(dead_code)]
mod library_support;
#[path = "../../core/tests/session_common/mod.rs"]
#[allow(dead_code, unused_imports)]
mod session_common;

use library_support::*;
use mypikpak_domain::{error::DomainError, library::WriteOpStep};

/// SPC-B01/B04: a refused cover/NFO upload reports the code every page reads.
#[tokio::test]
async fn spc_b01_library_row_carries_the_shared_space_code() {
    let h = Harness::new().await;
    h.cloud().quota = true;
    let op = h.fail().await;
    assert_eq!(op.step, WriteOpStep::Upload);
    assert_eq!(op.error_code.as_deref(), Some("drive_space_full"));
}

/// SPC-B03: the job stops at the first refusal; the work already written stays
/// written and the untouched one keeps its pending row.
#[tokio::test]
async fn spc_b03_library_job_stops_at_the_first_refusal() {
    let h = Harness::new().await;
    h.cloud().quota = true;
    let (job, _) = h.preview().await;
    let result = bounded(h.service.commit(
        &h.sid,
        &job,
        &["w".into(), "z".into()],
        false,
        false,
        &h.ports,
    ))
    .await;
    assert!(result.is_err(), "the refusal reaches the caller");
    assert_eq!(
        h.cloud().requests.len(),
        1,
        "the second work is never uploaded"
    );
    let ops = h.ops();
    assert_eq!(ops.len(), 2, "both rows stay visible");
    let refused = ops
        .iter()
        .find(|op| op.folder_id == "w")
        .expect("the refused row keeps its reason");
    assert_eq!(refused.error_code.as_deref(), Some("drive_space_full"));
    let untouched = ops
        .iter()
        .find(|op| op.folder_id == "z")
        .expect("the unsent work keeps its row");
    assert_eq!(untouched.error_code, None);
    assert_eq!(untouched.step, WriteOpStep::Organize);
}

/// SPC-F5/B03: after one work landed and the next was refused, no subtitle
/// job starts, the caller gets the typed quota error, and the third work is
/// never sent.
#[tokio::test]
async fn spc_b03_library_refusal_skips_subtitles_and_keeps_typed_error() {
    let h = Harness::new().await;
    h.sql(
        "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at)
         VALUES('a','y','r','unscraped',1,'ABC-789',1,1)",
    );
    {
        let mut cloud = h.cloud();
        cloud.quota = true;
        cloud.quota_after = 1;
    }
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let job = h
        .service
        .preview(
            &h.sid,
            vec!["w".into(), "z".into(), "y".into()],
            h.ports.queue.clone(),
            tx,
        )
        .unwrap();
    for _ in 0..3 {
        bounded(rx.recv()).await.unwrap();
    }
    let result = bounded(h.service.commit(
        &h.sid,
        &job,
        &["w".into(), "z".into(), "y".into()],
        false,
        true,
        &h.ports,
    ))
    .await;
    assert_eq!(result, Err(DomainError::DriveSpaceFull));
    let ops = h.ops();
    let refused = ops
        .iter()
        .find(|op| op.folder_id == "z")
        .expect("the refused work keeps its reason");
    assert_eq!(refused.error_code.as_deref(), Some("drive_space_full"));
    let untouched = ops
        .iter()
        .find(|op| op.folder_id == "y")
        .expect("the unsent work keeps its row");
    assert_eq!(untouched.error_code, None);
    assert_eq!(untouched.step, WriteOpStep::Organize);
    let conn = rusqlite::Connection::open(h.path()).unwrap();
    let queued: i64 = conn
        .query_row("SELECT COUNT(*) FROM library_subtitle_jobs", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(queued, 0, "no subtitle starts after the quota refusal");
}
