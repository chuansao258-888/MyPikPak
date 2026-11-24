use mypikpak_core::ledger::{
    IssueOutcome, OperationKind, Submission, SubmissionStatus, ports::SubmissionLedgerStore,
};
use mypikpak_domain::{
    error::DomainError,
    transfers::{
        OperationId, SourceFingerprint, SourceGrantId, UploadAdmission, UploadAdmissionItem,
        UploadCandidate, UploadCandidateKind, UploadId, UploadReceipt, UploadTaskRecord,
    },
};

use super::*;

const LEDGER_FIELDS: &str = "account_scope, operation_id, kind, request_id, operation_key,
    request_digest, status, attempts, remote_ids, extract_id, created_at, updated_at";

fn unsigned(row: &Row<'_>, index: usize) -> rusqlite::Result<u64> {
    u64::try_from(row.get::<_, i64>(index)?).map_err(|_| rusqlite::Error::InvalidQuery)
}

fn signed(value: u64) -> Result<i64, StorageError> {
    i64::try_from(value).map_err(|_| StorageError::Failed)
}

fn kind_str(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Upload => "upload",
        OperationKind::Cloud => "cloud",
        OperationKind::Extract => "extract",
    }
}

fn status_str(status: SubmissionStatus) -> &'static str {
    match status {
        SubmissionStatus::Pending => "pending",
        SubmissionStatus::Confirmed => "confirmed",
        SubmissionStatus::OutcomeUnknown => "outcome_unknown",
        SubmissionStatus::Failed => "failed",
    }
}

fn read_ledger(row: &Row<'_>) -> rusqlite::Result<Submission> {
    let kind = match row.get::<_, String>(2)?.as_str() {
        "upload" => OperationKind::Upload,
        "cloud" => OperationKind::Cloud,
        "extract" => OperationKind::Extract,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let status = match row.get::<_, String>(6)?.as_str() {
        "pending" => SubmissionStatus::Pending,
        "confirmed" => SubmissionStatus::Confirmed,
        "outcome_unknown" => SubmissionStatus::OutcomeUnknown,
        "failed" => SubmissionStatus::Failed,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let remote_ids = row
        .get::<_, Option<String>>(8)?
        .map(|ids| Submission::decode_remote_ids(&ids).map_err(|_| rusqlite::Error::InvalidQuery))
        .transpose()?
        .unwrap_or_default();
    Ok(Submission {
        account: row.get(0)?,
        operation_id: OperationId(row.get(1)?),
        kind,
        request_id: row.get(3)?,
        key: row.get(4)?,
        digest: row.get(5)?,
        status,
        attempts: unsigned(row, 7)?,
        remote_ids,
        extract_id: row.get(9)?,
        created_at: unsigned(row, 10)?,
        updated_at: unsigned(row, 11)?,
    })
}

fn get_ledger(
    conn: &Connection,
    account: &str,
    id: &OperationId,
) -> Result<Option<Submission>, StorageError> {
    conn.query_row(
        &format!(
            "SELECT {LEDGER_FIELDS} FROM cloud_operation_ledger
        WHERE account_scope = ?1 AND operation_id = ?2"
        ),
        params![account, id.0],
        read_ledger,
    )
    .optional()
    .map_err(|_| StorageError::Failed)
}

fn issue_ledger(conn: &Connection, value: &Submission) -> Result<IssueOutcome, StorageError> {
    if let Some(existing) = get_ledger(conn, &value.account, &value.operation_id)? {
        return Ok(if existing.same_intent(value) {
            IssueOutcome::Replayed(existing)
        } else {
            IssueOutcome::Conflict
        });
    }
    // Cloud tar uses a fixed key.  A request id must never cross the tar/non-tar
    // namespace, while existing multi-line cloud submissions retain their keys.
    if value.kind == OperationKind::Cloud {
        let wants_tar = value.key.starts_with("tar:");
        let mixed: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM cloud_operation_ledger WHERE account_scope=?1 AND kind='cloud' AND request_id=?2 AND ((operation_key LIKE 'tar:%') <> ?3))", params![value.account, value.request_id, wants_tar], |row| row.get(0)).map_err(|_| StorageError::Failed)?;
        if mixed {
            return Ok(IssueOutcome::Conflict);
        }
    }
    let existing = conn
        .query_row(
            &format!(
                "SELECT {LEDGER_FIELDS} FROM cloud_operation_ledger
        WHERE account_scope = ?1 AND kind = ?2 AND request_id = ?3 AND operation_key = ?4"
            ),
            params![
                value.account,
                kind_str(value.kind),
                value.request_id,
                value.key
            ],
            read_ledger,
        )
        .optional()
        .map_err(|_| StorageError::Failed)?;
    if let Some(existing) = existing {
        return Ok(if existing.same_intent(value) {
            IssueOutcome::Replayed(existing)
        } else {
            IssueOutcome::Conflict
        });
    }
    let other_kind: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM cloud_operation_ledger
        WHERE account_scope = ?1 AND request_id = ?2 AND kind <> ?3)
        OR (?3 <> 'upload' AND EXISTS(SELECT 1 FROM transfer_requests WHERE account_scope = ?1 AND request_id = ?2))",
        params![value.account, value.request_id, kind_str(value.kind)], |row| row.get(0))
        .map_err(|_| StorageError::Failed)?;
    if other_kind {
        return Ok(IssueOutcome::Conflict);
    }
    conn.execute(
        "INSERT INTO cloud_operation_ledger (account_scope, operation_id, kind, request_id,
        operation_key, request_digest, status, attempts, created_at, updated_at)
        VALUES (?1,?2,?3,?4,?5,?6,'pending',0,?7,?7)",
        params![
            value.account,
            value.operation_id.0,
            kind_str(value.kind),
            value.request_id,
            value.key,
            value.digest,
            signed(value.created_at)?
        ],
    )
    .map_err(|_| StorageError::Failed)?;
    Ok(IssueOutcome::Inserted)
}

