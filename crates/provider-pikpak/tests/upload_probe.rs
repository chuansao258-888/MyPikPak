mod common;
mod tcommon;

use common::{query_value, resp, timed};
use mypikpak_core::transfers::ports::UploadRemote;
use mypikpak_core::transfers::ports::UploadResult;
use mypikpak_domain::{drive::EntryId, error::DomainError, transfers::OperationId};
use mypikpak_provider_pikpak::PART_BYTES_MAX as PART_CAP;
use mypikpak_provider_pikpak::{ApiRequest, ApiResponse, ApiTransport, TransportError};
use serde_json::json;
use std::future::Future;
use std::pin::Pin;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tcommon::harness::{MIB, account, commit};
use tcommon::{
    harness, plan_err, plan_label, probe, probe_instant_body, probe_resumable_body, result, target,
};

const WHOLE: u64 = 5 * MIB;

#[tokio::test]
async fn probe_instant_hit_caches_the_receipt() {
    // PV-21: a COMPLETE probe is a write; its receipt is cached so
    // reconcile confirms without any further request.
    let h = harness(vec![probe_instant_body()]);
    let plan = probe(&h, "op-1", &target(""), 100).await.unwrap();
    assert!(matches!(
        plan,
        mypikpak_core::transfers::ports::UploadPlan::InstantHit
    ));
    assert_eq!(h.api.count(), 1);
    match result(&h, "op-1").await {
        UploadResult::Confirmed(receipt) => {
            assert_eq!(receipt.remote_entry_id, EntryId("f-hit".to_owned()));
            assert_eq!(receipt.final_name, "a.bin");
        }
        other => panic!("expected Confirmed, got {other:?}"),
    }
    assert_eq!(h.api.count(), 1, "the cached receipt answers reconcile");
}

#[tokio::test]
async fn commit_instant_sends_nothing() {
    let h = harness(vec![probe_instant_body()]);
    let plan = probe(&h, "op-1", &target(""), 100).await.unwrap();
    assert!(matches!(
        plan,
        mypikpak_core::transfers::ports::UploadPlan::InstantHit
    ));
    let receipt = commit(&h, "op-1", &target(""), 100).await.unwrap();
    assert_eq!(receipt.remote_entry_id, EntryId("f-hit".to_owned()));
    assert_eq!(
        h.api.count(),
        1,
        "PV-21: commit_instant never re-sends the probe"
    );
    assert!(h.object.events().is_empty());
}

#[tokio::test]
async fn probe_is_sent_once_per_operation() {
    // PV-21: with a live in-memory session the stored plan is returned
    // without touching the API again.
    let h = harness(vec![probe_resumable_body("task-1")]);
    let plan = probe(&h, "op-1", &target(""), 100).await.unwrap();
    assert!(
        matches!(plan, mypikpak_core::transfers::ports::UploadPlan::Whole),
        "{}",
        plan_label(&plan)
    );
    let again = probe(&h, "op-1", &target(""), 100).await.unwrap();
    assert!(matches!(
        again,
        mypikpak_core::transfers::ports::UploadPlan::Whole
    ));
    assert_eq!(h.api.count(), 1);
    // A different operation gets its own session and its own probe.
    let h2 = harness(vec![
        probe_resumable_body("task-2"),
        probe_resumable_body("task-1"),
    ]);
    probe(&h2, "op-1", &target(""), 100).await.unwrap();
    probe(&h2, "op-2", &target(""), 100).await.unwrap();
    assert_eq!(h2.api.count(), 2);
    probe(&h2, "op-1", &target(""), 100).await.unwrap();
    assert_eq!(h2.api.count(), 2, "each operation probes exactly once");
}

#[tokio::test]
async fn probe_5xx_is_ambiguous() {
    // TRN-10 is a write: its 5xx result is unknown to the transfer
    // engine as `OutcomeUnknown` (PV-30), and the failed probe must not
    // be cached as a session.
    let api = common::Fake::make(vec![Ok(resp(
        500,
        json!({"error": "internal", "error_code": 13}),
    ))]);
    let object = tcommon::ObjectFake::new();
    let (delays, sleeper) = common::clocked();
    let (handles, _counter) = tcommon::counter_handles();
    let up = mypikpak_provider_pikpak::PikPakUpload::with_sleeper(
        api,
        Arc::new(object),
        handles,
        sleeper,
    );
    let tgt = target("");
    let operation = OperationId("op-1".to_owned());
    let write = tcommon::harness::write(&operation, &tgt, 100);
    let error = plan_err(timed(up.probe_instant(&account(), &write)).await);
    assert_eq!(error, DomainError::OutcomeUnknown);
    assert_eq!(up.session_count(), 0);
    let _ = delays;
}

