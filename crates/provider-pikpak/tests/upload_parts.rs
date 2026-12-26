#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod tcommon;

use mypikpak_core::transfers::ports::{UploadPlan, UploadResult};
use mypikpak_domain::{drive::EntryId, error::DomainError};
use tcommon::harness::MIB;
use tcommon::{
    ObjectError, ObjectEvent, ObjectFake, entry_body, harness, harness_with_object, part,
    plan_label, probe, probe_resumable_body, result, target, upload_task_body,
};

const SIZE: u64 = 10 * MIB;

#[tokio::test]
async fn parts_in_order_with_same_session() {
    // PV-24: strict order, same session handle, same uploadId, parts
    // numbered from 1.
    let h = harness(vec![
        probe_resumable_body("task-1"),
        upload_task_body("PHASE_TYPE_COMPLETE", "f-9"),
        entry_body("f-9", "a.bin"),
    ]);
    let tgt = target("");
    let plan = probe(&h, "op-1", &tgt, SIZE).await.unwrap();
    let part_bytes = match plan {
        UploadPlan::Parts { part_bytes } => part_bytes as u64,
        other => panic!("expected Parts, got {}", plan_label(&other)),
    };
    // TRF-U08 (I-10): part size follows the official `max(1 MiB,
    // ceil(size / 10000))` aligned to 1 MiB — a 10 MiB file parts at 1 MiB.
    assert_eq!(part_bytes, MIB);
    let (session1, next1, receipt1) =
        part(&h, "op-1", &tgt, SIZE, 0, 4 * MIB as usize, None, false)
            .await
            .unwrap();
    assert_eq!((next1, receipt1), (4 * MIB, None));
    let (session2, next2, receipt2) = part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        4 * MIB,
        4 * MIB as usize,
        Some(&session1),
        false,
    )
    .await
    .unwrap();
    assert_eq!(
        (session2.as_str(), next2, receipt2),
        (session1.as_str(), 8 * MIB, None)
    );
    let (session3, next3, receipt3) = part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        8 * MIB,
        2 * MIB as usize,
        Some(&session1),
        true,
    )
    .await
    .unwrap();
    assert_eq!(session3, session1);
    assert_eq!(next3, SIZE);
    let receipt = receipt3.unwrap();
    assert_eq!(receipt.remote_entry_id, EntryId("f-9".to_owned()));
    let events = h.object.events();
    assert_eq!(events.len(), 5, "initiate + 3 parts + complete");
    let upload_ids: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            ObjectEvent::Part { upload_id, .. } | ObjectEvent::Complete { upload_id, .. } => {
                Some(upload_id.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(upload_ids, vec!["upload-id-1"; 4]);
    let numbers: Vec<u32> = events
        .iter()
        .filter_map(|event| match event {
            ObjectEvent::Part { part_number, .. } => Some(*part_number),
            _ => None,
        })
        .collect();
    assert_eq!(numbers, vec![1, 2, 3]);
}

#[tokio::test]
async fn part_out_of_order_is_checkpoint_rejected() {
    let h = harness(vec![probe_resumable_body("task-1")]);
    let tgt = target("");
    probe(&h, "op-1", &tgt, SIZE).await.unwrap();
    let (session, _, _) = part(&h, "op-1", &tgt, SIZE, 0, 4 * MIB as usize, None, false)
        .await
        .unwrap();
    let error = part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        8 * MIB,
        2 * MIB as usize,
        Some(&session),
        true,
    )
    .await
    .unwrap_err();
    assert_eq!(
        error,
        DomainError::CheckpointRejected,
        "PV-24: order is strict"
    );
    assert_eq!(h.up.session_count(), 0, "the mismatched session is burned");
    assert!(
        h.object
            .events()
            .iter()
            .any(|event| matches!(event, ObjectEvent::Abort { .. }))
    );
}