fn update_ledger(
    conn: &Connection,
    value: &Submission,
    previous: SubmissionStatus,
    attempt: u64,
) -> Result<bool, StorageError> {
    use SubmissionStatus::{Confirmed, Failed, OutcomeUnknown, Pending};
    let valid = match (previous, value.status) {
        (Pending, Confirmed | Failed | OutcomeUnknown) | (OutcomeUnknown, Confirmed | Failed) => {
            value.attempts == attempt
        }
        (Failed, Pending) => {
            value.kind == OperationKind::Upload && value.attempts == attempt.saturating_add(1)
        }
        (Pending, Pending) => {
            value.kind == OperationKind::Upload && value.attempts == attempt.saturating_add(1)
        }
        _ => false,
    };
    if !valid {
        return Ok(false);
    }
    let remote_ids = value
        .encode_remote_ids()
        .map_err(|_| StorageError::Failed)?;
    conn.execute(
        "UPDATE cloud_operation_ledger SET status=?3, attempts=?4, remote_ids=?5, extract_id=?6,
        updated_at=?7 WHERE account_scope=?1 AND operation_id=?2 AND status=?8 AND attempts=?9
        AND kind=?10 AND request_id=?11 AND operation_key=?12 AND request_digest=?13",
        params![
            value.account,
            value.operation_id.0,
            status_str(value.status),
            signed(value.attempts)?,
            remote_ids,
            value.extract_id,
            signed(value.updated_at)?,
            status_str(previous),
            signed(attempt)?,
            kind_str(value.kind),
            value.request_id,
            value.key,
            value.digest
        ],
    )
    .map(|rows| rows == 1)
    .map_err(|_| StorageError::Failed)
}

impl SubmissionLedgerStore for SqliteTransferStore {
    fn issue_operation(&self, value: &Submission) -> Result<IssueOutcome, DomainError> {
        let value = value.clone();
        self.call(move |conn| issue_ledger(conn, &value))
            .map_err(|_| DomainError::StorageFailed)
    }

