//! LUP L1: durable folder-job rows and the one-transaction file settle
//! (LUP-B11/B12/B15/B19). Failed files stay as `upload_tasks` rows; their
//! number is always counted from those rows, never from a second counter.

use rusqlite::{Row, params};

use mypikpak_core::ledger::IssueOutcome;
use mypikpak_core::transfers::ports::{
    FolderAdmission, InsertOutcome, StorageError, UPLOAD_JOB_TASK_CAP, UploadFolderFailure,
    UploadRemoteCleanup,
};
use mypikpak_domain::drive::EntryId;
use mypikpak_domain::transfers::{
    PrivatePath, TransferId, TransferRequestRecord, TransferState, UploadAdmission,
    UploadFolderJobRecord, UploadFolderJobState, UploadTaskRecord,
};

use super::rows::affected;
use super::uploads::{
    UPLOAD_TASK_COLUMNS, begin_request_tx, delete_upload_multipart_tx, fail_and_remove_upload_row,
    immediate_tx, insert_upload_rows, insert_upload_task_row, issue_upload_ledger, read_task,
};
use super::{SqliteTransferStore, now_ms};

const JOB_COLUMNS: &str = "job_id, account_scope, request_id, position, source_root, display_name,
    target_folder_id, target_parent_id, target_label, state, reason, cursor, files_total,
    bytes_total, files_done, bytes_done, files_skipped, created_at, updated_at, completed_at,
    resent";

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
        resent: row.get::<_, i64>(20)? != 0,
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
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)"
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
            i64::from(job.resent),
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
        account: &str,
        job_id: &str,
    ) -> Result<Vec<UploadTaskRecord>, StorageError> {
        let (account, job_id) = (account.to_string(), job_id.to_string());
        self.call_read(move |conn| {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT {UPLOAD_TASK_COLUMNS} FROM upload_tasks
                     WHERE account_scope=?1 AND folder_job_id=?2 AND state='failed'
                     ORDER BY item_key"
                ))
                .map_err(|_| StorageError::Failed)?;
            stmt.query_map([account, job_id], read_task)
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
        let (header, jobs, mut result, tasks) = (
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
            let folder_items = result.items.len().checked_sub(jobs.len())
                .map_or_else(Vec::new, |start| result.items.split_off(start));
            for (ordinal, job) in jobs.into_iter().enumerate() {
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
                let duplicate = !live.is_empty();
                let display_name = job.display_name.clone();
                let job_id = if let Some(live) = live.into_iter().next() {
                    let id = live.job_id.clone();
                    existing.push(live);
                    id
                } else {
                    insert_job(&tx, &job)?;
                    let id = job.job_id.clone();
                    inserted.push(job);
                    id
                };
                let candidate = folder_items.get(ordinal).map(|item| &item.candidate);
                tx.execute(
                    "INSERT INTO upload_folder_request_jobs(account_scope, request_id, ordinal, job_id,
                     source_grant_id, display_name, duplicate, file_count, total_bytes, expanded_file_count)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![header.account_scope, header.request_id, signed(ordinal as u64)?, job_id,
                        candidate.map(|item| &item.source_grant_id.0), display_name, duplicate,
                        candidate.map_or(0, |item| item.file_count),
                        signed(candidate.map_or(0, |item| item.total_bytes))?, result.expanded_file_count],
                ).map_err(|_| StorageError::Failed)?;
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
                    "SELECT {JOB_COLUMNS} FROM upload_folder_jobs JOIN (
                       SELECT job_id AS answered_job_id, MIN(ordinal) AS first_position
                       FROM upload_folder_request_jobs WHERE account_scope=?1 AND request_id=?2 GROUP BY job_id
                     ) ON job_id=answered_job_id ORDER BY first_position"
                ),
                params![account, request],
            )
        })
    }

    // reuse-ignore: the SQLite portion transaction; handle_portion_ready is the engine actor above it (different layers)
    pub(super) fn write_upload_folder_portion(
        &self,
        account: &str,
        job_id: &str,
        cursor: Option<&str>,
        skipped_files: u64,
        skipped_bytes: u64,
        tasks: &[UploadTaskRecord],
    ) -> Result<(), StorageError> {
        let (account, job_id) = (account.to_string(), job_id.to_string());
        let cursor = cursor.map(str::to_string);
        let tasks = tasks.to_vec();
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            insert_folder_tasks(&tx, &account, &job_id, &tasks)?;
            affected(
                tx.execute(
                    "UPDATE upload_folder_jobs
                 SET cursor=?3, files_skipped=files_skipped+?4, bytes_done=bytes_done+?5,
                     updated_at=?6
                 WHERE account_scope=?1 AND job_id=?2",
                    params![
                        account,
                        job_id,
                        cursor,
                        signed(skipped_files)?,
                        signed(skipped_bytes)?,
                        signed(now_ms())?
                    ],
                )
                .map_err(|_| StorageError::Failed)?,
            )?;
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    // reuse-ignore: store impl of the TransferStore port method; name overlap with the trait only
    pub(super) fn complete_upload_folder_file(
        &self,
        account: &str,
        job_id: &str,
        id: &TransferId,
        bytes: u64,
    ) -> Result<(), StorageError> {
        let (account, job_id) = (account.to_string(), job_id.to_string());
        let id = id.0.clone();
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            let operation_id: String = tx
                .query_row(
                    "SELECT operation_id FROM upload_tasks
                     WHERE account_scope=?1 AND upload_id=?2 AND folder_job_id=?3",
                    params![account, id, job_id],
                    |row| row.get(0),
                )
                .map_err(|_| StorageError::Failed)?;
            affected(tx.execute(
                "DELETE FROM upload_tasks WHERE account_scope=?1 AND upload_id=?2 AND folder_job_id=?3",
                params![account, id, job_id],
            ).map_err(|_| StorageError::Failed)?)?;
            affected(tx.execute(
                "DELETE FROM cloud_operation_ledger WHERE account_scope=?1 AND operation_id=?2",
                params![account, operation_id],
            ).map_err(|_| StorageError::Failed)?)?;
            delete_upload_multipart_tx(&tx, &id)?;
            affected(tx.execute(
                "UPDATE upload_folder_jobs
                 SET files_done=files_done+1, bytes_done=bytes_done+?3, updated_at=?4
                 WHERE account_scope=?1 AND job_id=?2",
                params![account, job_id, signed(bytes)?, signed(now_ms())?],
            ).map_err(|_| StorageError::Failed)?)?;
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

    pub(super) fn set_upload_folder_job_state(
        &self,
        account: &str,
        job_id: &str,
        state: UploadFolderJobState,
        reason: Option<&str>,
        completed_at: Option<u64>,
    ) -> Result<(), StorageError> {
        let (account, job_id) = (account.to_string(), job_id.to_string());
        let reason = reason.map(str::to_string);
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE upload_folder_jobs
                 SET state=?3, reason=?4, completed_at=?5, updated_at=?6
                 WHERE account_scope=?1 AND job_id=?2",
                    params![
                        account,
                        job_id,
                        job_state_str(state),
                        reason,
                        completed_at.map(signed).transpose()?,
                        signed(now_ms())?
                    ],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    pub(super) fn set_upload_folder_job_target(
        &self,
        account: &str,
        job_id: &str,
        target: Option<&EntryId>,
    ) -> Result<(), StorageError> {
        let (account, job_id) = (account.to_string(), job_id.to_string());
        let target = target.map(|id| id.0.clone());
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            affected(
                tx.execute(
                    "UPDATE upload_folder_jobs SET target_folder_id=?3, updated_at=?4
                 WHERE account_scope=?1 AND job_id=?2",
                    params![account, job_id, target, signed(now_ms())?],
                )
                .map_err(|_| StorageError::Failed)?,
            )?;
            tx.execute(
                "UPDATE upload_tasks SET target_folder_id=?3
                 WHERE account_scope=?1 AND folder_job_id=?2",
                params![account, job_id, target],
            )
            .map_err(|_| StorageError::Failed)?;
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    // reuse-ignore: store impl of the TransferStore port method; name overlap with the trait only

    // reuse-ignore: writes the counted totals; apply_scan_done is the engine step in memory
    pub(super) fn record_upload_folder_scan(
        &self,
        account: &str,
        job_id: &str,
        files_total: u64,
        bytes_total: u64,
    ) -> Result<(), StorageError> {
        let (account, job_id) = (account.to_string(), job_id.to_string());
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE upload_folder_jobs
                 SET files_total=?3, bytes_total=?4,
                     state = CASE WHEN state='counting' THEN 'running' ELSE state END,
                     updated_at=?5
                 WHERE account_scope=?1 AND job_id=?2",
                    params![
                        account,
                        job_id,
                        signed(files_total)?,
                        signed(bytes_total)?,
                        signed(now_ms())?
                    ],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    pub(super) fn count_upload_folder_failures(
        &self,
        account: &str,
        job_id: &str,
    ) -> Result<u64, StorageError> {
        let (account, job_id) = (account.to_string(), job_id.to_string());
        self.call_read(move |conn| {
            let count: i64 = conn
                .query_row(
                    "SELECT (SELECT COUNT(*) FROM upload_tasks
                     WHERE account_scope=?1 AND folder_job_id=?2 AND state='failed')
                     + (SELECT COUNT(*) FROM upload_folder_paths JOIN upload_folder_jobs USING(job_id)
                        WHERE account_scope=?1 AND job_id=?2 AND upload_folder_paths.reason IS NOT NULL)",
                    params![account, job_id],
                    |row| row.get(0),
                )
                .map_err(|_| StorageError::Failed)?;
            u64::try_from(count).map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn read_upload_folder_failure_page(
        &self,
        account: &str,
        job_id: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<Vec<UploadFolderFailure>, StorageError> {
        let (account, job_id) = (account.to_string(), job_id.to_string());
        let cursor = cursor.unwrap_or_default().to_owned();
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
            let mut stmt = conn.prepare(
                "SELECT * FROM (
                   SELECT * FROM (
                     SELECT upload_id, substr(relative_dir, length(j.display_name)+2), t.display_name, error_code, item_key
                     FROM upload_tasks t JOIN upload_folder_jobs j ON j.job_id=t.folder_job_id
                     WHERE t.account_scope=?1 AND t.folder_job_id=?2 AND t.state='failed' AND item_key>?3
                     ORDER BY item_key LIMIT ?4
                   )
                   UNION ALL
                   SELECT * FROM (
                     SELECT 'failure:' || job_id || ':' || relative_path, '', relative_path,
                            upload_folder_paths.reason, relative_path
                     FROM upload_folder_paths JOIN upload_folder_jobs USING(job_id)
                     WHERE account_scope=?1 AND job_id=?2 AND upload_folder_paths.reason IS NOT NULL
                       AND relative_path>?3 ORDER BY relative_path LIMIT ?4
                   )
                 ) ORDER BY item_key LIMIT ?4",
            ).map_err(|_| StorageError::Failed)?;
            stmt.query_map(params![account, job_id, cursor, limit], map)
                .and_then(|rows| rows.collect())
                .map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn load_upload_folder_pending(
        &self,
        account: &str,
        job: &str,
        limit: usize,
    ) -> Result<Vec<String>, StorageError> {
        let (account, job) = (account.to_owned(), job.to_owned());
        self.call_read(move |conn| {
            conn.prepare(
                "SELECT relative_path FROM upload_folder_paths
                 JOIN upload_folder_jobs USING(job_id)
                 WHERE account_scope=?1 AND job_id=?2 AND upload_folder_paths.reason IS NULL
                 ORDER BY relative_path LIMIT ?3",
            )
            .and_then(|mut stmt| {
                stmt.query_map(params![account, job, limit as i64], |row| row.get(0))?
                    .collect()
            })
            .map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn admit_upload_folder_pending(
        &self,
        account: &str,
        job: &str,
        paths: &[String],
        tasks: &[UploadTaskRecord],
    ) -> Result<(), StorageError> {
        let (account, job, paths, tasks) = (
            account.to_owned(),
            job.to_owned(),
            paths.to_vec(),
            tasks.to_vec(),
        );
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            insert_folder_tasks(&tx, &account, &job, &tasks)?;
            for path in paths {
                affected(tx.execute(
                    "DELETE FROM upload_folder_paths WHERE job_id=?1 AND relative_path=?2 AND reason IS NULL",
                    params![job, path],
                ).map_err(|_| StorageError::Failed)?)?;
            }
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn mark_upload_folder_resend(
        &self,
        account: &str,
        job: &str,
        paths: &[String],
    ) -> Result<(), StorageError> {
        let (account, job, paths) = (account.to_owned(), job.to_owned(), paths.to_vec());
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            affected(
                tx.execute(
                    "UPDATE upload_folder_jobs SET resent=1, completed_at=NULL
                 WHERE account_scope=?1 AND job_id=?2 AND state IN ('counting','running') AND resent=0",
                    params![account, job],
                )
                .map_err(|_| StorageError::Failed)?,
            )?;
            for path in paths {
                tx.execute(
                    "INSERT INTO upload_folder_paths(job_id, relative_path) VALUES (?1, ?2)",
                    params![job, path],
                )
                .map_err(|_| StorageError::Failed)?;
            }
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn mark_upload_folder_retry(
        &self,
        account: &str,
        job: &str,
    ) -> Result<bool, StorageError> {
        let (account, job) = (account.to_owned(), job.to_owned());
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            let marked = tx.execute(
                "UPDATE upload_folder_paths SET reason=NULL WHERE job_id=?2 AND reason IS NOT NULL
                 AND EXISTS (SELECT 1 FROM upload_folder_jobs WHERE account_scope=?1 AND job_id=?2)",
                params![account, job],
            ).map_err(|_| StorageError::Failed)?;
            let copied = tx.execute(
                "INSERT INTO upload_folder_paths(job_id, relative_path)
                 SELECT j.job_id,
                   CASE WHEN t.relative_dir IN ('', j.display_name) THEN t.display_name
                        ELSE substr(t.relative_dir, length(j.display_name)+2) || '/' || t.display_name END
                 FROM upload_tasks t JOIN upload_folder_jobs j ON j.job_id=t.folder_job_id
                 WHERE t.account_scope=?1 AND j.job_id=?2 AND t.state='failed'
                 ON CONFLICT(job_id, relative_path) DO UPDATE SET reason=NULL",
                params![account, job],
            ).map_err(|_| StorageError::Failed)?;
            if marked + copied == 0 {
                return Ok(false);
            }
            clear_failed_tasks(&tx, &account, &job)?;
            affected(tx.execute(
                "UPDATE upload_folder_jobs SET state='running', reason=NULL, completed_at=NULL
                 WHERE account_scope=?1 AND job_id=?2 AND COALESCE(reason,'') NOT IN ('target_parent_deleted','cancelled')",
                params![account, job],
            ).map_err(|_| StorageError::Failed)?)?;
            tx.commit().map_err(|_| StorageError::Failed)?;
            Ok(true)
        })
    }

    // reuse-ignore: commits SQLite comparison totals and failure paths; core builds the comparison off the actor
    pub(super) fn finish_upload_folder_comparison(
        &self,
        job: &UploadFolderJobRecord,
        missing: &[(String, String)],
    ) -> Result<(), StorageError> {
        let accounted = job
            .files_done
            .checked_add(job.files_skipped)
            .and_then(|landed| landed.checked_add(missing.len() as u64));
        if accounted != job.files_total || job.completed_at.is_none() || accounted.is_none() {
            return Err(StorageError::Failed);
        }
        let job = job.clone();
        let missing = missing.to_vec();
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            affected(tx.execute(
                "UPDATE upload_folder_jobs SET files_total=?3, bytes_total=?4, files_done=?5, bytes_done=?6,
                 files_skipped=?7, state='done', reason=NULL, completed_at=?8, updated_at=?9
                 WHERE account_scope=?1 AND job_id=?2 AND state IN ('counting','running')
                   AND NOT EXISTS (SELECT 1 FROM upload_tasks WHERE folder_job_id=?2 AND state<>'failed')
                   AND NOT EXISTS (SELECT 1 FROM upload_folder_paths WHERE job_id=?2 AND reason IS NULL)",
                params![job.account, job.job_id, job.files_total.map(signed).transpose()?, job.bytes_total.map(signed).transpose()?,
                    signed(job.files_done)?, signed(job.bytes_done)?, signed(job.files_skipped)?,
                    job.completed_at.map(signed).transpose()?, signed(now_ms())?],
            ).map_err(|_| StorageError::Failed)?)?;
            clear_failed_tasks(&tx, &job.account, &job.job_id)?;
            tx.execute("DELETE FROM upload_folder_paths WHERE job_id=?1", [&job.job_id])
                .map_err(|_| StorageError::Failed)?;
            let mut insert = tx.prepare_cached(
                "INSERT INTO upload_folder_paths(job_id, relative_path, reason) VALUES (?1, ?2, ?3)",
            ).map_err(|_| StorageError::Failed)?;
            for (path, reason) in missing {
                insert.execute(params![job.job_id, path, reason]).map_err(|_| StorageError::Failed)?;
            }
            drop(insert);
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    pub(super) fn remove_upload_folder_job(
        &self,
        account: &str,
        job_id: &str,
    ) -> Result<(), StorageError> {
        let (account, job_id) = (account.to_string(), job_id.to_string());
        self.call(move |conn| {
            let tx = immediate_tx(conn)?;
            let mut stmt = tx
                .prepare(
                    "SELECT upload_id, operation_id FROM upload_tasks
                     WHERE account_scope=?1 AND folder_job_id=?2",
                )
                .map_err(|_| StorageError::Failed)?;
            let rows: Vec<(String, String)> = stmt
                .query_map(params![account, job_id], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .and_then(|rows| rows.collect())
                .map_err(|_| StorageError::Failed)?;
            drop(stmt);
            for (upload_id, operation_id) in rows {
                delete_upload_multipart_tx(&tx, &upload_id)?;
                tx.execute(
                    "DELETE FROM upload_tasks WHERE account_scope=?1 AND upload_id=?2",
                    params![account, upload_id],
                )
                .map_err(|_| StorageError::Failed)?;
                tx.execute(
                    "DELETE FROM cloud_operation_ledger WHERE account_scope=?1 AND operation_id=?2",
                    params![account, operation_id],
                )
                .map_err(|_| StorageError::Failed)?;
            }
            tx.execute("DELETE FROM upload_folder_paths WHERE job_id=?1", [&job_id])
                .map_err(|_| StorageError::Failed)?;
            affected(
                tx.execute(
                    "DELETE FROM upload_folder_jobs WHERE account_scope=?1 AND job_id=?2",
                    params![account, job_id],
                )
                .map_err(|_| StorageError::Failed)?,
            )?;
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }
}

/// F4a/F7/F20: one row per file in a job (identity = item key = path hash);
/// a re-send, failure or retry replaces the row and its ledger entry.
fn delete_task_rows_by_item_key(
    tx: &rusqlite::Transaction<'_>,
    account: &str,
    job_id: &str,
    item_key: &str,
) -> Result<(), StorageError> {
    let mut stmt = tx
        .prepare(
            "SELECT upload_id, operation_id FROM upload_tasks
             WHERE account_scope=?1 AND folder_job_id=?2 AND item_key=?3",
        )
        .map_err(|_| StorageError::Failed)?;
    let rows: Vec<(String, String)> = stmt
        .query_map(params![account, job_id, item_key], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .and_then(|rows| rows.collect())
        .map_err(|_| StorageError::Failed)?;
    drop(stmt);
    for (upload_id, operation_id) in rows {
        delete_upload_multipart_tx(tx, &upload_id)?;
        tx.execute(
            "DELETE FROM upload_tasks WHERE account_scope=?1 AND upload_id=?2",
            params![account, upload_id],
        )
        .map_err(|_| StorageError::Failed)?;
        tx.execute(
            "DELETE FROM cloud_operation_ledger WHERE account_scope=?1 AND operation_id=?2",
            params![account, operation_id],
        )
        .map_err(|_| StorageError::Failed)?;
    }
    Ok(())
}

fn clear_failed_tasks(
    tx: &rusqlite::Transaction<'_>,
    account: &str,
    job: &str,
) -> Result<(), StorageError> {
    let mut remove = tx.prepare_cached(
        "DELETE FROM upload_tasks WHERE account_scope=?1 AND folder_job_id=?2 AND state='failed'
         RETURNING operation_id",
    ).map_err(|_| StorageError::Failed)?;
    let operations: Vec<String> = remove
        .query_map(params![account, job], |row| row.get(0))
        .and_then(|rows| rows.collect())
        .map_err(|_| StorageError::Failed)?;
    let mut remove_ledger = tx
        .prepare_cached(
            "DELETE FROM cloud_operation_ledger WHERE account_scope=?1 AND operation_id=?2",
        )
        .map_err(|_| StorageError::Failed)?;
    for operation in operations {
        remove_ledger
            .execute(params![account, operation])
            .map_err(|_| StorageError::Failed)?;
    }
    Ok(())
}

// reuse-ignore: shared SQL transaction body for feeder paths; TransferStore defines the port
fn insert_folder_tasks(
    tx: &rusqlite::Transaction<'_>,
    account: &str,
    job_id: &str,
    tasks: &[UploadTaskRecord],
) -> Result<(), StorageError> {
    let request_id: String = tx
        .query_row(
            "SELECT request_id FROM upload_folder_jobs
             WHERE account_scope=?1 AND job_id=?2",
            params![account, job_id],
            |row| row.get(0),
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
    if !tasks.is_empty() {
        const FEEDABLE_JOB_STATES: &str = "'counting', 'running'";
        let open: i64 = tx.query_row(
            &format!(
                "SELECT COUNT(*) FROM upload_folder_jobs j JOIN upload_tasks t ON t.folder_job_id=j.job_id
                 WHERE j.account_scope=?1 AND j.state IN ({FEEDABLE_JOB_STATES})
                   AND t.state IN ('queued','running','pausing','paused')"
            ),
            [account], |row| row.get(0),
        ).map_err(|_| StorageError::Failed)?;
        if (open.unsigned_abs() as usize).saturating_add(tasks.len()) > UPLOAD_JOB_TASK_CAP {
            return Err(StorageError::Failed);
        }
    }
    for task in tasks {
        // LUP-B11: one row per file (item identity = path hash).
        delete_task_rows_by_item_key(tx, account, job_id, &task.item_key)?;
        if issue_upload_ledger(tx, account, &request_id, &digest, task)? != IssueOutcome::Inserted {
            return Err(StorageError::Failed);
        }
        insert_upload_task_row(tx, &request_id, task, Some(job_id))?;
    }
    Ok(())
}