#[tokio::test]
async fn probe_request_shape() {
    // TRN-10 request: exact body keys, one write, no query.
    let h = harness(vec![probe_resumable_body("task-1")]);
    probe(&h, "op-1", &target(""), 100).await.unwrap();
    let requests = h.api.requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.method, "POST");
    assert_eq!(request.path, "/drive/v1/files");
    assert!(request.segments.is_empty());
    assert!(request.query.is_empty());
    assert_eq!(
        request.body.clone().unwrap(),
        json!({
            "kind": "drive#file",
            "name": "a.bin",
            "size": 100,
            "hash": "hash-1",
            "parent_id": "",
            "upload_type": "UPLOAD_TYPE_RESUMABLE",
            "folder_type": "NORMAL",
            "resumable": {"provider": "PROVIDER_ALIYUN"},
        })
    );
    assert!(query_value(request, "usage").is_none());
}

#[tokio::test]
async fn plan_sizes() {
    // PV-22: <= 5 MiB whole; parts clamped [4 MiB, 8 MiB] from
    // ceil(size / 9_000) rounded up to MiB; over 8 MiB x 10_000 refused.
    use mypikpak_core::transfers::ports::UploadPlan;
    let cases: Vec<(u64, Result<Option<u64>, DomainError>)> = vec![
        (0, Ok(None)),
        (WHOLE, Ok(None)),
        (WHOLE + 1, Ok(Some(4 * MIB))),
        (40 * MIB, Ok(Some(4 * MIB))),
        (60 * MIB * 1024, Ok(Some(7 * MIB))),
        (PART_CAP * 10_000, Ok(Some(8 * MIB))),
        (PART_CAP * 10_000 + 1, Err(DomainError::UploadLimitExceeded)),
    ];
    for (size, expected) in cases {
        let h = harness(vec![probe_resumable_body("task-1")]);
        let outcome = probe(&h, "op-1", &target(""), size).await;
        match expected {
            Ok(None) => {
                let plan = outcome.unwrap();
                assert!(matches!(plan, UploadPlan::Whole), "size {size}");
            }
            Ok(Some(part_bytes)) => {
                let plan = outcome.unwrap();
                assert!(
                    matches!(plan, UploadPlan::Parts { part_bytes: p } if p as u64 == part_bytes),
                    "size {size}: got {}",
                    plan_label(&plan)
                );
            }
            Err(error) => {
                assert_eq!(plan_err(outcome), error, "size {size}");
                assert_eq!(
                    h.api.count(),
                    0,
                    "size {size}: refusal happens before the write"
                );
            }
        }
    }
}

#[tokio::test]
async fn concurrent_probe_instant_sends_one_write() {
    // PV5-06: two concurrent `probe_instant` calls of one operation
    // share one TRN-10 write via the per-operation lock.
    let posts = Arc::new(AtomicUsize::new(0));
    let (delays, sleeper) = common::clocked();
    let (handles, _counter) = tcommon::counter_handles();
    let up = mypikpak_provider_pikpak::PikPakUpload::with_sleeper(
        ProbeRouter {
            posts: Arc::clone(&posts),
        },
        Arc::new(tcommon::ObjectFake::new()),
        handles,
        sleeper,
    );
    let tgt = target("");
    let operation = OperationId("op-1".to_owned());
    let write = tcommon::harness::write(&operation, &tgt, 100);
    let account = account();
    let (first, second) = tokio::join!(
        up.probe_instant(&account, &write),
        up.probe_instant(&account, &write)
    );
    assert!(matches!(
        first.unwrap(),
        mypikpak_core::transfers::ports::UploadPlan::Whole
    ));
    assert!(matches!(
        second.unwrap(),
        mypikpak_core::transfers::ports::UploadPlan::Whole
    ));
    assert_eq!(
        posts.load(Ordering::Relaxed),
        1,
        "the second probe waited on the operation lock, it did not write"
    );
    assert_eq!(up.session_count(), 1);
    let _ = delays;
}

struct ProbeRouter {
    posts: Arc<AtomicUsize>,
}

impl ApiTransport for ProbeRouter {
    fn send<'a>(
        &'a self,
        _request: ApiRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ApiResponse, TransportError>> + Send + 'a>> {
        self.posts.fetch_add(1, Ordering::Relaxed);
        // Yield before answering so the second probe really overlaps.
        Box::pin(async move {
            tokio::task::yield_now().await;
            Ok(resp(200, probe_resumable_body("task-1")))
        })
    }
}