    fn get_operation(
        &self,
        account: &str,
        id: &OperationId,
    ) -> Result<Option<Submission>, DomainError> {
        let (account, id) = (account.to_string(), id.clone());
        self.call(move |conn| get_ledger(conn, &account, &id))
            .map_err(|_| DomainError::StorageFailed)
    }

    fn update_operation(
        &self,
        value: &Submission,
        previous: SubmissionStatus,
        attempt: u64,
    ) -> Result<bool, DomainError> {
        let value = value.clone();
        self.call(move |conn| update_ledger(conn, &value, previous, attempt))
            .map_err(|_| DomainError::StorageFailed)
    }

    fn list_unresolved(
        &self,
        account: &str,
        kind: OperationKind,
    ) -> Result<Vec<Submission>, DomainError> {
        let account = account.to_string();
        self.call(move |conn| {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT {LEDGER_FIELDS} FROM cloud_operation_ledger
                WHERE account_scope=?1 AND kind=?2 AND status IN ('pending','outcome_unknown')
                ORDER BY created_at, operation_id"
                ))
                .map_err(|_| StorageError::Failed)?;
            stmt.query_map(params![account, kind_str(kind)], read_ledger)
                .and_then(|rows| rows.collect())
                .map_err(|_| StorageError::Failed)
        })
        .map_err(|_| DomainError::StorageFailed)
    }
}

fn read_task(row: &Row<'_>) -> rusqlite::Result<UploadTaskRecord> {
    let receipt = match (
        row.get::<_, Option<String>>(18)?,
        row.get::<_, Option<String>>(19)?,
    ) {
        (Some(id), Some(name)) => Some(UploadReceipt {
            remote_entry_id: EntryId(id),
            final_name: name,
        }),
        _ => None,
    };
    Ok(UploadTaskRecord {
        transfer_id: TransferId(row.get(0)?),
        account: row.get(1)?,
        item_key: row.get(2)?,
        grant_id: SourceGrantId(row.get(3)?),
        source: PrivatePath(row.get(4)?),
        fingerprint: SourceFingerprint {
            size_bytes: unsigned(row, 5)?,
            modified_at_unix_ms: row.get(6)?,
            identity: row.get(7)?,
            content_hash: row.get(8)?,
        },
        target: row.get::<_, Option<String>>(9)?.map(EntryId),
        target_label: row.get(10)?,
        relative_dir: row.get(11)?,
        name: row.get(12)?,
        operation: OperationId(row.get(13)?),
        state: state_from(&row.get::<_, String>(14)?)?,
        bytes: unsigned(row, 15)?,
        attempt: unsigned(row, 16)?,
        error: row.get(17)?,
        receipt,
        created_at: unsigned(row, 20)?,
        completed_at: row
            .get::<_, Option<i64>>(21)?
            .map(u64::try_from)
            .transpose()
            .map_err(|_| rusqlite::Error::InvalidQuery)?,
        needs_reprobe: row.get(22)?,
        request_id: row.get(23)?,
    })
}

