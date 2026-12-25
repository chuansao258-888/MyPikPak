use rusqlite::{OptionalExtension, Row, TransactionBehavior, params};

use mypikpak_core::ledger::{IssueOutcome, OperationKind, Submission, SubmissionStatus};
use mypikpak_core::transfers::ports::{
    InsertOutcome, MultipartDonePart, StorageError, UploadMultipartCheckpoint, UploadRemoteCleanup,
};
use mypikpak_domain::{
    drive::EntryId,
    transfers::{
        OperationId, PrivatePath, SourceFingerprint, SourceGrantId, TransferId,
        TransferRequestRecord, TransferState, UploadAdmission, UploadAdmissionItem,
        UploadCandidate, UploadCandidateKind, UploadId, UploadReceipt, UploadTaskRecord,
    },
};

use super::ledger::{get_ledger, issue_ledger, signed, unsigned, update_ledger};
use super::rows::{affected, state_from, state_str};
use super::upload_cleanup::insert_cleanup;
use super::{SqliteTransferStore, now_ms};

pub(super) const UPLOAD_TASK_COLUMNS: &str =
    "upload_id, account_scope, item_key, source_grant_id, source_path,
    source_size, source_modified_at, source_identity, source_hash, target_folder_id, target_label,
    relative_dir, display_name, operation_id, state, transferred_bytes, attempt_id, error_code,
    remote_entry_id, final_name, created_at, completed_at, needs_reprobe, request_id,
    create_issued, remote_file_id, remote_task_id";

pub(super) fn read_task(row: &Row<'_>) -> rusqlite::Result<UploadTaskRecord> {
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
        create_issued: row.get(24)?,
        remote_file_id: row.get(25)?,
        remote_task_id: row.get(26)?,
    })
}

/// The shared immediate-mode write transaction opener.
pub(super) fn immediate_tx(
    conn: &mut rusqlite::Connection,
) -> Result<rusqlite::Transaction<'_>, StorageError> {
    conn.transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| StorageError::Failed)
}

/// The shared admission preamble: replay/conflict detection and the request
/// header insert. `Some(outcome)` means the caller must return it; `None`
/// means the request is fresh and its header is now written.
pub(super) fn begin_request_tx(
    tx: &rusqlite::Transaction<'_>,
    header: &TransferRequestRecord,
) -> Result<Option<InsertOutcome>, StorageError> {
    let digest: Option<String> = tx
        .query_row(
            "SELECT request_digest FROM transfer_requests
                WHERE account_scope=?1 AND request_id=?2",
            params![header.account_scope, header.request_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|_| StorageError::Failed)?;
    if let Some(digest) = digest {
        return Ok(Some(if digest == header.request_digest {
            InsertOutcome::Replayed(header.clone())
        } else {
            InsertOutcome::Conflict
        }));
    }
    let other_kind: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM cloud_operation_ledger
                WHERE account_scope=?1 AND request_id=?2 AND kind <> 'upload')",
            params![header.account_scope, header.request_id],
            |row| row.get(0),
        )
        .map_err(|_| StorageError::Failed)?;
    if other_kind {
        return Ok(Some(InsertOutcome::Conflict));
    }
    tx.execute(
        "INSERT INTO transfer_requests VALUES (?1,?2,?3,?4)",
        params![
            header.account_scope,
            header.request_id,
            header.request_digest,
            signed(header.created_at_ms)?
        ],
    )
    .map_err(|_| StorageError::Failed)?;
    Ok(None)
}

/// Fail a pending ledger row (if pending) and delete the upload row, its
/// ledger row and multipart breakpoint; write the cleanup marker when given.
// reuse-ignore: fails a pending ledger row and deletes the upload row; reconcile_submission is cloud reconcile (different domains)
pub(super) fn fail_and_remove_upload_row(
    tx: &rusqlite::Transaction<'_>,
    record: &UploadTaskRecord,
    previous: TransferState,
    attempt: u64,
    cleanup: Option<&UploadRemoteCleanup>,
) -> Result<(), StorageError> {
    let Some(mut operation) = get_ledger(tx, &record.account, &record.operation)? else {
        return Err(StorageError::Failed);
    };
    if operation.status == SubmissionStatus::Pending {
        let status = operation.status;
        let attempts = operation.attempts;
        operation.status = SubmissionStatus::Failed;
        operation.updated_at = now_ms();
        if !update_ledger(tx, &operation, status, attempts)? {
            return Err(StorageError::Failed);
        }
    }
    affected(
        tx.execute(
            "DELETE FROM upload_tasks
         WHERE account_scope=?1 AND upload_id=?2 AND state=?3 AND attempt_id=?4",
            params![
                record.account,
                record.transfer_id.0,
                state_str(previous),
                signed(attempt)?
            ],
        )
        .map_err(|_| StorageError::Failed)?,
    )?;
    tx.execute(
        "DELETE FROM cloud_operation_ledger WHERE account_scope=?1 AND operation_id=?2",
        params![record.account, record.operation.0],
    )
    .map_err(|_| StorageError::Failed)?;
    delete_upload_multipart_tx(tx, &record.transfer_id.0)?;
    if let Some(cleanup) = cleanup {
        insert_cleanup(tx, cleanup)?;
    }
    Ok(())
}

