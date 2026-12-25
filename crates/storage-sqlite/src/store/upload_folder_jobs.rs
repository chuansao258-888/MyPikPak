//! LUP L1: durable folder-job rows and the one-transaction file settle
//! (LUP-B11/B12/B15/B19). Failed files stay as `upload_tasks` rows; their
//! number is always counted from those rows, never from a second counter.

use rusqlite::{Row, params};

use mypikpak_core::ledger::{IssueOutcome, SubmissionStatus};
use mypikpak_core::transfers::ports::{
    FolderAdmission, InsertOutcome, StorageError, UploadFolderFailure, UploadRemoteCleanup,
};
use mypikpak_domain::transfers::{
    PrivatePath, TransferId, TransferRequestRecord, TransferState, UploadAdmission,
    UploadFolderJobRecord, UploadFolderJobState, UploadTaskRecord,
};

use super::ledger::{get_ledger, update_ledger};
use super::rows::affected;
use super::uploads::{
    UPLOAD_TASK_COLUMNS, begin_request_tx, delete_upload_multipart_tx, fail_and_remove_upload_row,
    immediate_tx, insert_upload_rows, insert_upload_task_row, issue_upload_ledger, read_task,
};
use super::{SqliteTransferStore, now_ms};

const JOB_COLUMNS: &str = "job_id, account_scope, request_id, position, source_root, display_name,
    target_folder_id, target_parent_id, target_label, state, reason, cursor, files_total,
    bytes_total, files_done, bytes_done, files_skipped, created_at, updated_at, completed_at";

fn job_state_from(value: &str) -> rusqlite::Result<UploadFolderJobState> {
    match value {
        "counting" => Ok(UploadFolderJobState::Counting),
        "running" => Ok(UploadFolderJobState::Running),
        "paused" => Ok(UploadFolderJobState::Paused),
        "stopped" => Ok(UploadFolderJobState::Stopped),
        "done" => Ok(UploadFolderJobState::Done),
        _ => Err(rusqlite::Error::InvalidQuery),
    }
}

fn job_state_str(state: UploadFolderJobState) -> &'static str {
    match state {
        UploadFolderJobState::Counting => "counting",
        UploadFolderJobState::Running => "running",
        UploadFolderJobState::Paused => "paused",
        UploadFolderJobState::Stopped => "stopped",
        UploadFolderJobState::Done => "done",
    }
}