impl SqliteTransferStore {
    pub(super) fn read_uploads(
        &self,
        account: &str,
    ) -> Result<Vec<UploadTaskRecord>, StorageError> {
        let account = account.to_string();
        self.call(move |conn| {
            let mut stmt = conn.prepare("SELECT upload_id, account_scope, item_key, source_grant_id, source_path,
                source_size, source_modified_at, source_identity, source_hash, target_folder_id, target_label,
                relative_dir, display_name, operation_id, state, transferred_bytes, attempt_id, error_code,
                remote_entry_id, final_name, created_at, completed_at, needs_reprobe, request_id
                FROM upload_tasks WHERE account_scope=?1 AND state <> 'removed' ORDER BY rowid")
                .map_err(|_| StorageError::Failed)?;
            stmt.query_map([account], read_task).and_then(|rows| rows.collect()).map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn read_upload_admission(
        &self,
        account: &str,
        request: &str,
    ) -> Result<UploadAdmission, StorageError> {
        let (account, request) = (account.to_string(), request.to_string());
        self.call(move |conn| {
            let mut stmt = conn.prepare("SELECT source_grant_id, display_name, relative_dir, candidate_kind,
                file_count, total_bytes, upload_id, error_code, outcome, expanded_file_count, empty_directory_count
                FROM upload_request_items WHERE account_scope=?1 AND request_id=?2 ORDER BY rowid")
                .map_err(|_| StorageError::Failed)?;
            let rows = stmt.query_map(params![account, request], |row| {
                Ok((UploadAdmissionItem {
                    candidate: UploadCandidate {
                        source_grant_id: SourceGrantId(row.get(0)?), display_name: row.get(1)?, relative_dir: row.get(2)?,
                        kind: if row.get::<_, String>(3)? == "file" { UploadCandidateKind::File } else { UploadCandidateKind::Directory },
                        file_count: row.get(4)?, total_bytes: unsigned(row, 5)?,
                    },
                    upload_id: row.get::<_, Option<String>>(6)?.map(UploadId),
                    error_code: row.get(7)?, empty_directory: row.get::<_, String>(8)? == "empty_directory",
                }, row.get::<_, u32>(9)?, row.get::<_, u32>(10)?))
            }).and_then(|rows| rows.collect::<Result<Vec<_>, _>>()).map_err(|_| StorageError::Failed)?;
            let (_, expanded_file_count, empty_directory_count) = rows.first().ok_or(StorageError::Failed)?;
            Ok(UploadAdmission { request_id: request, expanded_file_count: *expanded_file_count,
                empty_directory_count: *empty_directory_count, items: rows.into_iter().map(|(item, _, _)| item).collect() })
        })
    }

    pub(super) fn write_upload_admission(
        &self,
        header: &TransferRequestRecord,
        result: &UploadAdmission,
        tasks: &[UploadTaskRecord],
    ) -> Result<InsertOutcome, StorageError> {
        let (header, result, tasks) = (header.clone(), result.clone(), tasks.to_vec());
        self.call(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|_| StorageError::Failed)?;
            let digest: Option<String> = tx.query_row("SELECT request_digest FROM transfer_requests
                WHERE account_scope=?1 AND request_id=?2", params![header.account_scope, header.request_id], |row| row.get(0))
                .optional().map_err(|_| StorageError::Failed)?;
            if let Some(digest) = digest {
                return Ok(if digest == header.request_digest { InsertOutcome::Replayed(header) } else { InsertOutcome::Conflict });
            }
            let other_kind: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM cloud_operation_ledger
                WHERE account_scope=?1 AND request_id=?2 AND kind <> 'upload')",
                params![header.account_scope, header.request_id], |row| row.get(0)).map_err(|_| StorageError::Failed)?;
            if other_kind { return Ok(InsertOutcome::Conflict); }
            tx.execute("INSERT INTO transfer_requests VALUES (?1,?2,?3,?4)",
                params![header.account_scope, header.request_id, header.request_digest, signed(header.created_at_ms)?])
                .map_err(|_| StorageError::Failed)?;
            for task in tasks {
                let operation = Submission { account: header.account_scope.clone(), operation_id: task.operation.clone(),
                    kind: OperationKind::Upload, request_id: header.request_id.clone(), key: task.item_key.clone(),
                    digest: header.request_digest.clone(), status: SubmissionStatus::Pending, attempts: 0,
                    remote_ids: Vec::new(), extract_id: None, created_at: task.created_at, updated_at: task.created_at };
                if issue_ledger(&tx, &operation)? != IssueOutcome::Inserted { return Ok(InsertOutcome::Conflict); }
                tx.execute("INSERT INTO upload_tasks (upload_id, account_scope, request_id, item_key,
                    source_grant_id, source_path, source_identity, source_size, source_modified_at, source_hash,
                    target_folder_id, target_label, relative_dir, display_name, total_bytes, state, operation_id, created_at, updated_at)
                    VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?8,'queued',?15,?16,?16)",
                    params![task.transfer_id.0, task.account, header.request_id, task.item_key, task.grant_id.0,
                        task.source.0, task.fingerprint.identity, signed(task.fingerprint.size_bytes)?, task.fingerprint.modified_at_unix_ms,
                        task.fingerprint.content_hash, task.target.map(|id| id.0), task.target_label, task.relative_dir,
                        task.name, task.operation.0, signed(task.created_at)?]).map_err(|_| StorageError::Failed)?;
            }
            for (index, item) in result.items.into_iter().enumerate() {
                let outcome = if item.upload_id.is_some() { "accepted" } else if item.empty_directory { "empty_directory" } else { "rejected" };
                let candidate = item.candidate;
                let kind = match candidate.kind { UploadCandidateKind::File => "file", UploadCandidateKind::Directory => "directory" };
                tx.execute("INSERT INTO upload_request_items (account_scope, request_id, item_key, source_grant_id,
                    outcome, upload_id, error_code, display_name, relative_dir, candidate_kind, file_count,
                    total_bytes, expanded_file_count, empty_directory_count)
                    VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
                    params![header.account_scope, header.request_id, index.to_string(), candidate.source_grant_id.0,
                        outcome, item.upload_id.map(|id| id.0), item.error_code, candidate.display_name,
                        candidate.relative_dir, kind, candidate.file_count, signed(candidate.total_bytes)?,
                        result.expanded_file_count, result.empty_directory_count]).map_err(|_| StorageError::Failed)?;
            }
            tx.commit().map_err(|_| StorageError::Failed)?;
            Ok(InsertOutcome::Inserted)
        })
    }

    pub(super) fn write_upload(
        &self,
        record: &UploadTaskRecord,
        previous: TransferState,
        attempt: u64,
    ) -> Result<(), StorageError> {
        let record = record.clone();
        self.call(move |conn| {
            use SubmissionStatus::{Confirmed, Failed, OutcomeUnknown, Pending};
            use TransferState as State;
            let tx = conn.transaction().map_err(|_| StorageError::Failed)?;
            let mut operation = get_ledger(&tx, &record.account, &record.operation)?.ok_or(StorageError::Failed)?;
            let (status, ledger_attempt) = (operation.status, operation.attempts);
            let updated_at = now_ms();
            let new_status = match record.state {
                State::Running if previous == State::Queued => {
                    operation.attempts += 1;
                    Some(Pending)
                }
                State::Completed | State::Removed if previous != State::Completed && record.receipt.is_some() && status != Confirmed => {
                    let receipt = record.receipt.as_ref().ok_or(StorageError::Failed)?;
                    operation.remote_ids = vec![receipt.remote_entry_id.0.clone()];
                    Some(Confirmed)
                }
                State::Failed | State::Removed if record.error.as_deref() == Some("outcome_unknown") && status == Pending => Some(OutcomeUnknown),
                State::Failed if matches!(status, Pending | OutcomeUnknown) => Some(Failed),
                State::Removed if status == Pending => Some(Failed),
                _ => None,
            };
            if let Some(status_next) = new_status {
                operation.status = status_next;
                operation.updated_at = updated_at;
                if !update_ledger(&tx, &operation, status, ledger_attempt)? { return Err(StorageError::Failed); }
            }
            let receipt = record.receipt.as_ref();
            affected(tx.execute("UPDATE upload_tasks SET state=?3, transferred_bytes=?4, next_offset=?4,
                attempt_id=?5, error_code=?6, remote_entry_id=?7, final_name=?8,
                updated_at=?9, completed_at=?10, needs_reprobe=?11
                WHERE account_scope=?1 AND upload_id=?2 AND state=?12 AND attempt_id=?13 AND operation_id=?14",
                params![record.account, record.transfer_id.0, state_str(record.state), signed(record.bytes)?, signed(record.attempt)?, record.error,
                    receipt.map(|value| &value.remote_entry_id.0), receipt.map(|value| &value.final_name),
                    signed(updated_at)?, record.completed_at.map(signed).transpose()?, record.needs_reprobe,
                    state_str(previous), signed(attempt)?, record.operation.0])
                .map_err(|_| StorageError::Failed)?)?;
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }
}