/// Delete a task's multipart breakpoint inside the caller's transaction.
pub(super) fn delete_upload_multipart_tx(
    tx: &rusqlite::Transaction<'_>,
    transfer_id: &str,
) -> Result<(), StorageError> {
    tx.execute(
        "DELETE FROM upload_multipart_done_parts WHERE transfer_id = ?1",
        [transfer_id],
    )
    .map_err(|_| StorageError::Failed)?;
    tx.execute(
        "DELETE FROM upload_multipart_checkpoints WHERE transfer_id = ?1",
        [transfer_id],
    )
    .map_err(|_| StorageError::Failed)?;
    Ok(())
}

// reuse-ignore: issues a Submission ledger row for an upload; boundary helper, name overlap with the struct only
pub(super) fn issue_upload_ledger(
    tx: &rusqlite::Transaction<'_>,
    account: &str,
    request_id: &str,
    digest: &str,
    task: &UploadTaskRecord,
) -> Result<IssueOutcome, StorageError> {
    let operation = Submission {
        account: account.to_string(),
        operation_id: task.operation.clone(),
        kind: OperationKind::Upload,
        request_id: request_id.to_string(),
        key: task.item_key.clone(),
        digest: digest.to_string(),
        status: SubmissionStatus::Pending,
        attempts: 0,
        remote_ids: Vec::new(),
        extract_id: None,
        created_at: task.created_at,
        updated_at: task.created_at,
    };
    issue_ledger(tx, &operation)
}

// reuse-ignore: SQL INSERT of a task row; job_task_record builds the in-memory record above it (different layers)
pub(super) fn insert_upload_task_row(
    tx: &rusqlite::Transaction<'_>,
    request_id: &str,
    task: &UploadTaskRecord,
    folder_job_id: Option<&str>,
) -> Result<(), StorageError> {
    tx.execute("INSERT INTO upload_tasks (upload_id, account_scope, request_id, item_key,
        source_grant_id, source_path, source_identity, source_size, source_modified_at, source_hash,
        target_folder_id, target_label, relative_dir, display_name, total_bytes, state, operation_id,
        created_at, updated_at, folder_job_id, error_code)
        VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?8,?17,?15,?16,?16,?18,?19)",
        params![task.transfer_id.0, task.account, request_id, task.item_key, task.grant_id.0,
            task.source.0, task.fingerprint.identity, signed(task.fingerprint.size_bytes)?, task.fingerprint.modified_at_unix_ms,
            task.fingerprint.content_hash, task.target.as_ref().map(|id| &id.0), task.target_label, task.relative_dir,
            task.name, task.operation.0, signed(task.created_at)?, state_str(task.state), folder_job_id, task.error])
        .map_err(|_| StorageError::Failed)?;
    Ok(())
}

// reuse-ignore: shared SQL row inserts for admission; enqueue_upload_with_folders is the core orchestration (different layers)
pub(super) fn insert_upload_rows(
    tx: &rusqlite::Transaction<'_>,
    header: &TransferRequestRecord,
    result: UploadAdmission,
    tasks: Vec<UploadTaskRecord>,
) -> Result<InsertOutcome, StorageError> {
    for task in tasks {
        if issue_upload_ledger(
            tx,
            &header.account_scope,
            &header.request_id,
            &header.request_digest,
            &task,
        )? != IssueOutcome::Inserted
        {
            return Ok(InsertOutcome::Conflict);
        }
        insert_upload_task_row(tx, &header.request_id, &task, None)?;
    }
    for (index, item) in result.items.into_iter().enumerate() {
        let outcome = if item.upload_id.is_some() {
            "accepted"
        } else if item.empty_directory {
            "empty_directory"
        } else {
            "rejected"
        };
        let candidate = item.candidate;
        let kind = match candidate.kind {
            UploadCandidateKind::File => "file",
            UploadCandidateKind::Directory => "directory",
        };
        tx.execute("INSERT INTO upload_request_items (account_scope, request_id, item_key, source_grant_id,
            outcome, upload_id, error_code, display_name, relative_dir, candidate_kind, file_count,
            total_bytes, expanded_file_count, empty_directory_count)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![header.account_scope, header.request_id, index.to_string(), candidate.source_grant_id.0,
                outcome, item.upload_id.map(|id| id.0), item.error_code, candidate.display_name,
                candidate.relative_dir, kind, candidate.file_count, signed(candidate.total_bytes)?,
                result.expanded_file_count, result.empty_directory_count]).map_err(|_| StorageError::Failed)?;
    }
    Ok(InsertOutcome::Inserted)
}

