#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod tcommon;

use common::{query_value, resp};
use mypikpak_core::transfers::ports::{UploadPlan, UploadRemote, UploadResult};
use mypikpak_domain::{drive::EntryId, error::DomainError, transfers::OperationId};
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

// TRF-U08 (I-10): single PUT stops at the 1 MiB part floor.
const WHOLE: u64 = MIB;

fn err_5xx() -> ApiResponse {
    common::resp(500, json!({"error": "internal", "error_code": 13}))
}

fn empty_page() -> ApiResponse {
    common::resp(200, tcommon::page_body(vec![], ""))
}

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
    // TRF-U05 (c): a 5xx create is re-sent up to 3 times (1/2/4 s), each
    // re-send preceded by the by-name confirmation; a still-ambiguous end is
    // `OutcomeUnknown` and caches no session.
    let h = tcommon::harness_with_api(
        common::Fake::make(vec![
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
        ]),
        tcommon::ObjectFake::new(),
    );
    let error = plan_err(probe(&h, "op-1", &target(""), 100).await);
    assert_eq!(error, DomainError::OutcomeUnknown);
    assert_eq!(h.up.session_count(), 0);
    assert_eq!(*h.delays.lock().unwrap(), vec![1_000, 2_000, 4_000]);
    let requests = h.api.requests();
    assert_eq!(requests.len(), 7);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[1].method, "GET");
    assert_eq!(requests[6].method, "POST");
}

