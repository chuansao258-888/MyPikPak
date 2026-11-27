mod common;
mod tcommon;

use common::{Fake, resp, timed};
use mypikpak_core::transfers::ports::UploadResult;
use mypikpak_core::transfers::ports::{UploadPart, UploadRemote, UploadWrite};
use mypikpak_domain::{error::DomainError, transfers::OperationId};
use std::sync::Arc;
use tcommon::harness::{MIB, account};
use tcommon::{
    ObjectError, ObjectFake, entry_body, harness, harness_with_object, part, probe,
    probe_resumable_body, result, target, upload_task_body,
};

const SIZE: u64 = 10 * MIB;

#[tokio::test]
async fn result_without_session_is_unknown_never_absent() {
    // PV-26: after a restart the adapter can prove nothing.
    let h = harness(vec![]);
    let outcome = result(&h, "op-never").await;
    assert_eq!(outcome, UploadResult::Unknown);
    assert_eq!(h.api.count(), 0);
}

#[tokio::test]
async fn result_before_complete_is_absent() {
    // PV-26: the session probed but no part/complete advanced the
    // upload: the original operation provably did not complete.
    let h = harness(vec![probe_resumable_body("task-1")]);
    let tgt = target("");
    probe(&h, "op-1", &tgt, SIZE).await.unwrap();
    part(&h, "op-1", &tgt, SIZE, 0, 4 * MIB as usize, None, false)
        .await
        .unwrap();
    assert_eq!(result(&h, "op-1").await, UploadResult::Absent);
    assert_eq!(h.api.count(), 1, "Absent needs no server round-trip");
    // A session that never even had a part lands the same way.
    let h = harness(vec![probe_resumable_body("task-1")]);
    probe(&h, "op-2", &tgt, SIZE).await.unwrap();
    assert_eq!(result(&h, "op-2").await, UploadResult::Absent);
}

#[tokio::test]
async fn result_after_complete_polls_once() {
    // PV-26: complete was sent but not confirmed: one CLD-03 query
    // settles into Confirmed / Failed{retryable} / Unknown.
    let cases: Vec<(serde_json::Value, UploadResult)> = vec![
        (
            upload_task_body("PHASE_TYPE_COMPLETE", "f-9"),
            UploadResult::Confirmed(mypikpak_domain::transfers::UploadReceipt {
                remote_entry_id: mypikpak_domain::drive::EntryId("f-9".to_owned()),
                final_name: "a.bin".to_owned(),
            }),
        ),
        (
            upload_task_body("PHASE_TYPE_ERROR", ""),
            UploadResult::Failed { retryable: true },
        ),
        (
            upload_task_body("PHASE_TYPE_RUNNING", ""),
            UploadResult::Unknown,
        ),
        (
            upload_task_body("PHASE_TYPE_UNKNOW", ""),
            UploadResult::Unknown,
        ),
    ];
    for (task, expected) in cases {
        let label = format!("{task:?}");
        let object = ObjectFake::new();
        // Force the completed-but-unconfirmed state: the `complete`
        // call itself fails after the flag is set.
        object.fail_complete(ObjectError::NoResponse);
        let mut bodies = vec![probe_resumable_body("task-1"), task];
        if matches!(expected, UploadResult::Confirmed(_)) {
            bodies.push(entry_body("f-9", "a.bin"));
        }
        let api = Fake::ok(bodies.into_iter().map(|body| resp(200, body)).collect());
        let (_delays, sleeper) = common::clocked();
        let (handles, _counter) = tcommon::counter_handles();
        let up = tcommon::Uploader::with_sleeper(api.clone(), Arc::new(object), handles, sleeper);
        let tgt = target("");
        let operation = OperationId("op-1".to_owned());
        let write = UploadWrite {
            operation: &operation,
            target: &tgt,
            size: SIZE,
            hash: "hash-1",
        };
        let account = account();
        timed(up.probe_instant(&account, &write)).await.unwrap();
        let steps = [
            (0, 4 * MIB as usize, false),
            (4 * MIB, 4 * MIB as usize, false),
            (8 * MIB, 2 * MIB as usize, true),
        ];
        for (offset, len, last) in steps {
            let session = (offset > 0).then_some("handle-0");
            let outcome = timed(up.upload_part(
                &account,
                &write,
                UploadPart {
                    offset,
                    bytes: tcommon::harness::bytes(len).into(),
                    session,
                    last,
                    part_number: None,
                },
            ))
            .await;
            if last {
                // the scripted `complete` failure leaves the session
                // completed-but-unconfirmed
                assert_eq!(outcome.unwrap_err(), DomainError::OutcomeUnknown);
            } else {
                outcome.unwrap();
            }
        }
        let before = api.count();
        let got = timed(up.get_upload_result(&account, &operation))
            .await
            .unwrap();
        assert_eq!(got, expected, "task body {label}");
        assert_eq!(
            api.count() - before,
            if matches!(expected, UploadResult::Confirmed(_)) {
                2
            } else {
                1
            },
            "PV-26: exactly one CLD-03 query (+ the entry read on success)"
        );
    }
}

#[tokio::test]
async fn poll_timeout_is_outcome_unknown_after_10_minutes() {
    // PV-24: the upload poll keeps the 1 s..5 s backoff (PV-08) with a
    // registered 10-minute budget; expiry is the ambiguous outcome.
    let mut bodies = vec![probe_resumable_body("task-1")];
    // 1 initial read + one read after each recorded sleep until the fake
    // sleeper's accumulated delay reaches 600_000 ms.
    for _ in 0..123 {
        bodies.push(upload_task_body("PHASE_TYPE_RUNNING", ""));
    }
    let h = harness(bodies);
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
    let outcome = part(
        &h,
        "op-1",
        &tgt,
        SIZE,
        8 * MIB,
        2 * MIB as usize,
        Some("handle-0"),
        true,
    )
    .await;
    assert_eq!(outcome.unwrap_err(), DomainError::OutcomeUnknown);
    let delays = h.delays.lock().unwrap();
    let total: u64 = delays.iter().sum();
    assert_eq!(
        total, 600_000,
        "the poll burns exactly the registered budget"
    );
    assert!(
        delays.iter().all(|delay| (1_000..=5_000).contains(delay)),
        "backoff stays within 1 s..5 s"
    );
    assert_eq!(
        h.api.count(),
        1 + delays.len() + 1,
        "one read before each sleep"
    );
}

#[tokio::test]
async fn complete_failure_is_outcome_unknown() {
    // PV-25: once complete is sent, every failure is the ambiguous outcome.
    for error in [
        ObjectError::Status(500),
        ObjectError::NoResponse,
        ObjectError::Status(403),
    ] {
        let object = ObjectFake::new();
        object.fail_complete(error);
        let h = harness_with_object(vec![probe_resumable_body("task-1")], object);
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
        let outcome = part(
            &h,
            "op-1",
            &tgt,
            SIZE,
            8 * MIB,
            2 * MIB as usize,
            Some("handle-0"),
            true,
        )
        .await;
        assert_eq!(
            outcome.unwrap_err(),
            DomainError::OutcomeUnknown,
            "{error:?}"
        );
        assert_eq!(
            h.api.count(),
            1,
            "{error:?}: a failed complete never starts the poll"
        );
    }
}