impl SqliteTransferStore {
    pub(super) fn read_uploads(
        &self,
        account: &str,
    ) -> Result<Vec<UploadTaskRecord>, StorageError> {
        let account = account.to_string();
        self.call_read(move |conn| {
            // LUP-B15: job rows load through `load_upload_folder_job_tasks`;
            // failed job rows never re-enter the engine.
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT {UPLOAD_TASK_COLUMNS} FROM upload_tasks
                WHERE account_scope=?1 AND state <> 'removed' AND folder_job_id IS NULL
                ORDER BY rowid"
                ))
                .map_err(|_| StorageError::Failed)?;
            stmt.query_map([account], read_task)
                .and_then(|rows| rows.collect())
                .map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn read_upload_admission(
        &self,
        account: &str,
        request: &str,
    ) -> Result<UploadAdmission, StorageError> {
        let (account, request) = (account.to_string(), request.to_string());
        self.call_read(move |conn| {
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
            let mut folder_stmt = conn.prepare(
                "SELECT source_grant_id, display_name, duplicate, file_count, total_bytes, expanded_file_count
                 FROM upload_folder_request_jobs WHERE account_scope=?1 AND request_id=?2
                 AND source_grant_id IS NOT NULL ORDER BY ordinal",
            ).map_err(|_| StorageError::Failed)?;
            let folders = folder_stmt.query_map(params![account, request], |row| {
                let duplicate: bool = row.get(2)?;
                Ok((UploadAdmissionItem {
                    candidate: UploadCandidate {
                        source_grant_id: SourceGrantId(row.get(0)?),
                        display_name: row.get(1)?,
                        relative_dir: String::new(),
                        kind: UploadCandidateKind::Directory,
                        file_count: row.get(3)?,
                        total_bytes: unsigned(row, 4)?,
                    },
                    upload_id: None,
                    error_code: duplicate.then(|| "folder_job_exists".into()),
                    empty_directory: false,
                }, row.get::<_, u32>(5)?))
            }).and_then(|rows| rows.collect::<Result<Vec<_>, _>>()).map_err(|_| StorageError::Failed)?;
            let empty_directory_count = rows.first().map_or(0, |(_, _, empty)| *empty);
            let expanded_file_count = folders.first().map(|(_, expanded)| *expanded)
                .or_else(|| rows.first().map(|(_, expanded, _)| *expanded)).unwrap_or(0);
            let items = rows.into_iter().map(|(item, _, _)| item)
                .chain(folders.into_iter().map(|(item, _)| item)).collect();
            Ok(UploadAdmission { request_id: request, expanded_file_count, empty_directory_count, items })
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
            let tx = immediate_tx(conn)?;
            if let Some(outcome) = begin_request_tx(&tx, &header)? {
                return Ok(outcome);
            }
            let outcome = insert_upload_rows(&tx, &header, result, tasks)?;
            if matches!(outcome, InsertOutcome::Conflict) {
                return Ok(outcome);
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
        cleanup: Option<&UploadRemoteCleanup>,
    ) -> Result<(), StorageError> {
        let record = record.clone();
        let cleanup = cleanup.cloned();
        self.call(move |conn| {
            use SubmissionStatus::{Confirmed, Failed, OutcomeUnknown, Pending};
            use TransferState as State;
            let tx = conn.transaction().map_err(|_| StorageError::Failed)?;
            let mut operation = get_ledger(&tx, &record.account, &record.operation)?.ok_or(StorageError::Failed)?;
            let (status, ledger_attempt) = (operation.status, operation.attempts);
            let updated_at = now_ms();
            let new_status = match record.state {
                State::Running if previous == State::Queued => {
                    operation.attempts = operation.attempts.saturating_add(1);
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
                updated_at=?9, completed_at=?10, needs_reprobe=?11,
                create_issued=?15, remote_file_id=?16, remote_task_id=?17
                WHERE account_scope=?1 AND upload_id=?2 AND state=?12 AND attempt_id=?13 AND operation_id=?14",
                params![record.account, record.transfer_id.0, state_str(record.state), signed(record.bytes)?, signed(record.attempt)?, record.error,
                    receipt.map(|value| &value.remote_entry_id.0), receipt.map(|value| &value.final_name),
                    signed(updated_at)?, record.completed_at.map(signed).transpose()?, record.needs_reprobe,
                    state_str(previous), signed(attempt)?, record.operation.0,
                    record.create_issued, record.remote_file_id, record.remote_task_id])
                .map_err(|_| StorageError::Failed)?)?;
            if let Some(cleanup) = &cleanup {
                insert_cleanup(&tx, cleanup)?;
            }
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn read_upload_multipart_checkpoint(
        &self,
        id: &TransferId,
    ) -> Result<Option<UploadMultipartCheckpoint>, StorageError> {
        let transfer_id = id.0.clone();
        self.call_read(move |conn| {
            let row = conn
                .query_row(
                    "SELECT upload_id, remote_file_id, part_bytes
                     FROM upload_multipart_checkpoints WHERE transfer_id = ?1",
                    [&transfer_id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            unsigned(row, 2)?,
                        ))
                    },
                )
                .optional()
                .map_err(|_| StorageError::Failed)?;
            let Some((upload_id, remote_file_id, part_bytes)) = row else {
                return Ok(None);
            };
            let part_bytes = usize::try_from(part_bytes).map_err(|_| StorageError::Failed)?;
            let mut stmt = conn
                .prepare(
                    "SELECT part_number, etag FROM upload_multipart_done_parts
                     WHERE transfer_id = ?1 ORDER BY part_number ASC",
                )
                .map_err(|_| StorageError::Failed)?;
            let done_parts = stmt
                .query_map([&transfer_id], |row| {
                    Ok(MultipartDonePart {
                        part_number: row.get(0)?,
                        etag: row.get(1)?,
                    })
                })
                .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                .map_err(|_| StorageError::Failed)?;
            Ok(Some(UploadMultipartCheckpoint {
                transfer_id: TransferId(transfer_id),
                upload_id,
                remote_file_id,
                part_bytes,
                done_parts,
            }))
        })
    }

    pub(super) fn write_upload_multipart_session(
        &self,
        id: &TransferId,
        upload_id: &str,
        remote_file_id: &str,
        part_bytes: usize,
    ) -> Result<(), StorageError> {
        let transfer_id = id.0.clone();
        let upload_id = upload_id.to_owned();
        let remote_file_id = remote_file_id.to_owned();
        let part_bytes = signed(part_bytes as u64)?;
        self.call(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| StorageError::Failed)?;
            let updated_at = signed(now_ms())?;
            let existing: Option<String> = tx
                .query_row(
                    "SELECT upload_id FROM upload_multipart_checkpoints WHERE transfer_id = ?1",
                    [&transfer_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|_| StorageError::Failed)?;
            if existing.as_deref() != Some(upload_id.as_str()) {
                tx.execute(
                    "DELETE FROM upload_multipart_done_parts WHERE transfer_id = ?1",
                    [&transfer_id],
                )
                .map_err(|_| StorageError::Failed)?;
            }
            tx.execute(
                "INSERT INTO upload_multipart_checkpoints(transfer_id, upload_id, remote_file_id, part_bytes, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(transfer_id) DO UPDATE SET
                   upload_id = excluded.upload_id,
                   remote_file_id = excluded.remote_file_id,
                   part_bytes = excluded.part_bytes,
                   updated_at = excluded.updated_at",
                params![transfer_id, upload_id, remote_file_id, part_bytes, updated_at],
            )
            .map_err(|_| StorageError::Failed)?;
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn write_upload_multipart_part(
        &self,
        id: &TransferId,
        part_number: u32,
        etag: &str,
        total_transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        let transfer_id = id.0.clone();
        let etag = etag.to_owned();
        let total = signed(total_transferred_bytes)?;
        self.call(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| StorageError::Failed)?;
            let updated_at = signed(now_ms())?;
            tx.execute(
                "INSERT OR REPLACE INTO upload_multipart_done_parts(transfer_id, part_number, etag)
                 VALUES (?1, ?2, ?3)",
                params![transfer_id, part_number, etag],
            )
            .map_err(|_| StorageError::Failed)?;
            tx.execute(
                "UPDATE upload_multipart_checkpoints SET updated_at = ?2 WHERE transfer_id = ?1",
                params![transfer_id, updated_at],
            )
            .map_err(|_| StorageError::Failed)?;
            // TRF-U03: the engine owns the confirmed-parts total; a stored
            // larger value is stale (session restart), never a floor.
            tx.execute(
                "UPDATE upload_tasks
                 SET transferred_bytes = MIN(total_bytes, ?2),
                     updated_at = ?3
                 WHERE upload_id = ?1",
                params![transfer_id, total, updated_at],
            )
            .map_err(|_| StorageError::Failed)?;
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn delete_upload_multipart_checkpoint(
        &self,
        id: &TransferId,
    ) -> Result<(), StorageError> {
        let transfer_id = id.0.clone();
        self.call(move |conn| {
            conn.execute(
                "DELETE FROM upload_multipart_checkpoints WHERE transfer_id = ?1",
                [&transfer_id],
            )
            .map_err(|_| StorageError::Failed)?;
            Ok(())
        })
    }
}
