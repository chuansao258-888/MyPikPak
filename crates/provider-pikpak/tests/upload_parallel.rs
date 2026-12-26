#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod tcommon;

use std::sync::{Arc, Mutex};

use bytes::Bytes;
use common::{Fake, resp, timed};
use mypikpak_core::transfers::ports::{
    MultipartDonePart, UploadMultipartCheckpoint, UploadPlan, UploadRemote,
};
use mypikpak_domain::{error::DomainError, transfers::OperationId};
use mypikpak_provider_pikpak::{
    PikPakUpload,
    transport::{ObjectCredentials, ObjectError, ObjectFuture, ObjectPart, ObjectStorage},
};
use serde_json::json;
use tcommon::harness::{MIB, account};
use tcommon::{counter_handles, entry_body, probe_resumable_body, target, upload_task_body};
use tokio::sync::{Notify, mpsc};

struct GatedObjectStore {
    entered_tx: mpsc::UnboundedSender<u32>,
    release: Arc<Notify>,
    completed_parts: Mutex<Vec<ObjectPart>>,
}

impl ObjectStorage for GatedObjectStore {
    fn put<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _body: Bytes,
    ) -> ObjectFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn initiate<'a>(&'a self, _credentials: &'a ObjectCredentials) -> ObjectFuture<'a, String> {
        Box::pin(async { Ok("upload-id-gated".to_owned()) })
    }

    fn put_part<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _upload_id: &'a str,
        part_number: u32,
        _body: Bytes,
    ) -> ObjectFuture<'a, String> {
        let tx = self.entered_tx.clone();
        let release = Arc::clone(&self.release);
        Box::pin(async move {
            let _ = tx.send(part_number);
            release.notified().await;
            Ok(format!("\"etag-{part_number}\""))
        })
    }

    fn complete<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _upload_id: &'a str,
        parts: Vec<ObjectPart>,
    ) -> ObjectFuture<'a, ()> {
        *self.completed_parts.lock().unwrap() = parts;
        Box::pin(async { Ok(()) })
    }

    fn abort<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _upload_id: &'a str,
    ) -> ObjectFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn session_lock_is_not_held_across_put_part_and_orders_complete_xml() {
    let (entered_tx, mut entered_rx) = mpsc::unbounded_channel();
    let release = Arc::new(Notify::new());
    let object = Arc::new(GatedObjectStore {
        entered_tx,
        release: Arc::clone(&release),
        completed_parts: Mutex::new(Vec::new()),
    });
    let api = Fake::ok(vec![
        resp(200, probe_resumable_body("task-1")),
        resp(200, upload_task_body("PHASE_TYPE_COMPLETE", "file-1")),
        resp(200, entry_body("file-1", "big.bin")),
    ]);
    let (handles, _) = counter_handles();
    let up = PikPakUpload::new(api, Arc::clone(&object), handles);
    let acct = account();
    let tgt = target("");
    let op = OperationId("op-parallel".into());
    let size = 16 * MIB;
    let write = mypikpak_core::transfers::ports::UploadWrite {
        operation: &op,
        target: &tgt,
        size,
        hash: "0123456789ABCDEF0123456789ABCDEF01234567",
    };
    let plan = timed(up.probe_instant(&acct, &write)).await.unwrap();
    assert!(matches!(plan, UploadPlan::Parts { .. }));
    let info = timed(up.init_multipart(&acct, &write)).await.unwrap();

    let payload = Bytes::from(vec![7_u8; 8 * MIB as usize]);
    let f2 = up.put_multipart_part(&acct, &write, &info.session, 2, payload.clone());
    let f1 = up.put_multipart_part(&acct, &write, &info.session, 1, payload);

    let release_task = tokio::spawn(async move {
        let first = entered_rx.recv().await.unwrap();
        let second = entered_rx.recv().await.unwrap();
        assert_ne!(
            first, second,
            "both parts must enter put_part simultaneously"
        );
        release.notify_waiters();
    });

    let (r2, r1) = timed(async { tokio::join!(f2, f1) }).await;
    release_task.await.unwrap();
    let p2 = r2.unwrap();
    let p1 = r1.unwrap();
    // Complete with out-of-order slice [p2, p1]; session BTreeMap must sort ascending.
    let receipt = timed(up.complete_multipart(&acct, &write, &info.session, &[p2, p1]))
        .await
        .unwrap();
    assert_eq!(receipt.remote_entry_id.0, "file-1");

    let recorded = object.completed_parts.lock().unwrap().clone();
    assert_eq!(
        recorded.iter().map(|p| p.part_number).collect::<Vec<_>>(),
        vec![1, 2]
    );
}

