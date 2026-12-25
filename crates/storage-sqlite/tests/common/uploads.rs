//! An admitted upload row for the store tests.

use mypikpak_core::transfers::ports::TransferStore;
use mypikpak_domain::transfers::{
    OperationId, PrivatePath, SourceFingerprint, SourceGrantId, TransferId, TransferRequestRecord,
    TransferState, UploadAdmission, UploadAdmissionItem, UploadCandidate, UploadCandidateKind,
    UploadId, UploadTaskRecord,
};
use mypikpak_storage_sqlite::SqliteTransferStore;

/// One queued upload of account `acct`.
pub fn record() -> UploadTaskRecord {
    UploadTaskRecord {
        transfer_id: TransferId("up-intent".into()),
        account: "acct".into(),
        request_id: "req".into(),
        item_key: "g1:0".into(),
        grant_id: SourceGrantId("g1".into()),
        source: PrivatePath("private-source".into()),
        fingerprint: SourceFingerprint {
            size_bytes: 4 * 65536,
            modified_at_unix_ms: 1,
            identity: Some("identity".into()),
            content_hash: None,
        },
        target: None,
        target_label: "Root".into(),
        relative_dir: String::new(),
        name: "file.bin".into(),
        operation: OperationId("op-intent".into()),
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
    }
}

/// Admits `task` the way the upload service does and returns it.
pub fn admit(store: &SqliteTransferStore, task: UploadTaskRecord) -> UploadTaskRecord {
    let header = TransferRequestRecord {
        account_scope: task.account.clone(),
        request_id: task.request_id.clone(),
        request_digest: "digest".into(),
        created_at_ms: 1,
        items: Vec::new(),
    };
    let admission = UploadAdmission {
        request_id: header.request_id.clone(),
        expanded_file_count: 1,
        empty_directory_count: 0,
        items: vec![UploadAdmissionItem {
            candidate: UploadCandidate {
                source_grant_id: task.grant_id.clone(),
                kind: UploadCandidateKind::File,
                display_name: task.name.clone(),
                relative_dir: task.relative_dir.clone(),
                file_count: 1,
                total_bytes: task.fingerprint.size_bytes,
            },
            upload_id: Some(UploadId(task.transfer_id.0.clone())),
            error_code: None,
            empty_directory: false,
        }],
    };
    store
        .admit_upload(&header, &admission, std::slice::from_ref(&task))
        .unwrap();
    task
}
