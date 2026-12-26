#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod tcommon;

use common::resp;
use mypikpak_core::transfers::ports::{UploadPlan, UploadResult};
use mypikpak_domain::{drive::EntryId, error::DomainError};
use mypikpak_provider_pikpak::TransportError;
use tcommon::harness::{bytes, whole};
use tcommon::{
    ObjectError, ObjectEvent, ObjectFake, entry_body, harness, harness_with_object, probe,
    probe_resumable_body, result, target, upload_task_body,
};

#[tokio::test]
async fn whole_upload_puts_polls_and_reads_the_entry() {
    // TRN-11 ①: single PUT, then CLD-03 poll to COMPLETE, then the
    // entry read yields the final-name receipt.
    let h = harness(vec![
        probe_resumable_body("task-1"),
        upload_task_body("PHASE_TYPE_RUNNING", ""),
        upload_task_body("PHASE_TYPE_COMPLETE", "f-9"),
        entry_body("f-9", "a (1).bin"),
    ]);
    let tgt = target("");
    probe(&h, "op-1", &tgt, 3).await.unwrap();
    let receipt = whole(&h, "op-1", &tgt, 3, bytes(3)).await.unwrap();
    assert_eq!(receipt.remote_entry_id, EntryId("f-9".to_owned()));
    assert_eq!(
        receipt.final_name, "a (1).bin",
        "the server's final name wins"
    );
    assert_eq!(
        h.object.events(),
        vec![ObjectEvent::Put {
            bucket: "bucket-1".to_owned(),
            len: 3
        }]
    );
    let requests = h.api.requests();
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[1].segments, vec!["task-1".to_owned()]);
    assert_eq!(requests[3].segments, vec!["f-9".to_owned()]);
    assert_eq!(*h.delays.lock().unwrap(), vec![300, 600]);
    match result(&h, "op-1").await {
        UploadResult::Confirmed(cached) => assert_eq!(cached, receipt),
        other => panic!("expected Confirmed, got {other:?}"),
    }
    assert_eq!(h.api.count(), 4, "the cached receipt answers reconcile");
}

#[tokio::test]
async fn whole_put_failure_before_response_is_retryable_by_core() {
    // PV-25: the whole PUT failure is definite for a retry either way;
    // no task poll may start.
    for error in [ObjectError::NoResponse, ObjectError::Status(503)] {
        let object = ObjectFake::new();
        object.fail_put(error.clone());
        let h = harness_with_object(vec![probe_resumable_body("task-1")], object);
        let tgt = target("");
        probe(&h, "op-1", &tgt, 3).await.unwrap();
        let outcome = whole(&h, "op-1", &tgt, 3, bytes(3)).await;
        assert_eq!(
            outcome.unwrap_err(),
            DomainError::NetworkFailed,
            "{error:?}"
        );
        assert_eq!(
            h.api.count(),
            1,
            "{error:?}: a failed PUT never polls the task"
        );
    }
}

#[tokio::test]
async fn result_after_unanswered_whole_put_polls_the_task() {
    // PV-30: a whole PUT that left without an answer may have landed;
    // reconcile must query the task once instead of answering `Absent`.
    let object = ObjectFake::new();
    object.fail_put(ObjectError::NoResponse);
    let h = harness_with_object(
        vec![
            probe_resumable_body("task-1"),
            upload_task_body("PHASE_TYPE_RUNNING", ""),
        ],
        object,
    );
    let tgt = target("");
    probe(&h, "op-1", &tgt, 3).await.unwrap();
    let error = whole(&h, "op-1", &tgt, 3, bytes(3)).await.unwrap_err();
    assert_eq!(error, DomainError::NetworkFailed);
    assert_eq!(result(&h, "op-1").await, UploadResult::Unknown);
    assert_eq!(
        h.api.count(),
        2,
        "PV-30: exactly one task query, never a bare `Absent`"
    );
}

#[tokio::test]
async fn definite_4xx_whole_put_is_absent() {
    // UPL-PR-11 / PV-30: a definite 400 whole PUT is `FileFailed` and clears
    // the attempted flag; nothing landed, so reconcile may answer `Absent`
    // again and the session stays usable.
    let object = ObjectFake::new();
    object.fail_put(ObjectError::Status(400));
    let h = harness_with_object(vec![probe_resumable_body("task-1")], object);
    let tgt = target("");
    probe(&h, "op-1", &tgt, 3).await.unwrap();
    let error = whole(&h, "op-1", &tgt, 3, bytes(3)).await.unwrap_err();
    assert_eq!(error, DomainError::FileFailed);
    assert_eq!(result(&h, "op-1").await, UploadResult::Absent);
    assert_eq!(h.api.count(), 1, "the definite failure needs no task query");
    // A retry of the same operation still works through the session.
    probe(&h, "op-1", &tgt, 3).await.unwrap();
    assert_eq!(h.api.count(), 1);
}