fn optional_unsigned(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<u64>> {
    row.get::<_, Option<i64>>(index)?
        .map(u64::try_from)
        .transpose()
        .map_err(|_| rusqlite::Error::InvalidQuery)
}

fn unsigned(row: &Row<'_>, index: usize) -> rusqlite::Result<u64> {
    super::ledger::unsigned(row, index)
}

fn signed(value: u64) -> Result<i64, StorageError> {
    super::ledger::signed(value)
}

// reuse-ignore: SQL row reader for the domain UploadFolderJobRecord; boundary conversion, name overlap only
fn read_job(row: &Row<'_>) -> rusqlite::Result<UploadFolderJobRecord> {
    Ok(UploadFolderJobRecord {
        job_id: row.get(0)?,
        account: row.get(1)?,
        request_id: row.get(2)?,
        position: row.get(3)?,
        source_root: PrivatePath(row.get(4)?),
        display_name: row.get(5)?,
        target: row
            .get::<_, Option<String>>(6)?
            .map(mypikpak_domain::drive::EntryId),
        target_parent: row
            .get::<_, Option<String>>(7)?
            .map(mypikpak_domain::drive::EntryId),
        target_label: row.get(8)?,
        state: job_state_from(&row.get::<_, String>(9)?)?,
        reason: row.get(10)?,
        cursor: row.get(11)?,
        files_total: optional_unsigned(row, 12)?,
        bytes_total: optional_unsigned(row, 13)?,
        files_done: unsigned(row, 14)?,
        bytes_done: unsigned(row, 15)?,
        files_skipped: unsigned(row, 16)?,
        created_at: unsigned(row, 17)?,
        updated_at: unsigned(row, 18)?,
        completed_at: optional_unsigned(row, 19)?,
    })
}

fn query_jobs(
    conn: &rusqlite::Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<UploadFolderJobRecord>, StorageError> {
    let mut stmt = conn.prepare(sql).map_err(|_| StorageError::Failed)?;
    stmt.query_map(params, read_job)
        .and_then(|rows| rows.collect())
        .map_err(|_| StorageError::Failed)
}

// reuse-ignore: SQL row writer for the domain UploadFolderJobRecord; boundary conversion, name overlap only
fn insert_job(
    tx: &rusqlite::Transaction<'_>,
    job: &UploadFolderJobRecord,
) -> Result<(), StorageError> {
    tx.execute(
        &format!(
            "INSERT INTO upload_folder_jobs ({JOB_COLUMNS})
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)"
        ),
        params![
            job.job_id,
            job.account,
            job.request_id,
            job.position,
            job.source_root.0,
            job.display_name,
            job.target.as_ref().map(|id| &id.0),
            job.target_parent.as_ref().map(|id| &id.0),
            job.target_label,
            job_state_str(job.state),
            job.reason,
            job.cursor,
            job.files_total.map(signed).transpose()?,
            job.bytes_total.map(signed).transpose()?,
            signed(job.files_done)?,
            signed(job.bytes_done)?,
            signed(job.files_skipped)?,
            signed(job.created_at)?,
            signed(job.updated_at)?,
            job.completed_at.map(signed).transpose()?,
        ],
    )
    .map_err(|_| StorageError::Failed)?;
    Ok(())
}

impl SqliteTransferStore {
    pub(super) fn read_upload_folder_jobs(
        &self,
        account: &str,
    ) -> Result<Vec<UploadFolderJobRecord>, StorageError> {
        let account = account.to_string();
        self.call_read(move |conn| {
            query_jobs(
                conn,
                &format!(
                    "SELECT {JOB_COLUMNS} FROM upload_folder_jobs
                     WHERE account_scope=?1 ORDER BY position"
                ),
                [account],
            )
        })
    }

    pub(super) fn read_upload_folder_job_tasks(
        &self,
        account: &str,
    ) -> Result<Vec<(String, UploadTaskRecord)>, StorageError> {
        let account = account.to_string();
        self.call_read(move |conn| {
            // Both tables share column names; every task column is qualified.
            let columns = UPLOAD_TASK_COLUMNS
                .split(',')
                .map(|column| format!("t.{}", column.trim()))
                .collect::<Vec<_>>()
                .join(", ");
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT {columns}, t.folder_job_id FROM upload_folder_jobs j
                     JOIN upload_tasks t ON t.folder_job_id = j.job_id
                     WHERE j.account_scope=?1
                       AND t.state NOT IN ('failed','removed','completed')
                     ORDER BY t.rowid"
                ))
                .map_err(|_| StorageError::Failed)?;
            stmt.query_map([account], |row| {
                Ok((row.get::<_, String>(27)?, read_task(row)?))
            })
            .and_then(|rows| rows.collect())
            .map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn read_upload_folder_failed_tasks(
        &self,
        job_id: &str,
    ) -> Result<Vec<UploadTaskRecord>, StorageError> {
        let job_id = job_id.to_string();
        self.call_read(move |conn| {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT {UPLOAD_TASK_COLUMNS} FROM upload_tasks
                     WHERE folder_job_id=?1 AND state='failed' ORDER BY item_key"
                ))
                .map_err(|_| StorageError::Failed)?;
            stmt.query_map([job_id], read_task)
                .and_then(|rows| rows.collect())
                .map_err(|_| StorageError::Failed)
        })
    }

    // reuse-ignore: the SQLite admission transaction; enqueue_upload_with_folders is the core orchestration above it (different layers)
    pub(super) fn write_upload_folder_admission(
        &self,
        header: &TransferRequestRecord,
        jobs: &[UploadFolderJobRecord],
        result: &UploadAdmission,
        tasks: &[UploadTaskRecord],
    ) -> Result<FolderAdmission, StorageError> {
        let (header, jobs, result, tasks) = (
            header.clone(),
            jobs.to_vec(),
            result.clone(),
            tasks.to_vec(),
        );
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            if let Some(outcome) = begin_request_tx(&tx, &header)? {
                return Ok(FolderAdmission {
                    outcome,
                    inserted: Vec::new(),
                    existing: Vec::new(),
                });
            }
            let mut inserted = Vec::new();
            let mut existing = Vec::new();
            for job in jobs {
                // LUP-B19: same source root and target while a job is not done
                // -> the live row answers instead of a second job.
                let live = query_jobs(
                    &tx,
                    &format!(
                        "SELECT {JOB_COLUMNS} FROM upload_folder_jobs
                         WHERE account_scope=?1 AND source_root=?2
                           AND target_folder_id IS ?3 AND state <> 'done'
                         ORDER BY position LIMIT 1"
                    ),
                    params![
                        job.account,
                        job.source_root.0,
                        job.target.as_ref().map(|id| &id.0)
                    ],
                )?;
                if let Some(live) = live.into_iter().next() {
                    existing.push(live);
                    continue;
                }
                insert_job(&tx, &job)?;
                inserted.push(job);
            }
            if matches!(
                insert_upload_rows(&tx, &header, result, tasks)?,
                InsertOutcome::Conflict
            ) {
                return Ok(FolderAdmission {
                    outcome: InsertOutcome::Conflict,
                    inserted: Vec::new(),
                    existing: Vec::new(),
                });
            }
            tx.commit().map_err(|_| StorageError::Failed)?;
            Ok(FolderAdmission {
                outcome: InsertOutcome::Inserted,
                inserted,
                existing,
            })
        })
    }

    pub(super) fn read_upload_folder_replay(
        &self,
        account: &str,
        request: &str,
    ) -> Result<Vec<UploadFolderJobRecord>, StorageError> {
        let (account, request) = (account.to_string(), request.to_string());
        self.call_read(move |conn| {
            query_jobs(
                conn,
                &format!(
                    "SELECT {JOB_COLUMNS} FROM upload_folder_jobs
                     WHERE account_scope=?1 AND request_id=?2 ORDER BY position"
                ),
                params![account, request],
            )
        })
    }

    // reuse-ignore: the SQLite portion transaction; handle_portion_ready is the engine actor above it (different layers)
    pub(super) fn write_upload_folder_portion(
        &self,
        job_id: &str,
        cursor: Option<&str>,
        skipped_files: u64,
        skipped_bytes: u64,
        tasks: &[UploadTaskRecord],
    ) -> Result<(), StorageError> {
        let job_id = job_id.to_string();
        let cursor = cursor.map(str::to_string);
        let tasks = tasks.to_vec();
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            let (account, request_id): (String, String) = tx
                .query_row(
                    "SELECT account_scope, request_id FROM upload_folder_jobs WHERE job_id=?1",
                    [&job_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(|_| StorageError::Failed)?;
            let digest: String = tx
                .query_row(
                    "SELECT request_digest FROM transfer_requests
                     WHERE account_scope=?1 AND request_id=?2",
                    params![account, request_id],
                    |row| row.get(0),
                )
                .map_err(|_| StorageError::Failed)?;
            for task in &tasks {
                if issue_upload_ledger(&tx, &account, &request_id, &digest, task)?
                    != IssueOutcome::Inserted
                {
                    return Err(StorageError::Failed);
                }
                insert_upload_task_row(&tx, &request_id, task, Some(&job_id))?;
            }
            affected(tx.execute(
                "UPDATE upload_folder_jobs
                 SET cursor=?2, files_skipped=files_skipped+?3, bytes_done=bytes_done+?4, updated_at=?5
                 WHERE job_id=?1",
                params![job_id, cursor, signed(skipped_files)?, signed(skipped_bytes)?, signed(now_ms())?],
            )?)?;
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    // reuse-ignore: store impl of the TransferStore port method; name overlap with the trait only
    pub(super) fn complete_upload_folder_file(
        &self,
        job_id: &str,
        id: &TransferId,
        bytes: u64,
    ) -> Result<(), StorageError> {
        let job_id = job_id.to_string();
        let id = id.0.clone();
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            let (account, operation_id): (String, String) = tx
                .query_row(
                    "SELECT account_scope, operation_id FROM upload_tasks
                     WHERE upload_id=?1 AND folder_job_id=?2",
                    params![id, job_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(|_| StorageError::Failed)?;
            affected(tx.execute(
                "DELETE FROM upload_tasks WHERE upload_id=?1 AND folder_job_id=?2",
                params![id, job_id],
            )?)?;
            affected(tx.execute(
                "DELETE FROM cloud_operation_ledger WHERE account_scope=?1 AND operation_id=?2",
                params![account, operation_id],
            )?)?;
            delete_upload_multipart_tx(&tx, &id)?;
            affected(tx.execute(
                "UPDATE upload_folder_jobs
                 SET files_done=files_done+1, bytes_done=bytes_done+?2, updated_at=?3
                 WHERE job_id=?1",
                params![job_id, signed(bytes)?, signed(now_ms())?],
            )?)?;
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    // reuse-ignore: removes an upload row + ledger; reconcile_submission is cloud submission reconcile (different domains)
    pub(super) fn remove_upload_folder_file(
        &self,
        record: &UploadTaskRecord,
        previous: TransferState,
        attempt: u64,
        cleanup: Option<&UploadRemoteCleanup>,
    ) -> Result<(), StorageError> {
        let owned = (record.clone(), cleanup.cloned());
        self.call(move |conn| {
            let (record, cleanup) = owned;
            let tx = immediate_tx(conn)?;
            fail_and_remove_upload_row(&tx, &record, previous, attempt, cleanup.as_ref())?;
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn update_upload_folder_job(
        &self,
        record: &UploadFolderJobRecord,
    ) -> Result<(), StorageError> {
        let record = record.clone();
        self.call(move |conn| {
            affected(conn.execute(
                "UPDATE upload_folder_jobs
                 SET state=?2, reason=?3, cursor=?4, files_total=?5, bytes_total=?6,
                     files_done=?7, bytes_done=?8, files_skipped=?9, target_folder_id=?10,
                     target_parent_id=?11, target_label=?12, updated_at=?13, completed_at=?14
                 WHERE job_id=?1",
                params![
                    record.job_id,
                    job_state_str(record.state),
                    record.reason,
                    record.cursor,
                    record.files_total.map(signed).transpose()?,
                    record.bytes_total.map(signed).transpose()?,
                    signed(record.files_done)?,
                    signed(record.bytes_done)?,
                    signed(record.files_skipped)?,
                    record.target.as_ref().map(|id| &id.0),
                    record.target_parent.as_ref().map(|id| &id.0),
                    record.target_label,
                    signed(now_ms())?,
                    record.completed_at.map(signed).transpose()?,
                ],
            )?)
        })
    }

    pub(super) fn record_upload_folder_scan(
        &self,
        job_id: &str,
        files_total: u64,
        bytes_total: u64,
    ) -> Result<(), StorageError> {
        let job_id = job_id.to_string();
        self.call(move |conn| {
            affected(conn.execute(
                "UPDATE upload_folder_jobs
                 SET files_total=?2, bytes_total=?3,
                     state = CASE WHEN state='counting' THEN 'running' ELSE state END,
                     updated_at=?4
                 WHERE job_id=?1",
                params![
                    job_id,
                    signed(files_total)?,
                    signed(bytes_total)?,
                    signed(now_ms())?
                ],
            )?)
        })
    }

    pub(super) fn count_upload_folder_failures(&self, job_id: &str) -> Result<u64, StorageError> {
        let job_id = job_id.to_string();
        self.call_read(move |conn| {
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM upload_tasks
                     WHERE folder_job_id=?1 AND state='failed'",
                    [job_id],
                    |row| row.get(0),
                )
                .map_err(|_| StorageError::Failed)?;
            u64::try_from(count).map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn read_upload_folder_failure_page(
        &self,
        job_id: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<Vec<UploadFolderFailure>, StorageError> {
        let job_id = job_id.to_string();
        let cursor = cursor.map(str::to_string);
        self.call_read(move |conn| {
            let map = |row: &Row<'_>| -> rusqlite::Result<UploadFolderFailure> {
                let dir: String = row.get(1)?;
                let name: String = row.get(2)?;
                Ok(UploadFolderFailure {
                    task_id: TransferId(row.get(0)?),
                    relative_path: if dir.is_empty() {
                        name
                    } else {
                        format!("{dir}/{name}")
                    },
                    reason: row.get(3)?,
                    item_key: row.get(4)?,
                })
            };
            if let Some(cursor) = cursor {
                let mut stmt = conn
                    .prepare(
                        "SELECT upload_id, relative_dir, display_name, error_code, item_key FROM upload_tasks
                         WHERE folder_job_id=?1 AND state='failed' AND item_key>?2
                         ORDER BY item_key LIMIT ?3",
                    )
                    .map_err(|_| StorageError::Failed)?;
                stmt.query_map(params![job_id, cursor, limit], map)
                    .and_then(|rows| rows.collect())
                    .map_err(|_| StorageError::Failed)
            } else {
                let mut stmt = conn
                    .prepare(
                        "SELECT upload_id, relative_dir, display_name, error_code, item_key FROM upload_tasks
                         WHERE folder_job_id=?1 AND state='failed'
                         ORDER BY item_key LIMIT ?2",
                    )
                    .map_err(|_| StorageError::Failed)?;
                stmt.query_map(params![job_id, limit], map)
                    .and_then(|rows| rows.collect())
                    .map_err(|_| StorageError::Failed)
            }
        })
    }

    // reuse-ignore: inserts failed upload rows for B18; create_tasks is cloud task creation (different domains)
    pub(super) fn insert_upload_folder_failures(
        &self,
        job_id: &str,
        tasks: &[UploadTaskRecord],
    ) -> Result<(), StorageError> {
        let job_id = job_id.to_string();
        let tasks = tasks.to_vec();
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            let (account, request_id): (String, String) = tx
                .query_row(
                    "SELECT account_scope, request_id FROM upload_folder_jobs WHERE job_id=?1",
                    [&job_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(|_| StorageError::Failed)?;
            let digest: String = tx
                .query_row(
                    "SELECT request_digest FROM transfer_requests
                     WHERE account_scope=?1 AND request_id=?2",
                    params![account, request_id],
                    |row| row.get(0),
                )
                .map_err(|_| StorageError::Failed)?;
            for task in &tasks {
                if issue_upload_ledger(&tx, &account, &request_id, &digest, task)?
                    != IssueOutcome::Inserted
                {
                    return Err(StorageError::Failed);
                }
                let mut operation =
                    get_ledger(&tx, &account, &task.operation)?.ok_or(StorageError::Failed)?;
                let status = operation.status;
                operation.status = SubmissionStatus::Failed;
                operation.updated_at = now_ms();
                if !update_ledger(&tx, &operation, status, 0)? {
                    return Err(StorageError::Failed);
                }
                insert_upload_task_row(&tx, &request_id, task, Some(&job_id))?;
            }
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn remove_upload_folder_job(&self, job_id: &str) -> Result<(), StorageError> {
        let job_id = job_id.to_string();
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            let mut stmt = tx
                .prepare(
                    "SELECT upload_id, account_scope, operation_id FROM upload_tasks
                     WHERE folder_job_id=?1",
                )
                .map_err(|_| StorageError::Failed)?;
            let rows: Vec<(String, String, String)> = stmt
                .query_map([&job_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .and_then(|rows| rows.collect())
                .map_err(|_| StorageError::Failed)?;
            drop(stmt);
            for (upload_id, account, operation_id) in rows {
                delete_upload_multipart_tx(&tx, &upload_id)?;
                tx.execute("DELETE FROM upload_tasks WHERE upload_id=?1", [&upload_id])
                    .map_err(|_| StorageError::Failed)?;
                tx.execute(
                    "DELETE FROM cloud_operation_ledger WHERE account_scope=?1 AND operation_id=?2",
                    params![account, operation_id],
                )
                .map_err(|_| StorageError::Failed)?;
            }
            affected(tx.execute("DELETE FROM upload_folder_jobs WHERE job_id=?1", [&job_id])?)?;
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }
}
