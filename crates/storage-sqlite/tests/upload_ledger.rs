#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::{
    ledger::{
        IssueOutcome, OperationKind, Submission, SubmissionStatus, ports::SubmissionLedgerStore,
    },
    transfers::ports::{InsertOutcome, StorageError, TransferStore},
};
use mypikpak_domain::{
    drive::EntryId,
    transfers::{
        OperationId, PrivatePath, SourceFingerprint, SourceGrantId, TransferId,
        TransferRequestRecord, TransferState, UploadAdmission, UploadAdmissionItem,
        UploadCandidate, UploadCandidateKind, UploadId, UploadReceipt, UploadTaskRecord,
    },
};
use mypikpak_storage_sqlite::SqliteTransferStore;

fn batch() -> (TransferRequestRecord, UploadAdmission, UploadTaskRecord) {
    let record = UploadTaskRecord {
        transfer_id: TransferId("test-upload".into()),
        account: "test-account".into(),
        request_id: "test-request".into(),
        item_key: "test-grant:0".into(),
        grant_id: SourceGrantId("test-grant".into()),
        source: PrivatePath("test-private-source".into()),
        fingerprint: SourceFingerprint {
            size_bytes: 9,
            modified_at_unix_ms: 1,
            identity: Some("test-private-identity".into()),
            content_hash: None,
        },
        target: None,
        target_label: "根目录".into(),
        relative_dir: "source".into(),
        name: "sample.bin".into(),
        operation: OperationId("test-operation".into()),
        state: TransferState::Queued,
        bytes: 0,
        attempt: 0,
        error: None,
        created_at: 1,
        completed_at: None,
        receipt: None,
        needs_reprobe: false,
        create_issued: false,
        remote_file_id: None,
        remote_task_id: None,
    };
    let request = TransferRequestRecord {
        account_scope: record.account.clone(),
        request_id: record.request_id.clone(),
        request_digest: "upload:test-digest".into(),
        created_at_ms: 1,
        items: Vec::new(),
    };
    let candidate = UploadCandidate {
        source_grant_id: record.grant_id.clone(),
        kind: UploadCandidateKind::File,
        display_name: record.name.clone(),
        relative_dir: record.relative_dir.clone(),
        file_count: 1,
        total_bytes: 9,
    };
    let result = UploadAdmission {
        request_id: request.request_id.clone(),
        expanded_file_count: 1,
        empty_directory_count: 2,
        items: vec![UploadAdmissionItem {
            candidate,
            upload_id: Some(UploadId(record.transfer_id.0.clone())),
            error_code: None,
            empty_directory: false,
        }],
    };
    (request, result, record)
}

#[test]
fn admission_replay_rollback_and_attempt_fences_are_durable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    let (header, result, mut task) = batch();
    let mut invalid = result.clone();
    invalid.items[0].upload_id = Some(UploadId("missing".into()));
    assert!(
        store
            .admit_upload(&header, &invalid, &[task.clone()])
            .is_err()
    );
    assert!(
        store
            .find_request(&task.account, &header.request_id)
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .get_operation(&task.account, &task.operation)
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        store
            .admit_upload(&header, &result, &[task.clone()])
            .unwrap(),
        InsertOutcome::Inserted
    ));
    assert!(matches!(
        store.admit_upload(&header, &result, &[]).unwrap(),
        InsertOutcome::Replayed(_)
    ));
    assert_eq!(
        store
            .replay_upload(&task.account, &header.request_id)
            .unwrap(),
        result
    );
    let mut download = header.clone();
    download.request_digest = "different-download-digest".into();
    assert!(matches!(
        store.insert_request_and_tasks(&download, &[]).unwrap(),
        InsertOutcome::Conflict
    ));
    assert_eq!(
        store
            .list_unresolved(&task.account, OperationKind::Upload)
            .unwrap()
            .len(),
        1
    );

    let mut operation = store
        .get_operation(&task.account, &task.operation)
        .unwrap()
        .unwrap();
    operation.digest.push_str("-other");
    assert_eq!(
        store.issue_operation(&operation).unwrap(),
        IssueOutcome::Conflict
    );
    operation.operation_id = OperationId("other-operation".into());
    operation.kind = OperationKind::Cloud;
    assert_eq!(
        store.issue_operation(&operation).unwrap(),
        IssueOutcome::Conflict
    );

    task.state = TransferState::Running;
    task.attempt = 1;
    store.save_upload(&task, TransferState::Queued, 0).unwrap();
    task.state = TransferState::Failed;
    task.error = Some("outcome_unknown".into());
    assert_eq!(
        store.save_upload(&task, TransferState::Running, 0),
        Err(StorageError::Failed)
    );
    assert_eq!(
        store
            .get_operation(&task.account, &task.operation)
            .unwrap()
            .unwrap()
            .status,
        SubmissionStatus::Pending
    );
    store.save_upload(&task, TransferState::Running, 1).unwrap();
    drop(store);
    let store = SqliteTransferStore::open(&path).unwrap();
    assert_eq!(
        store
            .get_operation(&task.account, &task.operation)
            .unwrap()
            .unwrap()
            .status,
        SubmissionStatus::OutcomeUnknown
    );
    assert!(store.load_uploads("other-account").unwrap().is_empty());
    let debug = format!("{:?}", store.load_uploads(&task.account).unwrap());
    assert!(!debug.contains("test-private-source") && !debug.contains("test-private-identity"));

    task.state = TransferState::Completed;
    task.error = None;
    task.bytes = 9;
    task.receipt = Some(UploadReceipt {
        remote_entry_id: EntryId("test-entry".into()),
        final_name: "sample(1).bin".into(),
    });
    store.save_upload(&task, TransferState::Failed, 1).unwrap();
    let confirmed = store
        .get_operation(&task.account, &task.operation)
        .unwrap()
        .unwrap();
    assert_eq!(confirmed.remote_ids, ["test-entry"]);
    assert_eq!(confirmed.status, SubmissionStatus::Confirmed);
    assert!(
        store
            .list_unresolved(&task.account, OperationKind::Upload)
            .unwrap()
            .is_empty()
    );
    let mut invalid_transition: Submission = confirmed;
    invalid_transition.status = SubmissionStatus::Pending;
    assert!(
        !store
            .update_operation(&invalid_transition, SubmissionStatus::Confirmed, 1)
            .unwrap()
    );
}
