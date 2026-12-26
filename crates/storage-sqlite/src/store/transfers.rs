use rusqlite::{ErrorCode, OptionalExtension, TransactionBehavior, params};

use mypikpak_core::transfers::ports::{
    InsertOutcome, SegmentCheckpoint, StorageError, TransferStore, UploadMultipartCheckpoint,
    UploadRemoteCleanup,
};
use mypikpak_domain::transfers::{
    CommitIntent, FinalFile, RequestItemOutcome, StagingFile, TransferId, TransferRequestRecord,
    TransferState, TransferTask,
};

use super::rows::{TRANSFER_COLUMNS, affected, insert_task, read_items, state_str, task_from_row};
use super::{SqliteTransferStore, now_ms};

impl TransferStore for SqliteTransferStore {
    fn upload_outcome(
        &self,
        account: &str,
        request_id: &str,
    ) -> Result<mypikpak_domain::library::UploadOutcome, StorageError> {
        use mypikpak_domain::library::UploadOutcome;
        use rusqlite::OptionalExtension;
        const OUTCOME_SQL: &str = "SELECT state,remote_entry_id,final_name,error_code FROM upload_tasks WHERE account_scope=?1 AND request_id=?2 ORDER BY rowid DESC LIMIT 1";
        let keys = [account.to_owned(), request_id.to_owned()];
        self.call_read(move |conn| {
            conn.query_row(OUTCOME_SQL, keys, |row| {
                let state = super::rows::state_from(&row.get::<_, String>(0)?)?;
                let receipt = row.get::<_, Option<String>>(1)?.zip(row.get(2)?);
                Ok(UploadOutcome::from_state(state, receipt, row.get(3)?))
            })
            .optional()
            .map(|v| v.unwrap_or(UploadOutcome::Pending))
            .map_err(|_| StorageError::Failed)
        })
    }

    fn load_uploads(
        &self,
        account: &str,
    ) -> Result<Vec<mypikpak_domain::transfers::UploadTaskRecord>, StorageError> {
        self.read_uploads(account)
    }

    fn load_upload_multipart_checkpoint(
        &self,
        id: &TransferId,
    ) -> Result<Option<UploadMultipartCheckpoint>, StorageError> {
        self.read_upload_multipart_checkpoint(id)
    }

    fn save_upload_multipart_session(
        &self,
        id: &TransferId,
        upload_id: &str,
        remote_file_id: &str,
        part_bytes: usize,
    ) -> Result<(), StorageError> {
        self.write_upload_multipart_session(id, upload_id, remote_file_id, part_bytes)
    }

    fn record_upload_multipart_part(
        &self,
        id: &TransferId,
        part_number: u32,
        etag: &str,
        total_transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        self.write_upload_multipart_part(id, part_number, etag, total_transferred_bytes)
    }

    fn clear_upload_multipart_checkpoint(&self, id: &TransferId) -> Result<(), StorageError> {
        self.delete_upload_multipart_checkpoint(id)
    }

    fn replay_upload(
        &self,
        account: &str,
        request: &str,
    ) -> Result<mypikpak_domain::transfers::UploadAdmission, StorageError> {
        self.read_upload_admission(account, request)
    }

    fn admit_upload(
        &self,
        header: &TransferRequestRecord,
        result: &mypikpak_domain::transfers::UploadAdmission,
        tasks: &[mypikpak_domain::transfers::UploadTaskRecord],
    ) -> Result<InsertOutcome, StorageError> {
        self.write_upload_admission(header, result, tasks)
    }

    fn save_upload(
        &self,
        record: &mypikpak_domain::transfers::UploadTaskRecord,
        previous: TransferState,
        attempt: u64,
    ) -> Result<(), StorageError> {
        self.write_upload(record, previous, attempt, None)
    }

    fn save_removed_upload(
        &self,
        record: &mypikpak_domain::transfers::UploadTaskRecord,
        previous: TransferState,
        attempt: u64,
        cleanup: &UploadRemoteCleanup,
    ) -> Result<(), StorageError> {
        self.write_upload(record, previous, attempt, Some(cleanup))
    }