#[tokio::test]
async fn resume_multipart_sends_remote_file_id_and_merges_done_parts() {
    struct NoOpObject(Mutex<Vec<ObjectPart>>);
    impl ObjectStorage for NoOpObject {
        fn put<'a>(&'a self, _: &'a ObjectCredentials, _: Bytes) -> ObjectFuture<'a, ()> {
            Box::pin(async { Ok(()) })
        }
        fn initiate<'a>(&'a self, _: &'a ObjectCredentials) -> ObjectFuture<'a, String> {
            panic!("initiate should not be called when resuming an existing upload_id");
        }
        fn put_part<'a>(
            &'a self,
            _: &'a ObjectCredentials,
            upload_id: &'a str,
            part_number: u32,
            _: Bytes,
        ) -> ObjectFuture<'a, String> {
            assert_eq!(upload_id, "uid-saved");
            assert_eq!(part_number, 2);
            Box::pin(async move { Ok("\"etag-2\"".to_owned()) })
        }
        fn complete<'a>(
            &'a self,
            _: &'a ObjectCredentials,
            upload_id: &'a str,
            parts: Vec<ObjectPart>,
        ) -> ObjectFuture<'a, ()> {
            assert_eq!(upload_id, "uid-saved");
            *self.0.lock().unwrap() = parts;
            Box::pin(async { Ok(()) })
        }
        fn abort<'a>(&'a self, _: &'a ObjectCredentials, _: &'a str) -> ObjectFuture<'a, ()> {
            Box::pin(async { Ok(()) })
        }
    }

    let object = Arc::new(NoOpObject(Mutex::new(Vec::new())));
    let api = Fake::ok(vec![
        resp(200, probe_resumable_body("task-resume")),
        resp(200, upload_task_body("PHASE_TYPE_COMPLETE", "rf-1")),
        resp(200, entry_body("rf-1", "resumed.bin")),
    ]);
    let (handles, _) = counter_handles();
    let up = PikPakUpload::new(api.clone(), Arc::clone(&object), handles);
    let acct = account();
    let tgt = target("");
    let op = OperationId("op-resume".into());
    let write = mypikpak_core::transfers::ports::UploadWrite {
        operation: &op,
        target: &tgt,
        size: 16 * MIB,
        hash: "0123456789ABCDEF0123456789ABCDEF01234567",
    };
    let cp = UploadMultipartCheckpoint {
        transfer_id: mypikpak_domain::transfers::TransferId("up-1".into()),
        upload_id: "uid-saved".into(),
        remote_file_id: "rf-1".into(),
        part_bytes: 8 * MIB as usize,
        done_parts: vec![MultipartDonePart {
            part_number: 1,
            etag: "\"etag-1\"".into(),
        }],
    };
    let plan = timed(up.resume_multipart(&acct, &write, &cp))
        .await
        .unwrap();
    assert!(matches!(plan, UploadPlan::Parts { part_bytes } if part_bytes == 8 * MIB as usize));

    let sent_probe = api.requests().into_iter().next().unwrap();
    assert_eq!(
        sent_probe.body.unwrap().get("id"),
        Some(&json!("rf-1")),
        "TRN-10 resume must send remote_file_id"
    );

    let info = timed(up.init_multipart(&acct, &write)).await.unwrap();
    assert_eq!(info.upload_id, "uid-saved");
    let p2 = timed(up.put_multipart_part(
        &acct,
        &write,
        &info.session,
        2,
        Bytes::from(vec![1_u8; 8 * MIB as usize]),
    ))
    .await
    .unwrap();
    let receipt = timed(up.complete_multipart(&acct, &write, &info.session, &[p2]))
        .await
        .unwrap();
    assert_eq!(receipt.remote_entry_id.0, "rf-1");

    let recorded = object.0.lock().unwrap().clone();
    assert_eq!(
        recorded.iter().map(|p| p.part_number).collect::<Vec<_>>(),
        vec![1, 2]
    );
}