#[tokio::test]
async fn upl_i01_whole_put_ambiguous_then_task_complete_does_not_reput() {
    // TRF-U05 (a): a PUT that left without an answer may have landed; the
    // next `upload_whole` settles by one task query instead of re-PUTting.
    let object = ObjectFake::new();
    object.fail_put(ObjectError::NoResponse);
    let h = harness_with_object(
        vec![
            probe_resumable_body("task-1"),
            upload_task_body("PHASE_TYPE_COMPLETE", "f-9"),
            entry_body("f-9", "a (1).bin"),
        ],
        object,
    );
    let tgt = target("");
    probe(&h, "op-1", &tgt, 3).await.unwrap();
    let error = whole(&h, "op-1", &tgt, 3, bytes(3)).await.unwrap_err();
    assert_eq!(error, DomainError::NetworkFailed);
    assert_eq!(h.api.count(), 1, "the failed PUT itself never polls");
    let receipt = whole(&h, "op-1", &tgt, 3, bytes(3)).await.unwrap();
    assert_eq!(receipt.remote_entry_id, EntryId("f-9".to_owned()));
    assert_eq!(
        h.object.events(),
        vec![ObjectEvent::Put {
            bucket: "bucket-1".to_owned(),
            len: 3
        }],
        "the ambiguous PUT is confirmed, never re-sent"
    );
    assert_eq!(h.api.count(), 3, "one task query plus the entry read");
}

#[tokio::test]
async fn upl_i05_whole_put_403_burns_session_and_reprobes() {
    // TRF-U05 (g): a 403 (dead STS) burns the session; core's re-probe
    // creates fresh (after one by-name check) and the upload then completes.
    let object = ObjectFake::new();
    object.fail_put(ObjectError::Status(403));
    let h = harness_with_object(
        vec![
            probe_resumable_body("task-1"),
            tcommon::page_body(vec![], ""),
            probe_resumable_body("task-1"),
            upload_task_body("PHASE_TYPE_COMPLETE", "f-9"),
            entry_body("f-9", "a.bin"),
        ],
        object,
    );
    let tgt = target("");
    probe(&h, "op-1", &tgt, 3).await.unwrap();
    let error = whole(&h, "op-1", &tgt, 3, bytes(3)).await.unwrap_err();
    assert_eq!(error, DomainError::CheckpointRejected);
    assert_eq!(h.up.session_count(), 0, "the dead credentials are burned");
    // Core re-probes once: the ambiguous marker asks one list first (empty),
    // then a fresh create goes out.
    let plan = probe(&h, "op-1", &tgt, 3).await.unwrap();
    assert!(
        matches!(plan, UploadPlan::Whole),
        "{}",
        tcommon::plan_label(&plan)
    );
    let receipt = whole(&h, "op-1", &tgt, 3, bytes(3)).await.unwrap();
    assert_eq!(receipt.remote_entry_id, EntryId("f-9".to_owned()));
    let puts = h
        .object
        .events()
        .iter()
        .filter(|event| matches!(event, ObjectEvent::Put { .. }))
        .count();
    assert_eq!(puts, 2, "one rejected PUT, one accepted PUT");
    assert_eq!(h.api.count(), 5);
}

#[tokio::test]
async fn upl_i04_poll_transient_errors_keep_polling() {
    // TRF-U05 (e): a transport-lost task read is transient — the poll keeps
    // burning its budget and the upload still confirms.
    let api = common::Fake::make(vec![
        Ok(resp(200, probe_resumable_body("task-1"))),
        Err(TransportError),
        Err(TransportError),
        Err(TransportError),
        Ok(resp(200, upload_task_body("PHASE_TYPE_RUNNING", ""))),
        Ok(resp(200, upload_task_body("PHASE_TYPE_COMPLETE", "f-9"))),
        Ok(resp(200, entry_body("f-9", "a.bin"))),
    ]);
    let h = tcommon::harness_with_api(api, ObjectFake::new());
    let tgt = target("");
    probe(&h, "op-1", &tgt, 3).await.unwrap();
    let receipt = whole(&h, "op-1", &tgt, 3, bytes(3)).await.unwrap();
    assert_eq!(receipt.remote_entry_id, EntryId("f-9".to_owned()));
    assert_eq!(h.api.count(), 7, "the lost reads keep the poll alive");
}
