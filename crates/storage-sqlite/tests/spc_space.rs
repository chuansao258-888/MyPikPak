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
use mypikpak_domain::library::WriteOpStep;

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