#[tokio::test]
async fn same_offset_replay_returns_the_same_result() {
    // PV-24: core retried the same offset after a lost checkpoint ack;
    // the recorded result is returned without a new part request.
    let h = harness(vec![probe_resumable_body("task-1")]);
    let tgt = target("");
    probe(&h, "op-1", &tgt, SIZE).await.unwrap();
    let (session, next, _) = part(&h, "op-1", &tgt, SIZE, 0, 4 * MIB as usize, None, false)
        .await
        .unwrap();
    let (session2, next2, receipt2) = part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        0,
        4 * MIB as usize,
        Some(&session),
        false,
    )
    .await
    .unwrap();
    assert_eq!((session2, next2, receipt2), (session, next, None));
    let parts = h
        .object
        .events()
        .iter()
        .filter(|event| matches!(event, ObjectEvent::Part { .. }))
        .count();
    assert_eq!(parts, 1, "the replay never touches object storage");
}

#[tokio::test]
async fn last_part_completes_polls_and_returns_receipt() {
    let h = harness(vec![
        probe_resumable_body("task-1"),
        upload_task_body("PHASE_TYPE_RUNNING", ""),
        upload_task_body("PHASE_TYPE_COMPLETE", "f-9"),
        entry_body("f-9", "a.bin"),
    ]);
    let tgt = target("");
    probe(&h, "op-1", &tgt, SIZE).await.unwrap();
    part(&h, "op-1", &tgt, SIZE, 0, 4 * MIB as usize, None, false)
        .await
        .unwrap();
    part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        4 * MIB,
        4 * MIB as usize,
        Some("handle-0"),
        false,
    )
    .await
    .unwrap();
    let (_, next, Some(receipt)) = part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        8 * MIB,
        2 * MIB as usize,
        Some("handle-0"),
        true,
    )
    .await
    .unwrap() else {
        panic!("the last part must carry the receipt");
    };
    assert_eq!(next, SIZE);
    assert_eq!(receipt.final_name, "a.bin");
    let events = h.object.events();
    let complete_index = events
        .iter()
        .position(|event| matches!(event, ObjectEvent::Complete { parts, .. } if parts.len() == 3))
        .expect("complete after the last part with all three etags");
    let last_part_index = events
        .iter()
        .rposition(|event| matches!(event, ObjectEvent::Part { .. }))
        .unwrap();
    assert_eq!(complete_index, last_part_index + 1);
    assert_eq!(*h.delays.lock().unwrap(), vec![300, 600]);
    // The receipt is cached for reconcile without new requests.
    let before = h.api.count();
    match result(&h, "op-1").await {
        UploadResult::Confirmed(cached) => assert_eq!(cached, receipt),
        other => panic!("expected Confirmed, got {other:?}"),
    }
    assert_eq!(h.api.count(), before);
}

#[tokio::test]
async fn unknown_session_is_checkpoint_rejected() {
    // PV-24: after a restart the remembered handle means nothing; core
    // must start the file fresh.
    let h = harness(vec![probe_resumable_body("task-1")]);
    let tgt = target("");
    probe(&h, "op-1", &tgt, SIZE).await.unwrap();
    let error = part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        0,
        4 * MIB as usize,
        Some("ghost-handle"),
        false,
    )
    .await
    .unwrap_err();
    assert_eq!(error, DomainError::CheckpointRejected);
    assert!(
        h.object.events().is_empty(),
        "a ghost handle never reaches object storage"
    );
}