#[tokio::test]
async fn retry_policy_upload_send_create_body() {
    // BE-R2 protocol parity: the create write-reconcile re-sends only on
    // MutationUnknown, at most 4 sends (initial + 3) with 1/2/4 s delays;
    // a definite rejection is never re-sent and never sleeps.
    let h = tcommon::harness_with_api(
        common::Fake::make(vec![
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
        ]),
        tcommon::ObjectFake::new(),
    );
    let error = plan_err(probe(&h, "op-1", &target(""), 100).await);
    assert_eq!(error, DomainError::OutcomeUnknown);
    assert_eq!(*h.delays.lock().unwrap(), vec![1_000, 2_000, 4_000]);
    assert_eq!(
        h.api
            .requests()
            .iter()
            .filter(|request| request.method == "POST")
            .count(),
        4
    );

    let h = tcommon::harness_with_api(
        common::Fake::make(vec![Ok(resp(400, json!({"error": "invalid_argument"})))]),
        tcommon::ObjectFake::new(),
    );
    let error = plan_err(probe(&h, "op-1", &target(""), 100).await);
    assert_eq!(error, DomainError::InvalidInput);
    assert_eq!(h.api.count(), 1);
    assert!(h.delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn upl_i02_create_transport_error_resends_and_succeeds() {
    // TRF-U05 (c): a create whose transport died once is re-sent (after one
    // empty by-name check) and the resumable answer opens exactly one task.
    let h = tcommon::harness_with_api(
        common::Fake::make(vec![
            Err(TransportError),
            Ok(empty_page()),
            Ok(resp(200, probe_resumable_body("task-1"))),
        ]),
        tcommon::ObjectFake::new(),
    );
    let plan = probe(&h, "op-1", &target(""), 100).await.unwrap();
    assert!(matches!(plan, UploadPlan::Whole), "{}", plan_label(&plan));
    assert_eq!(h.up.session_count(), 1, "exactly one task");
    assert_eq!(*h.delays.lock().unwrap(), vec![1_000]);
    let requests = h.api.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[1].method, "GET");
    assert_eq!(requests[2].method, "POST");
    assert_eq!(
        requests[0].body, requests[2].body,
        "the same create is re-sent"
    );
}

#[tokio::test]
async fn lc77_a_create_that_never_left_is_unknown_only_after_a_lost_answer() {
    let lost = |first| {
        tcommon::harness_with_api(
            common::Fake::make(vec![
                Err(first),
                Ok(empty_page()),
                Err(TransportError::NOT_SENT),
                Ok(empty_page()),
                Err(TransportError::NOT_SENT),
                Ok(empty_page()),
                Err(TransportError::NOT_SENT),
            ]),
            tcommon::ObjectFake::new(),
        )
    };
    let h = lost(TransportError);
    let error = plan_err(probe(&h, "op-1", &target(""), 100).await);
    assert_eq!(error, DomainError::OutcomeUnknown);
    assert_eq!(h.api.count(), 7);

    let h = lost(TransportError::NOT_SENT);
    let error = plan_err(probe(&h, "op-1", &target(""), 100).await);
    assert_eq!(error, DomainError::NetworkFailed);
    assert_eq!(h.api.count(), 1, "the engine repeats it later");
}

#[tokio::test]
async fn upl_i02_fresh_probe_confirms_existing_complete_child_by_name() {
    // UPL-PR-6: after an ambiguous create, the fresh probe lists the target
    // folder once; a same-name same-size COMPLETE child confirms instead of
    // creating (no second POST, instant-hit receipt cached).
    let child = json!({"id": "f-child", "kind": "drive#file", "name": "a.bin", "size": "100", "hash": "HASH-1", "phase": "PHASE_TYPE_COMPLETE"});
    let h = tcommon::harness_with_api(
        common::Fake::make(vec![
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
            Ok(resp(200, tcommon::page_body(vec![child], ""))),
        ]),
        tcommon::ObjectFake::new(),
    );
    let error = plan_err(probe(&h, "op-1", &target(""), 100).await);
    assert_eq!(error, DomainError::OutcomeUnknown);
    let plan = probe(&h, "op-1", &target(""), 100).await.unwrap();
    assert!(
        matches!(plan, UploadPlan::InstantHit),
        "{}",
        plan_label(&plan)
    );
    let requests = h.api.requests();
    assert_eq!(requests.len(), 8);
    assert_eq!(
        requests[7].method, "GET",
        "the fresh probe lists, never creates"
    );
    let receipt = commit(&h, "op-1", &target(""), 100).await.unwrap();
    assert_eq!(receipt.remote_entry_id, EntryId("f-child".to_owned()));
    assert_eq!(receipt.final_name, "a.bin");
    assert_eq!(h.api.count(), 8, "the cached receipt answers the commit");
}

#[tokio::test]
async fn upl_pr6_same_name_other_hash_is_not_confirmed() {
    // UPL-PR-6: a same-name same-size file with OTHER content (hash) is never
    // taken for this upload; the fresh probe creates instead.
    let other = json!({"id": "f-other", "kind": "drive#file", "name": "a.bin", "size": "100", "hash": "OTHER", "phase": "PHASE_TYPE_COMPLETE"});
    let h = tcommon::harness_with_api(
        common::Fake::make(vec![
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
            Ok(empty_page()),
            Ok(err_5xx()),
            Ok(resp(200, tcommon::page_body(vec![other], ""))),
            Ok(resp(200, probe_resumable_body("task-2"))),
        ]),
        tcommon::ObjectFake::new(),
    );
    let error = plan_err(probe(&h, "op-1", &target(""), 100).await);
    assert_eq!(error, DomainError::OutcomeUnknown);
    let plan = probe(&h, "op-1", &target(""), 100).await.unwrap();
    assert!(
        !matches!(plan, UploadPlan::InstantHit),
        "{}",
        plan_label(&plan)
    );
    let requests = h.api.requests();
    assert_eq!(requests.len(), 9);
    assert_eq!(
        requests[8].method, "POST",
        "a different file is not this upload"
    );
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
    // TRF-U08 (I-10, resolve-to-official): <= 1 MiB whole; parts use
    // max(1 MiB, ceil(size / 10000)) rounded up to 1 MiB.
    let cases: Vec<(u64, Option<u64>)> = vec![
        (0, None),
        (WHOLE, None),
        (WHOLE + 1, Some(MIB)),
        (40 * MIB, Some(MIB)),
        (10_000 * MIB, Some(MIB)),
        (80_000 * MIB, Some(8 * MIB)),
        (80_001 * MIB, Some(9 * MIB)),
        (100 * 1024 * MIB, Some(11 * MIB)),
    ];
    for (size, expected) in cases {
        let h = harness(vec![probe_resumable_body("task-1")]);
        let plan = probe(&h, "op-1", &target(""), size).await.unwrap();
        match expected {
            None => assert!(matches!(plan, UploadPlan::Whole), "size {size}"),
            Some(part_bytes) => assert!(
                matches!(plan, UploadPlan::Parts { part_bytes: p } if p as u64 == part_bytes),
                "size {size}: got {}",
                plan_label(&plan)
            ),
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
