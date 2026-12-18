#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::ledger::{
    IssueOutcome, OperationKind, Submission, SubmissionStatus, ports::SubmissionLedgerStore,
};
use mypikpak_domain::transfers::OperationId;
use mypikpak_storage_sqlite::SqliteTransferStore;

fn submission(status: SubmissionStatus) -> Submission {
    Submission {
        account: "ledger-account".into(),
        operation_id: OperationId("ledger-operation".into()),
        kind: OperationKind::Upload,
        request_id: "ledger-request".into(),
        key: "ledger-item".into(),
        digest: "upload:ledger-digest".into(),
        status,
        attempts: 0,
        remote_ids: Vec::new(),
        extract_id: None,
        created_at: 10,
        updated_at: 10,
    }
}

#[test]
fn operations_are_unique_idempotent_and_digest_bound() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("test.sqlite")).unwrap();
    let pending = submission(SubmissionStatus::Pending);
    assert_eq!(
        store.issue_operation(&pending).unwrap(),
        IssueOutcome::Inserted
    );
    assert_eq!(
        store.issue_operation(&pending).unwrap(),
        IssueOutcome::Replayed(pending.clone())
    );

    let mut changed_digest = pending.clone();
    changed_digest.digest = "upload:other-digest".into();
    assert_eq!(
        store.issue_operation(&changed_digest).unwrap(),
        IssueOutcome::Conflict
    );

    let mut reused_key = pending.clone();
    reused_key.operation_id = OperationId("second-operation".into());
    assert_eq!(
        store.issue_operation(&reused_key).unwrap(),
        IssueOutcome::Replayed(pending.clone())
    );

    let mut other_kind = pending.clone();
    other_kind.operation_id = OperationId("cloud-operation".into());
    other_kind.kind = OperationKind::Cloud;
    assert_eq!(
        store.issue_operation(&other_kind).unwrap(),
        IssueOutcome::Conflict
    );

    let mut other_request = pending.clone();
    other_request.operation_id = OperationId("third-operation".into());
    other_request.request_id = "other-request".into();
    assert_eq!(
        store.issue_operation(&other_request).unwrap(),
        IssueOutcome::Inserted
    );
}

#[test]
fn ledger_updates_are_one_way_and_attempt_fenced() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("test.sqlite")).unwrap();
    let operation = submission(SubmissionStatus::Pending);
    store.issue_operation(&operation).unwrap();

    let mut unknown = operation.clone();
    unknown.status = SubmissionStatus::OutcomeUnknown;
    unknown.updated_at = 11;
    assert!(
        store
            .update_operation(&unknown, SubmissionStatus::Pending, 0)
            .unwrap()
    );
    let mut fenced = unknown.clone();
    fenced.status = SubmissionStatus::Confirmed;
    fenced.remote_ids = vec!["remote-entry".into()];
    fenced.updated_at = 12;
    assert!(
        !store
            .update_operation(&fenced, SubmissionStatus::OutcomeUnknown, 1)
            .unwrap()
    );
    let mut confirmed = unknown.clone();
    confirmed.status = SubmissionStatus::Confirmed;
    confirmed.remote_ids = vec!["remote-entry".into()];
    confirmed.updated_at = 12;
    assert!(
        store
            .update_operation(&confirmed, SubmissionStatus::OutcomeUnknown, 0)
            .unwrap()
    );
    let mut replay = operation.clone();
    replay.updated_at = 13;
    assert!(
        !store
            .update_operation(&replay, SubmissionStatus::Confirmed, 0)
            .unwrap()
    );
    let mut stale_attempt = confirmed.clone();
    stale_attempt.status = SubmissionStatus::Failed;
    stale_attempt.attempts = 2;
    assert!(
        !store
            .update_operation(&stale_attempt, SubmissionStatus::Confirmed, 0)
            .unwrap()
    );
    assert_eq!(
        store
            .get_operation(&operation.account, &operation.operation_id)
            .unwrap()
            .unwrap(),
        confirmed
    );
    assert!(
        store
            .list_unresolved(&operation.account, OperationKind::Upload)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn cloud_and_extract_rows_reconcile_by_kind_and_operation() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("test.sqlite")).unwrap();
    let mut cloud = submission(SubmissionStatus::Pending);
    cloud.operation_id = OperationId("cloud-op".into());
    cloud.kind = OperationKind::Cloud;
    cloud.digest = "cloud:digest".into();
    let mut extract = submission(SubmissionStatus::Pending);
    extract.operation_id = OperationId("extract-op".into());
    extract.kind = OperationKind::Extract;
    extract.request_id = "ledger-request-extract".into();
    extract.key = "ledger-item-extract".into();
    extract.digest = "extract:digest".into();
    store.issue_operation(&cloud).unwrap();
    store.issue_operation(&extract).unwrap();
    assert_eq!(
        store
            .list_unresolved(&cloud.account, OperationKind::Cloud)
            .unwrap(),
        vec![cloud.clone()]
    );
    assert_eq!(
        store
            .list_unresolved(&cloud.account, OperationKind::Extract)
            .unwrap(),
        vec![extract.clone()]
    );

    let mut unknown = extract.clone();
    unknown.status = SubmissionStatus::OutcomeUnknown;
    unknown.updated_at = 10;
    assert!(
        store
            .update_operation(&unknown, SubmissionStatus::Pending, 0)
            .unwrap()
    );
    let mut confirmed = unknown.clone();
    confirmed.status = SubmissionStatus::Confirmed;
    confirmed.extract_id = Some("extract-remote-1".into());
    confirmed.updated_at = 11;
    assert!(
        store
            .update_operation(&confirmed, SubmissionStatus::OutcomeUnknown, 0)
            .unwrap()
    );
    assert_eq!(
        store
            .get_operation(&extract.account, &extract.operation_id)
            .unwrap()
            .unwrap()
            .extract_id
            .as_deref(),
        Some("extract-remote-1")
    );
    assert!(
        store
            .list_unresolved(&cloud.account, OperationKind::Extract)
            .unwrap()
            .is_empty()
    );

    let mut failed = cloud.clone();
    failed.status = SubmissionStatus::Failed;
    failed.updated_at = 12;
    assert!(
        store
            .update_operation(&failed, SubmissionStatus::Pending, 0)
            .unwrap()
    );
    assert!(
        store
            .list_unresolved(&cloud.account, OperationKind::Cloud)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn ledger_schema_holds_no_secret_columns_and_appends_after_0001() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let store = SqliteTransferStore::open(&path).unwrap();
    store
        .issue_operation(&submission(SubmissionStatus::Pending))
        .unwrap();
    drop(store);

    let connection = rusqlite::Connection::open(&path).unwrap();
    let columns: Vec<String> = connection
        .prepare("SELECT name FROM pragma_table_info('cloud_operation_ledger')")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for column in &columns {
        let lower = column.to_ascii_lowercase();
        assert!(
            !lower.contains("password")
                && !lower.contains("token")
                && !lower.contains("url")
                && !lower.contains("link")
                && !lower.contains("path"),
            "ledger must not persist secret or path columns: {column}"
        );
    }
    let versions: Vec<(i64, String)> = connection
        .prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        versions.len(),
        mypikpak_storage_sqlite::migrations::MIGRATIONS.len()
    );
    assert_eq!(versions[0].0, 1);
    assert_eq!(versions[1].0, 2);
    assert_eq!(versions[2].0, 3);
}