#[tokio::test]
async fn complete_invalid_part_order_burns_session_and_rejects_checkpoint() {
    struct InvalidOrderObject;
    impl ObjectStorage for InvalidOrderObject {
        fn put<'a>(&'a self, _: &'a ObjectCredentials, _: Bytes) -> ObjectFuture<'a, ()> {
            Box::pin(async { Ok(()) })
        }
        fn initiate<'a>(&'a self, _: &'a ObjectCredentials) -> ObjectFuture<'a, String> {
            Box::pin(async { Ok("uid-bad".to_owned()) })
        }
        fn put_part<'a>(
            &'a self,
            _: &'a ObjectCredentials,
            _: &'a str,
            part_number: u32,
            _: Bytes,
        ) -> ObjectFuture<'a, String> {
            Box::pin(async move { Ok(format!("\"e-{part_number}\"")) })
        }
        fn complete<'a>(
            &'a self,
            _: &'a ObjectCredentials,
            _: &'a str,
            _: Vec<ObjectPart>,
        ) -> ObjectFuture<'a, ()> {
            Box::pin(async { Err(ObjectError::InvalidPartOrder) })
        }
        fn abort<'a>(&'a self, _: &'a ObjectCredentials, _: &'a str) -> ObjectFuture<'a, ()> {
            Box::pin(async { Ok(()) })
        }
    }

    let api = Fake::ok(vec![resp(200, probe_resumable_body("task-1"))]);
    let (handles, _) = counter_handles();
    let up = PikPakUpload::new(api, Arc::new(InvalidOrderObject), handles);
    let acct = account();
    let tgt = target("");
    let op = OperationId("op-bad".into());
    let write = mypikpak_core::transfers::ports::UploadWrite {
        operation: &op,
        target: &tgt,
        size: 16 * MIB,
        hash: "0123456789ABCDEF0123456789ABCDEF01234567",
    };
    timed(up.probe_instant(&acct, &write)).await.unwrap();
    let info = timed(up.init_multipart(&acct, &write)).await.unwrap();
    let err = timed(up.complete_multipart(&acct, &write, &info.session, &[]))
        .await
        .unwrap_err();
    assert_eq!(err, DomainError::CheckpointRejected);
    assert_eq!(up.session_count(), 0);
}

#[tokio::test]
async fn upl_i04_complete_transport_error_retries_then_confirms() {
    // TRF-U05 (d): the bytes landed; a transport-lost `complete` is re-sent
    // and the task still confirms — never the ambiguous outcome.
    let object = tcommon::ObjectFake::new();
    object.fail_complete(ObjectError::NoResponse);
    let api = Fake::ok(vec![
        resp(200, probe_resumable_body("task-1")),
        resp(200, upload_task_body("PHASE_TYPE_COMPLETE", "f-9")),
        resp(200, entry_body("f-9", "big.bin")),
    ]);
    let h = tcommon::harness_with_api(api, object);
    let acct = account();
    let tgt = target("");
    let op = OperationId("op-retry-complete".into());
    let write = mypikpak_core::transfers::ports::UploadWrite {
        operation: &op,
        target: &tgt,
        size: 16 * MIB,
        hash: "0123456789ABCDEF0123456789ABCDEF01234567",
    };
    let plan = timed(h.up.probe_instant(&acct, &write)).await.unwrap();
    assert!(matches!(plan, UploadPlan::Parts { .. }));
    let info = timed(h.up.init_multipart(&acct, &write)).await.unwrap();
    let part = timed(h.up.put_multipart_part(
        &acct,
        &write,
        &info.session,
        1,
        Bytes::from(vec![3_u8; 8 * MIB as usize]),
    ))
    .await
    .unwrap();
    let receipt = timed(h.up.complete_multipart(&acct, &write, &info.session, &[part]))
        .await
        .unwrap();
    assert_eq!(receipt.remote_entry_id.0, "f-9");
    assert_eq!(receipt.final_name, "big.bin");
    let completes = h
        .object
        .events()
        .iter()
        .filter(|event| matches!(event, tcommon::ObjectEvent::Complete { .. }))
        .count();
    assert_eq!(completes, 2, "one lost answer, one re-send, no more");
    assert_eq!(*h.delays.lock().unwrap(), vec![1_000, 300]);
    assert_eq!(h.api.count(), 3);
}