#[tokio::test]
async fn foreign_handle_is_checkpoint_rejected_and_keeps_the_foreign_session() {
    // PV-31: a checkpoint handle is bound to its account+operation.
    // Using another operation's handle is rejected, and the foreign
    // session survives untouched.
    let h = harness(vec![
        probe_resumable_body("task-a"),
        probe_resumable_body("task-b"),
    ]);
    let tgt = target("");
    probe(&h, "op-1", &tgt, SIZE).await.unwrap();
    probe(&h, "op-2", &tgt, SIZE).await.unwrap();
    // op-2 carries op-1's handle (`handle-0`).
    let error = part(
        &h,
        "op-2",
        &tgt,
        SIZE,
        0,
        4 * MIB as usize,
        Some("handle-0"),
        false,
    )
    .await
    .unwrap_err();
    assert_eq!(error, DomainError::CheckpointRejected);
    assert_eq!(h.up.session_count(), 2, "neither session was burned");
    assert!(
        h.object
            .events()
            .iter()
            .all(|event| !matches!(event, ObjectEvent::Abort { .. })),
        "a refused foreign handle must not abort the foreign upload"
    );
    // Both sessions are still usable through their own handles.
    part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        0,
        4 * MIB as usize,
        Some("handle-0"),
        false,
    )
    .await
    .unwrap();
    part(
        &h,
        "op-2",
        &tgt,
        SIZE,
        0,
        4 * MIB as usize,
        Some("handle-1"),
        false,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn expired_credentials_are_checkpoint_rejected() {
    // PV-24: temporary credentials are in-memory only; a 403 from the
    // object plane burns the session so core re-probes for fresh ones.
    let object = ObjectFake::new();
    object.fail_part(ObjectError::Status(403));
    let h = harness_with_object(vec![probe_resumable_body("task-1")], object);
    let tgt = target("");
    probe(&h, "op-1", &tgt, SIZE).await.unwrap();
    let error = part(&h, "op-1", &tgt, SIZE, 0, 4 * MIB as usize, None, false)
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::CheckpointRejected);
    assert_eq!(h.up.session_count(), 0);
    assert!(
        h.object
            .events()
            .iter()
            .any(|event| matches!(event, ObjectEvent::Abort { .. }))
    );
}

#[tokio::test]
async fn credentials_are_cleared_after_the_receipt() {
    // PV-31: the receipt retires the STS credentials and the uploadId;
    // a later session burn can no longer abort anything.
    let h = harness(vec![
        probe_resumable_body("task-1"),
        upload_task_body("PHASE_TYPE_COMPLETE", "f-9"),
        entry_body("f-9", "a.bin"),
    ]);
    let tgt = target("");
    probe(&h, "op-1", &tgt, SIZE).await.unwrap();
    part(&h, "op-1", &tgt, SIZE, 0, 4 * MIB as usize, None, false)
        .await
        .unwrap();
    part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        4 * MIB,
        4 * MIB as usize,
        Some("handle-0"),
        false,
    )
    .await
    .unwrap();
    part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        8 * MIB,
        2 * MIB as usize,
        Some("handle-0"),
        true,
    )
    .await
    .unwrap();
    // Replay still answers from the recorded result.
    let (session, next, receipt) = part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        8 * MIB,
        2 * MIB as usize,
        Some("handle-0"),
        true,
    )
    .await
    .unwrap();
    assert_eq!((session.as_str(), next), ("handle-0", SIZE));
    assert!(receipt.is_some());
    // The receipt answers reconcile without any request…
    let before = h.api.count();
    match result(&h, "op-1").await {
        UploadResult::Confirmed(_) => {}
        other => panic!("expected Confirmed, got {other:?}"),
    }
    assert_eq!(h.api.count(), before);
    // …and a misordered request now burns the session WITHOUT any
    // abort: the uploadId is gone with the receipt.
    let error = part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        0,
        4 * MIB as usize,
        Some("handle-0"),
        false,
    )
    .await
    .unwrap_err();
    assert_eq!(error, DomainError::CheckpointRejected);
    assert!(
        h.object
            .events()
            .iter()
            .all(|event| !matches!(event, ObjectEvent::Abort { .. })),
        "credentials and uploadId do not outlive the receipt"
    );
}

#[tokio::test]
async fn abort_is_best_effort() {
    // PV-25: a failing abort changes nothing about the rejection.
    let object = ObjectFake::new();
    object.fail_abort(ObjectError::Status(500));
    let h = harness_with_object(vec![probe_resumable_body("task-1")], object);
    let tgt = target("");
    probe(&h, "op-1", &tgt, SIZE).await.unwrap();
    let (session, _, _) = part(&h, "op-1", &tgt, SIZE, 0, 4 * MIB as usize, None, false)
        .await
        .unwrap();
    let error = part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        8 * MIB,
        2 * MIB as usize,
        Some(&session),
        true,
    )
    .await
    .unwrap_err();
    assert_eq!(error, DomainError::CheckpointRejected);
    assert!(
        h.object.events().iter().any(
            |event| matches!(event, ObjectEvent::Abort { upload_id } if upload_id == "upload-id-1")
        ),
        "the burned multipart upload is aborted best-effort"
    );
    assert_eq!(h.up.session_count(), 0);
}
