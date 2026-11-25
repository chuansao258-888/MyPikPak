mod common;
mod tcommon;

use mypikpak_core::transfers::ports::UploadResult;
use mypikpak_domain::{drive::EntryId, error::DomainError};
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
    assert_eq!(*h.delays.lock().unwrap(), vec![1_000]);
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
        object.fail_put(error);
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
    // PV-30: a definite 4xx on the whole PUT clears the attempted flag;
    // nothing landed, so reconcile may answer `Absent` again.
    let object = ObjectFake::new();
    object.fail_put(ObjectError::Status(403));
    let h = harness_with_object(vec![probe_resumable_body("task-1")], object);
    let tgt = target("");
    probe(&h, "op-1", &tgt, 3).await.unwrap();
    let error = whole(&h, "op-1", &tgt, 3, bytes(3)).await.unwrap_err();
    assert_eq!(error, DomainError::NetworkFailed);
    assert_eq!(result(&h, "op-1").await, UploadResult::Absent);
    assert_eq!(h.api.count(), 1, "the definite failure needs no task query");
    // A retry of the same operation still works through the session.
    probe(&h, "op-1", &tgt, 3).await.unwrap();
    assert_eq!(h.api.count(), 1);
}