#[tokio::test]
async fn retry_policy_upload_complete_resend() {
    // BE-R2 protocol parity: a fate-unknown complete is re-sent at most 3
    // times total (initial + 2) with 1/2 s delays; a definite OSS rejection
    // is never re-sent.
    let object = tcommon::ObjectFake::new();
    object.fail_complete(ObjectError::NoResponse);
    object.fail_complete(ObjectError::NoResponse);
    object.fail_complete(ObjectError::NoResponse);
    let api = Fake::ok(vec![resp(200, probe_resumable_body("task-1"))]);
    let h = tcommon::harness_with_api(api, object);
    let acct = account();
    let tgt = target("");
    let op = OperationId("op-policy-complete".into());
    let write = mypikpak_core::transfers::ports::UploadWrite {
        operation: &op,
        target: &tgt,
        size: 16 * MIB,
        hash: "0123456789ABCDEF0123456789ABCDEF01234567",
    };
    timed(h.up.probe_instant(&acct, &write)).await.unwrap();
    let info = timed(h.up.init_multipart(&acct, &write)).await.unwrap();
    let part = timed(h.up.put_multipart_part(
        &acct,
        &write,
        &info.session,
        1,
        Bytes::from(vec![3_u8; 8 * MIB as usize]),
    ))
    .await
    .unwrap();
    let error = timed(h.up.complete_multipart(&acct, &write, &info.session, &[part]))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::OutcomeUnknown);
    let completes = h
        .object
        .events()
        .iter()
        .filter(|event| matches!(event, tcommon::ObjectEvent::Complete { .. }))
        .count();
    assert_eq!(completes, 3, "initial send + two re-sends");
    assert_eq!(*h.delays.lock().unwrap(), vec![1_000, 2_000]);
    assert_eq!(h.api.count(), 1, "a lost complete never polls the task");

    let object = tcommon::ObjectFake::new();
    object.fail_complete(ObjectError::Status(403));
    let api = Fake::ok(vec![resp(200, probe_resumable_body("task-1"))]);
    let h = tcommon::harness_with_api(api, object);
    timed(h.up.probe_instant(&acct, &write)).await.unwrap();
    let info = timed(h.up.init_multipart(&acct, &write)).await.unwrap();
    let part = timed(h.up.put_multipart_part(
        &acct,
        &write,
        &info.session,
        1,
        Bytes::from(vec![3_u8; 8 * MIB as usize]),
    ))
    .await
    .unwrap();
    let error = timed(h.up.complete_multipart(&acct, &write, &info.session, &[part]))
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::OutcomeUnknown);
    let completes = h
        .object
        .events()
        .iter()
        .filter(|event| matches!(event, tcommon::ObjectEvent::Complete { .. }))
        .count();
    assert_eq!(completes, 1, "a definite rejection is never re-sent");
    assert!(h.delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn upl_i04_no_such_upload_after_complete_queries_the_task() {
    // TRF-U05 (d): OSS answers `NoSuchUpload` after the merge already landed;
    // the task query confirms instead of burning the session.
    let object = tcommon::ObjectFake::new();
    object.fail_complete(ObjectError::NoSuchUpload);
    let api = Fake::ok(vec![
        resp(200, probe_resumable_body("task-1")),
        resp(200, upload_task_body("PHASE_TYPE_COMPLETE", "f-9")),
        resp(200, entry_body("f-9", "big.bin")),
    ]);
    let h = tcommon::harness_with_api(api, object);
    let acct = account();
    let tgt = target("");
    let op = OperationId("op-no-such-upload".into());
    let write = mypikpak_core::transfers::ports::UploadWrite {
        operation: &op,
        target: &tgt,
        size: 16 * MIB,
        hash: "0123456789ABCDEF0123456789ABCDEF01234567",
    };
    timed(h.up.probe_instant(&acct, &write)).await.unwrap();
    let info = timed(h.up.init_multipart(&acct, &write)).await.unwrap();
    let part = timed(h.up.put_multipart_part(
        &acct,
        &write,
        &info.session,
        1,
        Bytes::from(vec![3_u8; 8 * MIB as usize]),
    ))
    .await
    .unwrap();
    let receipt = timed(h.up.complete_multipart(&acct, &write, &info.session, &[part]))
        .await
        .unwrap();
    assert_eq!(receipt.remote_entry_id.0, "f-9");
    assert!(
        !h.object
            .events()
            .iter()
            .any(|event| matches!(event, tcommon::ObjectEvent::Abort { .. })),
        "the settled upload is never aborted"
    );
}