    fn load_upload_folder_jobs(
        &self,
        account: &str,
    ) -> Result<Vec<mypikpak_domain::transfers::UploadFolderJobRecord>, StorageError> {
        self.read_upload_folder_jobs(account)
    }

    fn load_upload_folder_job_tasks(
        &self,
        account: &str,
    ) -> Result<Vec<(String, mypikpak_domain::transfers::UploadTaskRecord)>, StorageError> {
        self.read_upload_folder_job_tasks(account)
    }

    fn count_loose_uploads_in_drop(
        &self,
        account: &str,
        request: &str,
    ) -> Result<u64, StorageError> {
        let (account, request) = (account.to_owned(), request.to_owned());
        self.call_read(move |conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM upload_request_items
                 WHERE account_scope=?1 AND request_id=?2 AND upload_id IS NOT NULL",
                params![account, request],
                |row| row.get::<_, i64>(0),
            )
            .map(i64::unsigned_abs)
            .map_err(|_| StorageError::Failed)
        })
    }

    fn load_upload_folder_failure_counts(
        &self,
        account: &str,
    ) -> Result<std::collections::HashMap<String, u64>, StorageError> {
        let account = account.to_owned();
        self.call_read(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT folder_job_id, SUM(n) FROM (
                   SELECT folder_job_id, COUNT(*) AS n FROM upload_tasks
                   WHERE account_scope=?1 AND folder_job_id IS NOT NULL AND state='failed' GROUP BY folder_job_id
                   UNION ALL
                   SELECT job_id, COUNT(*) AS n FROM upload_folder_paths JOIN upload_folder_jobs USING(job_id)
                   WHERE account_scope=?1 AND upload_folder_paths.reason IS NOT NULL GROUP BY job_id
                 ) GROUP BY folder_job_id",
            ).map_err(|_| StorageError::Failed)?;
            stmt.query_map([account], |row| Ok((row.get(0)?, row.get::<_, i64>(1)?.unsigned_abs())))
                .and_then(|rows| rows.collect()).map_err(|_| StorageError::Failed)
        })
    }

    fn reset_upload_folder_tasks(
        &self,
        account: &str,
    ) -> Result<Vec<(String, mypikpak_domain::transfers::UploadTaskRecord)>, StorageError> {
        let scope = account.to_owned();
        self.call(move |conn| {
            let tx = super::uploads::immediate_tx(conn)?;
            tx.execute(
                "UPDATE upload_tasks AS t
                 SET state=CASE WHEN j.state IN ('counting','running') THEN 'queued' ELSE 'paused' END,
                     needs_reprobe=1, error_code=CASE WHEN j.state IN ('counting','running') THEN NULL ELSE 'restarted' END
                 FROM upload_folder_jobs j
                 WHERE t.account_scope=?1 AND j.job_id=t.folder_job_id AND t.state IN ('running','pausing','paused')",
                [scope],
            ).map_err(|_| StorageError::Failed)?;
            tx.commit().map_err(|_| StorageError::Failed)
        })?;
        self.read_upload_folder_job_tasks(account)
    }

    fn load_upload_folder_failed_tasks(
        &self,
        account: &str,
        job_id: &str,
    ) -> Result<Vec<mypikpak_domain::transfers::UploadTaskRecord>, StorageError> {
        self.read_upload_folder_failed_tasks(account, job_id)
    }

    fn insert_upload_folder_jobs(
        &self,
        header: &TransferRequestRecord,
        jobs: &[mypikpak_domain::transfers::UploadFolderJobRecord],
        result: &mypikpak_domain::transfers::UploadAdmission,
        tasks: &[mypikpak_domain::transfers::UploadTaskRecord],
    ) -> Result<mypikpak_core::transfers::ports::FolderAdmission, StorageError> {
        self.write_upload_folder_admission(header, jobs, result, tasks)
    }

    fn replay_upload_folder_jobs(
        &self,
        account: &str,
        request: &str,
    ) -> Result<Vec<mypikpak_domain::transfers::UploadFolderJobRecord>, StorageError> {
        self.read_upload_folder_replay(account, request)
    }

    // reuse-ignore: the transaction behind the store port; handle_portion_ready is the engine step
    fn write_upload_folder_portion(
        &self,
        account: &str,
        job_id: &str,
        cursor: Option<&str>,
        skipped_files: u64,
        skipped_bytes: u64,
        tasks: &[mypikpak_domain::transfers::UploadTaskRecord],
    ) -> Result<(), StorageError> {
        self.write_upload_folder_portion(
            account,
            job_id,
            cursor,
            skipped_files,
            skipped_bytes,
            tasks,
        )
    }

    fn complete_upload_folder_file(
        &self,
        account: &str,
        job_id: &str,
        id: &TransferId,
        bytes: u64,
    ) -> Result<(), StorageError> {
        self.complete_upload_folder_file(account, job_id, id, bytes)
    }

    fn remove_upload_folder_file(
        &self,
        record: &mypikpak_domain::transfers::UploadTaskRecord,
        previous: TransferState,
        attempt: u64,
        cleanup: Option<&UploadRemoteCleanup>,
    ) -> Result<(), StorageError> {
        self.remove_upload_folder_file(record, previous, attempt, cleanup)
    }

    fn remove_upload_folder_waiting(
        &self,
        files: &[mypikpak_core::transfers::ports::FolderFileRemoval],
    ) -> Result<(), StorageError> {
        let files = files.to_vec();
        self.call(move |conn| {
            let tx = super::uploads::immediate_tx(conn)?;
            for file in files {
                super::uploads::fail_and_remove_upload_row(
                    &tx,
                    &file.record,
                    file.previous,
                    file.record.attempt,
                    file.cleanup.as_ref(),
                )?;
            }
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    fn set_upload_folder_job_state(
        &self,
        account: &str,
        job_id: &str,
        state: mypikpak_domain::transfers::UploadFolderJobState,
        reason: Option<&str>,
        completed_at: Option<u64>,
    ) -> Result<(), StorageError> {
        self.set_upload_folder_job_state(account, job_id, state, reason, completed_at)
    }

    fn set_upload_folder_job_target(
        &self,
        account: &str,
        job_id: &str,
        target: Option<&mypikpak_domain::drive::EntryId>,
    ) -> Result<(), StorageError> {
        self.set_upload_folder_job_target(account, job_id, target)
    }

    fn record_upload_folder_scan(
        &self,
        account: &str,
        job_id: &str,
        files_total: u64,
        bytes_total: u64,
    ) -> Result<(), StorageError> {
        self.record_upload_folder_scan(account, job_id, files_total, bytes_total)
    }

    fn count_upload_folder_failures(
        &self,
        account: &str,
        job_id: &str,
    ) -> Result<u64, StorageError> {
        self.count_upload_folder_failures(account, job_id)
    }

    fn read_upload_folder_failures(
        &self,
        account: &str,
        job_id: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<Vec<mypikpak_core::transfers::ports::UploadFolderFailure>, StorageError> {
        self.read_upload_folder_failure_page(account, job_id, cursor, limit)
    }

    fn load_upload_folder_pending(
        &self,
        account: &str,
        job: &str,
        limit: usize,
    ) -> Result<Vec<String>, StorageError> {
        self.load_upload_folder_pending(account, job, limit)
    }

    fn admit_upload_folder_pending(
        &self,
        account: &str,
        job: &str,
        paths: &[String],
        tasks: &[mypikpak_domain::transfers::UploadTaskRecord],
    ) -> Result<(), StorageError> {
        self.admit_upload_folder_pending(account, job, paths, tasks)
    }

    fn mark_upload_folder_resend(
        &self,
        account: &str,
        job: &str,
        paths: &[String],
    ) -> Result<(), StorageError> {
        self.mark_upload_folder_resend(account, job, paths)
    }

    fn mark_upload_folder_retry(&self, account: &str, job: &str) -> Result<bool, StorageError> {
        self.mark_upload_folder_retry(account, job)
    }

    fn finish_upload_folder_comparison(
        &self,
        job: &mypikpak_domain::transfers::UploadFolderJobRecord,
        missing: &[(String, String)],
    ) -> Result<(), StorageError> {
        self.finish_upload_folder_comparison(job, missing)
    }

    fn remove_upload_folder_job(&self, account: &str, job_id: &str) -> Result<(), StorageError> {
        self.remove_upload_folder_job(account, job_id)
    }

    fn find_request(
        &self,
        account: &str,
        request_id: &str,
    ) -> Result<Option<TransferRequestRecord>, StorageError> {
        let account = account.to_string();
        let request_id = request_id.to_string();
        self.call_read(move |conn| {
            let header = conn
                .query_row(
                    "SELECT request_digest, created_at FROM transfer_requests
                     WHERE account_scope = ?1 AND request_id = ?2",
                    params![account, request_id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
                )
                .optional()
                .map_err(|_| StorageError::Failed)?;
            let Some((request_digest, created_at)) = header else {
                return Ok(None);
            };
            let items = read_items(conn, &account, &request_id)?;
            Ok(Some(TransferRequestRecord {
                account_scope: account,
                request_id,
                request_digest,
                created_at_ms: created_at as u64,
                items,
            }))
        })
    }

    fn insert_request_and_tasks(
        &self,
        request: &TransferRequestRecord,
        tasks: &[TransferTask],
    ) -> Result<InsertOutcome, StorageError> {
        let request = request.clone();
        let tasks = tasks.to_vec();
        self.call(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| StorageError::Failed)?;
            let claimed: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM cloud_operation_ledger
                 WHERE account_scope=?1 AND request_id=?2 AND kind <> 'upload')",
                params![request.account_scope, request.request_id],
                |row| row.get(0),
            ).map_err(|_| StorageError::Failed)?;
            if claimed {
                return Ok(InsertOutcome::Conflict);
            }
            let inserted = tx.execute(
                "INSERT INTO transfer_requests(account_scope, request_id, request_digest, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    request.account_scope,
                    request.request_id,
                    request.request_digest,
                    request.created_at_ms as i64
                ],
            );
            if let Err(rusqlite::Error::SqliteFailure(error, _)) = &inserted
                && error.code == ErrorCode::ConstraintViolation
            {
                    let existing = tx
                        .query_row(
                            "SELECT request_digest, created_at FROM transfer_requests
                             WHERE account_scope = ?1 AND request_id = ?2",
                            params![request.account_scope, request.request_id],
                            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
                        )
                        .optional()
                        .map_err(|_| StorageError::Failed)?;
                    let Some((digest, created_at)) = existing else {
                        return Err(StorageError::Failed);
                    };
                    if digest != request.request_digest {
                        return Ok(InsertOutcome::Conflict);
                    }
                    let items = read_items(&tx, &request.account_scope, &request.request_id)?;
                    return Ok(InsertOutcome::Replayed(TransferRequestRecord {
                        account_scope: request.account_scope.clone(),
                        request_id: request.request_id.clone(),
                        request_digest: digest,
                        created_at_ms: created_at as u64,
                        items,
                    }));
            }
            inserted.map_err(|_| StorageError::Failed)?;
            for task in &tasks {
                insert_task(&tx, task)?;
            }
            for item in &request.items {
                tx.execute(
                    "INSERT INTO transfer_request_items(account_scope, request_id, item_key,
                       source_entry_id, outcome, transfer_id, error_code)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        request.account_scope,
                        request.request_id,
                        item.item_key,
                        item.source_entry_id.0,
                        match item.outcome {
                            RequestItemOutcome::Accepted => "accepted",
                            RequestItemOutcome::Rejected => "rejected",
                        },
                        item.transfer_id.as_ref().map(|id| id.0.clone()),
                        item.error_code,
                    ],
                )
                .map_err(|_| StorageError::Failed)?;
            }
            tx.commit().map_err(|_| StorageError::Failed)?;
            Ok(InsertOutcome::Inserted)
        })
    }

    fn load_account(&self, account: &str) -> Result<Vec<TransferTask>, StorageError> {
        let account = account.to_string();
        self.call_read(move |conn| {
            let mut statement = conn
                .prepare_cached(&format!(
                    "SELECT {TRANSFER_COLUMNS} FROM transfers
                     WHERE account_scope = ?1 ORDER BY created_at, transfer_id"
                ))
                .map_err(|_| StorageError::Failed)?;
            let tasks = statement
                .query_map(params![account], task_from_row)
                .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                .map_err(|_| StorageError::Failed)?;
            Ok(tasks)
        })
    }

    fn save_task_state(
        &self,
        id: &TransferId,
        state: TransferState,
        error_code: Option<&str>,
        transferred_bytes: Option<u64>,
    ) -> Result<(), StorageError> {
        let id = id.0.clone();
        let state = state_str(state);
        let error_code = error_code.map(str::to_string);
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET state = ?2, error_code = ?3,
                       transferred_bytes = COALESCE(?4, transferred_bytes), updated_at = ?5
                     WHERE transfer_id = ?1",
                    params![
                        id,
                        state,
                        error_code,
                        transferred_bytes.map(|value| value as i64),
                        now_ms() as i64
                    ],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    fn save_task_states(
        &self,
        rows: &[(TransferId, TransferState, Option<&str>, Option<u64>)],
    ) -> Result<(), StorageError> {
        let rows: Vec<_> = rows
            .iter()
            .map(|(id, state, error_code, bytes)| {
                (
                    id.0.clone(),
                    state_str(*state),
                    error_code.map(str::to_string),
                    bytes.map(|value| value as i64),
                )
            })
            .collect();
        self.call(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| StorageError::Failed)?;
            let timestamp = now_ms() as i64;
            {
                let mut statement = tx
                    .prepare_cached(
                        "UPDATE transfers SET state = ?2, error_code = ?3,
                         transferred_bytes = COALESCE(?4, transferred_bytes), updated_at = ?5
                         WHERE transfer_id = ?1",
                    )
                    .map_err(|_| StorageError::Failed)?;
                for (id, state, error_code, bytes) in rows {
                    affected(
                        statement
                            .execute(params![id, state, error_code, bytes, timestamp])
                            .map_err(|_| StorageError::Failed)?,
                    )?;
                }
            }
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    fn checkpoint_progress(
        &self,
        id: &TransferId,
        transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET transferred_bytes = ?2, updated_at = ?3
                     WHERE transfer_id = ?1",
                    params![id, transferred_bytes as i64, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    fn record_staging(&self, id: &TransferId, staging: &StagingFile) -> Result<(), StorageError> {
        let id = id.0.clone();
        let staging = staging.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET staging_path = ?2, staging_owner = ?3,
                       staging_state = 'owned', staging_volume_serial = ?4,
                       staging_file_index = ?5, updated_at = ?6
                     WHERE transfer_id = ?1",
                    params![
                        id,
                        staging.path.0,
                        staging.owner,
                        staging
                            .identity
                            .as_ref()
                            .map(|identity| identity.volume_serial.clone()),
                        staging
                            .identity
                            .as_ref()
                            .map(|identity| identity.file_index.clone()),
                        now_ms() as i64
                    ],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    fn record_commit_intent(
        &self,
        id: &TransferId,
        intent: &CommitIntent,
    ) -> Result<(), StorageError> {
        let id = id.0.clone();
        let intent = intent.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET staging_state = 'committing', commit_candidate = ?2,
                       commit_expected_size = ?3, commit_source_path = ?4,
                       commit_source_volume_serial = ?5, commit_source_file_index = ?6,
                       updated_at = ?7
                     WHERE transfer_id = ?1",
                    params![
                        id,
                        intent.candidate,
                        intent.expected_size as i64,
                        intent.source_path.0,
                        intent
                            .source_identity
                            .as_ref()
                            .map(|identity| identity.volume_serial.clone()),
                        intent
                            .source_identity
                            .as_ref()
                            .map(|identity| identity.file_index.clone()),
                        now_ms() as i64
                    ],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    fn load_segments(&self, id: &TransferId) -> Result<Vec<SegmentCheckpoint>, StorageError> {
        let id = id.0.clone();
        self.call_read(move |conn| {
            let mut statement = conn
                .prepare_cached(
                    "SELECT segment_index, start_offset, end_offset, downloaded_bytes
                     FROM transfer_segments
                     WHERE transfer_id = ?1
                     ORDER BY segment_index",
                )
                .map_err(|_| StorageError::Failed)?;
            let rows = statement
                .query_map(params![id], |row| {
                    Ok(SegmentCheckpoint {
                        segment_index: row.get::<_, i64>(0)? as u32,
                        start_offset: row.get::<_, i64>(1)? as u64,
                        end_offset: row.get::<_, i64>(2)? as u64,
                        downloaded_bytes: row.get::<_, i64>(3)? as u64,
                    })
                })
                .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                .map_err(|_| StorageError::Failed)?;
            Ok(rows)
        })
    }

    fn save_segments(
        &self,
        id: &TransferId,
        segments: &[SegmentCheckpoint],
    ) -> Result<(), StorageError> {
        let id = id.0.clone();
        let segments = segments.to_vec();
        self.call(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| StorageError::Failed)?;
            tx.execute("DELETE FROM transfer_segments WHERE transfer_id = ?1", params![id])
                .map_err(|_| StorageError::Failed)?;
            let now = now_ms() as i64;
            for seg in &segments {
                tx.execute(
                    "INSERT INTO transfer_segments(
                       transfer_id, segment_index, start_offset, end_offset, downloaded_bytes, updated_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        id,
                        seg.segment_index as i64,
                        seg.start_offset as i64,
                        seg.end_offset as i64,
                        seg.downloaded_bytes as i64,
                        now
                    ],
                )
                .map_err(|_| StorageError::Failed)?;
            }
            tx.commit().map_err(|_| StorageError::Failed)?;
            Ok(())
        })
    }

    fn checkpoint_segment(
        &self,
        id: &TransferId,
        segment_index: u32,
        downloaded_bytes: u64,
        total_transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| StorageError::Failed)?;
            let now = now_ms() as i64;
            affected(
                tx.execute(
                    "UPDATE transfer_segments SET downloaded_bytes = ?3, updated_at = ?4
                     WHERE transfer_id = ?1 AND segment_index = ?2",
                    params![id, segment_index as i64, downloaded_bytes as i64, now],
                )
                .map_err(|_| StorageError::Failed)?,
            )?;
            affected(
                tx.execute(
                    "UPDATE transfers SET transferred_bytes = ?2, updated_at = ?3
                     WHERE transfer_id = ?1",
                    params![id, total_transferred_bytes as i64, now],
                )
                .map_err(|_| StorageError::Failed)?,
            )?;
            tx.commit().map_err(|_| StorageError::Failed)?;
            Ok(())
        })
    }

    fn clear_segments(&self, id: &TransferId) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            conn.execute(
                "DELETE FROM transfer_segments WHERE transfer_id = ?1",
                params![id],
            )
            .map_err(|_| StorageError::Failed)?;
            Ok(())
        })
    }

    fn mark_completed(&self, id: &TransferId, final_file: &FinalFile) -> Result<(), StorageError> {
        let id = id.0.clone();
        let final_file = final_file.clone();
        self.call(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| StorageError::Failed)?;
            affected(
                tx.execute(
                    "UPDATE transfers SET state = 'completed', final_path = ?2,
                       final_volume_serial = ?3, final_file_index = ?4, completed_at = ?5,
                       error_code = NULL, updated_at = ?5
                     WHERE transfer_id = ?1",
                    params![
                        id,
                        final_file.path.0,
                        final_file
                            .identity
                            .as_ref()
                            .map(|identity| identity.volume_serial.clone()),
                        final_file
                            .identity
                            .as_ref()
                            .map(|identity| identity.file_index.clone()),
                        now_ms() as i64
                    ],
                )
                .map_err(|_| StorageError::Failed)?,
            )?;
            tx.execute(
                "DELETE FROM transfer_segments WHERE transfer_id = ?1",
                params![id],
            )
            .map_err(|_| StorageError::Failed)?;
            tx.commit().map_err(|_| StorageError::Failed)?;
            Ok(())
        })
    }

    fn clear_staging(&self, id: &TransferId) -> Result<(), StorageError> {
        self.write_clear_staging(id)
    }

    fn clear_commit(&self, id: &TransferId) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET staging_state = 'owned', commit_candidate = NULL,
                       commit_expected_size = NULL, commit_source_path = NULL,
                       commit_source_volume_serial = NULL, commit_source_file_index = NULL,
                       updated_at = ?2
                     WHERE transfer_id = ?1",
                    params![id, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    fn reset_progress(&self, id: &TransferId) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| StorageError::Failed)?;
            affected(
                tx.execute(
                    "UPDATE transfers SET transferred_bytes = 0, staging_state = 'none',
                       staging_path = NULL, staging_owner = NULL, staging_volume_serial = NULL,
                       staging_file_index = NULL, commit_candidate = NULL, commit_expected_size = NULL,
                       commit_source_path = NULL, commit_source_volume_serial = NULL,
                       commit_source_file_index = NULL, staging_cleanup_pending = 0,
                       updated_at = ?2
                     WHERE transfer_id = ?1",
                    params![id, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )?;
            tx.execute("DELETE FROM transfer_segments WHERE transfer_id = ?1", params![id])
                .map_err(|_| StorageError::Failed)?;
            tx.commit().map_err(|_| StorageError::Failed)?;
            Ok(())
        })
    }

    fn set_source_metadata(
        &self,
        id: &TransferId,
        identity: &str,
        bytes: u64,
    ) -> Result<(), StorageError> {
        let id = id.0.clone();
        let identity = identity.to_string();
        let bytes = i64::try_from(bytes).map_err(|_| StorageError::Failed)?;
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET source_identity = ?2, total_bytes = ?3, updated_at = ?4
                     WHERE transfer_id = ?1",
                    params![id, identity, bytes, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    fn mark_removed(&self, id: &TransferId) -> Result<(), StorageError> {
        self.write_mark_removed(id)
    }

    /// TRF-D02: tombstone that keeps a staging file the removal could not delete.
    fn mark_removed_pending_cleanup(&self, id: &TransferId) -> Result<(), StorageError> {
        self.write_mark_removed_pending_cleanup(id)
    }

    /// TRF-D02: defer this task's staging cleanup to the next startup.
    fn mark_staging_cleanup_pending(&self, id: &TransferId) -> Result<(), StorageError> {
        self.write_mark_staging_cleanup_pending(id)
    }

    fn load_staging_cleanups(&self) -> Result<Vec<(TransferId, StagingFile)>, StorageError> {
        self.read_staging_cleanups()
    }

    fn mark_upload_cleanup_task_sent(&self, id: &TransferId) -> Result<(), StorageError> {
        self.write_mark_upload_cleanup_task_sent(id)
    }

    fn bump_unanswered_upload_cleanup(&self, id: &TransferId) -> Result<(), StorageError> {
        self.write_bump_unanswered_upload_cleanup(id)
    }

    fn clear_upload_remote_cleanup(&self, id: &TransferId) -> Result<(), StorageError> {
        self.write_clear_upload_remote_cleanup(id)
    }

    fn load_upload_remote_cleanups(
        &self,
        account: &str,
    ) -> Result<Vec<UploadRemoteCleanup>, StorageError> {
        self.read_upload_remote_cleanups(account)
    }

    fn set_removal_intent(&self, id: &TransferId) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET removal_intent = 1, updated_at = ?2 WHERE transfer_id = ?1",
                    params![id, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    fn clear_intent(&self, id: &TransferId) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET removal_intent = 0, updated_at = ?2 WHERE transfer_id = ?1",
                    params![id, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }
}
