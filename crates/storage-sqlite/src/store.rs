use std::{
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
    time::Duration,
};

use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, TransactionBehavior, params};

use mypikpak_core::transfers::ports::{
    InsertOutcome, SegmentCheckpoint, StorageError, TransferStore,
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    transfers::{
        CommitIntent, FileIdentity, FinalFile, PrivatePath, RequestItem, RequestItemOutcome,
        StagingFile, StagingState, TransferId, TransferRequestRecord, TransferState, TransferTask,
    },
};

use crate::migrations;
mod search;
mod uploads;

const BUSY_TIMEOUT_MS: u64 = 5_000;

const TRANSFER_COLUMNS: &str = "transfer_id, account_scope, request_id, source_entry_id, \
     source_identity, display_name, category, relative_dir, total_bytes, transferred_bytes, \
     state, staging_path, staging_owner, staging_state, destination_path, destination_label, \
     commit_candidate, commit_expected_size, commit_source_path, commit_source_volume_serial, \
     commit_source_file_index, staging_volume_serial, staging_file_index, final_path, \
     final_volume_serial, final_file_index, removal_intent, error_code, created_at, \
     updated_at, completed_at";

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// Single-writer SQLite store: one dedicated thread owns the connection and
/// executes every read and write serially.
pub struct SqliteTransferStore {
    sender: Mutex<mpsc::Sender<Job>>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

fn state_str(state: TransferState) -> &'static str {
    match state {
        TransferState::Queued => "queued",
        TransferState::Running => "running",
        TransferState::Pausing => "pausing",
        TransferState::Paused => "paused",
        TransferState::Completed => "completed",
        TransferState::Failed => "failed",
        TransferState::Removed => "removed",
    }
}

fn state_from(value: &str) -> rusqlite::Result<TransferState> {
    Ok(match value {
        "queued" => TransferState::Queued,
        "running" => TransferState::Running,
        "pausing" => TransferState::Pausing,
        "paused" => TransferState::Paused,
        "completed" => TransferState::Completed,
        "failed" => TransferState::Failed,
        "removed" => TransferState::Removed,
        _ => {
            return Err(rusqlite::Error::InvalidColumnType(
                10,
                "state".into(),
                rusqlite::types::Type::Text,
            ));
        }
    })
}

fn category_str(category: EntryCategory) -> &'static str {
    match category {
        EntryCategory::Folder => "folder",
        EntryCategory::Video => "video",
        EntryCategory::Image => "image",
        EntryCategory::Audio => "audio",
        EntryCategory::Doc => "doc",
        EntryCategory::Archive => "archive",
        EntryCategory::Other => "other",
    }
}

fn category_from(value: &str) -> rusqlite::Result<EntryCategory> {
    Ok(match value {
        "folder" => EntryCategory::Folder,
        "video" => EntryCategory::Video,
        "image" => EntryCategory::Image,
        "audio" => EntryCategory::Audio,
        "doc" => EntryCategory::Doc,
        "archive" => EntryCategory::Archive,
        "other" => EntryCategory::Other,
        _ => {
            return Err(rusqlite::Error::InvalidColumnType(
                6,
                "category".into(),
                rusqlite::types::Type::Text,
            ));
        }
    })
}

fn staging_str(state: StagingState) -> &'static str {
    match state {
        StagingState::None => "none",
        StagingState::Owned => "owned",
        StagingState::Committing => "committing",
        StagingState::Absent => "absent",
    }
}

fn staging_from(value: &str) -> rusqlite::Result<StagingState> {
    Ok(match value {
        "none" => StagingState::None,
        "owned" => StagingState::Owned,
        "committing" => StagingState::Committing,
        "absent" => StagingState::Absent,
        _ => {
            return Err(rusqlite::Error::InvalidColumnType(
                13,
                "staging_state".into(),
                rusqlite::types::Type::Text,
            ));
        }
    })
}

fn identity_from(serial: Option<String>, index: Option<String>) -> Option<FileIdentity> {
    Some(FileIdentity {
        volume_serial: serial?,
        file_index: index?,
    })
}

fn task_from_row(row: &Row<'_>) -> rusqlite::Result<TransferTask> {
    let staging_path: Option<String> = row.get(11)?;
    let staging_owner: Option<String> = row.get(12)?;
    let staging = match (staging_path, staging_owner) {
        (Some(path), Some(owner)) => Some(StagingFile {
            path: PrivatePath(path),
            owner,
            identity: identity_from(row.get(21)?, row.get(22)?),
        }),
        _ => None,
    };
    let commit_candidate: Option<String> = row.get(16)?;
    let commit_source_path: Option<String> = row.get(18)?;
    let commit = match (commit_candidate, commit_source_path) {
        (Some(candidate), Some(source_path)) => Some(CommitIntent {
            candidate,
            expected_size: row.get::<_, i64>(17)? as u64,
            source_path: PrivatePath(source_path),
            source_identity: identity_from(row.get(19)?, row.get(20)?),
        }),
        _ => None,
    };
    let final_file = row.get::<_, Option<String>>(23)?.map(|path| FinalFile {
        path: PrivatePath(path),
        identity: identity_from(row.get(24).unwrap_or(None), row.get(25).unwrap_or(None)),
    });
    Ok(TransferTask {
        transfer_id: TransferId(row.get(0)?),
        account_scope: row.get(1)?,
        request_id: row.get(2)?,
        source_entry_id: EntryId(row.get(3)?),
        source_identity: row.get(4)?,
        display_name: row.get(5)?,
        category: category_from(&row.get::<_, String>(6)?)?,
        relative_dir: row.get(7)?,
        total_bytes: row.get::<_, Option<i64>>(8)?.map(|value| value as u64),
        transferred_bytes: row.get::<_, i64>(9)? as u64,
        state: state_from(&row.get::<_, String>(10)?)?,
        staging_state: staging_from(&row.get::<_, String>(13)?)?,
        staging,
        destination_path: PrivatePath(row.get(14)?),
        destination_label: row.get(15)?,
        commit,
        final_file,
        removal_intent: row.get::<_, i64>(26)? != 0,
        error_code: row.get(27)?,
        created_at_ms: row.get::<_, i64>(28)? as u64,
        updated_at_ms: row.get::<_, i64>(29)? as u64,
        completed_at_ms: row.get::<_, Option<i64>>(30)?.map(|value| value as u64),
    })
}

fn read_items(
    conn: &Connection,
    account: &str,
    request_id: &str,
) -> Result<Vec<RequestItem>, StorageError> {
    let mut statement = conn
        .prepare(
            "SELECT item_key, source_entry_id, outcome, transfer_id, error_code
             FROM transfer_request_items
             WHERE account_scope = ?1 AND request_id = ?2 ORDER BY rowid",
        )
        .map_err(|_| StorageError::Failed)?;
    let items = statement
        .query_map(params![account, request_id], |row| {
            let outcome: String = row.get(2)?;
            Ok(RequestItem {
                item_key: row.get(0)?,
                source_entry_id: EntryId(row.get(1)?),
                outcome: if outcome == "accepted" {
                    RequestItemOutcome::Accepted
                } else {
                    RequestItemOutcome::Rejected
                },
                transfer_id: row.get::<_, Option<String>>(3)?.map(TransferId),
                error_code: row.get(4)?,
            })
        })
        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
        .map_err(|_| StorageError::Failed)?;
    Ok(items)
}

fn insert_task(conn: &Connection, task: &TransferTask) -> Result<(), StorageError> {
    let staging = task.staging.as_ref();
    let commit = task.commit.as_ref();
    let final_file = task.final_file.as_ref();
    conn.execute(
        "INSERT INTO transfers (transfer_id, account_scope, request_id, source_entry_id,
           source_identity, display_name, category, relative_dir, total_bytes, transferred_bytes,
           state, staging_path, staging_owner, staging_state, destination_path, destination_label,
           commit_candidate, commit_expected_size, commit_source_path, commit_source_volume_serial,
           commit_source_file_index, staging_volume_serial, staging_file_index, final_path,
           final_volume_serial, final_file_index, removal_intent, error_code, created_at,
           updated_at, completed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                 ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31)",
        params![
            task.transfer_id.0,
            task.account_scope,
            task.request_id,
            task.source_entry_id.0,
            task.source_identity,
            task.display_name,
            category_str(task.category),
            task.relative_dir,
            task.total_bytes.map(|value| value as i64),
            task.transferred_bytes as i64,
            state_str(task.state),
            staging.map(|file| file.path.0.clone()),
            staging.map(|file| file.owner.clone()),
            staging_str(task.staging_state),
            task.destination_path.0,
            task.destination_label,
            commit.map(|intent| intent.candidate.clone()),
            commit.map(|intent| intent.expected_size as i64),
            commit.map(|intent| intent.source_path.0.clone()),
            commit.and_then(|intent| intent
                .source_identity
                .as_ref()
                .map(|id| id.volume_serial.clone())),
            commit.and_then(|intent| intent
                .source_identity
                .as_ref()
                .map(|id| id.file_index.clone())),
            staging.and_then(|file| file.identity.as_ref().map(|id| id.volume_serial.clone())),
            staging.and_then(|file| file.identity.as_ref().map(|id| id.file_index.clone())),
            final_file.map(|file| file.path.0.clone()),
            final_file.and_then(|file| file.identity.as_ref().map(|id| id.volume_serial.clone())),
            final_file.and_then(|file| file.identity.as_ref().map(|id| id.file_index.clone())),
            i64::from(task.removal_intent),
            task.error_code,
            task.created_at_ms as i64,
            task.updated_at_ms as i64,
            task.completed_at_ms.map(|value| value as i64),
        ],
    )
    .map_err(|_| StorageError::Failed)?;
    Ok(())
}

fn affected(rows: usize) -> Result<(), StorageError> {
    if rows == 1 {
        Ok(())
    } else {
        Err(StorageError::Failed)
    }
}

impl SqliteTransferStore {
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), StorageError>>();
        let path: PathBuf = path.to_path_buf();
        std::thread::Builder::new()
            .name("transfer-store".into())
            .spawn(move || {
                let initialized = Self::initialize(&path);
                let mut conn = match initialized {
                    Ok(conn) => {
                        let _ = init_tx.send(Ok(()));
                        conn
                    }
                    Err(error) => {
                        let _ = init_tx.send(Err(error));
                        return;
                    }
                };
                while let Ok(job) = job_rx.recv() {
                    job(&mut conn);
                }
            })
            .map_err(|_| StorageError::Failed)?;
        init_rx.recv().map_err(|_| StorageError::Failed)??;
        Ok(Self {
            sender: Mutex::new(job_tx),
        })
    }

    fn initialize(path: &Path) -> Result<Connection, StorageError> {
        let mut conn = Connection::open(path).map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(|_| StorageError::Failed)?;
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
            .map_err(|_| StorageError::Failed)?;
        migrations::apply(&mut conn, migrations::MIGRATIONS)?;
        Self::recover_search_generations(&mut conn, now_ms() as i64)
            .map_err(|_| StorageError::Failed)?;
        Ok(conn)
    }

    fn call<T>(
        &self,
        job: impl FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
    {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.sender
            .lock()
            .unwrap()
            .send(Box::new(move |conn| {
                let _ = reply_tx.send(job(conn));
            }))
            .map_err(|_| StorageError::Failed)?;
        reply_rx.recv().map_err(|_| StorageError::Failed)?
    }

    pub fn health(&self) -> Result<(), StorageError> {
        self.call(|conn| {
            conn.query_row("SELECT 1", [], |row| row.get::<_, i64>(0))
                .map_err(|_| StorageError::Failed)?;
            Ok(())
        })
    }
}

impl TransferStore for SqliteTransferStore {
    fn load_uploads(
        &self,
        account: &str,
    ) -> Result<Vec<mypikpak_domain::transfers::UploadTaskRecord>, StorageError> {
        self.read_uploads(account)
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
        self.write_upload(record, previous, attempt)
    }
    fn find_request(
        &self,
        account: &str,
        request_id: &str,
    ) -> Result<Option<TransferRequestRecord>, StorageError> {
        let account = account.to_string();
        let request_id = request_id.to_string();
        self.call(move |conn| {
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
        self.call(move |conn| {
            let mut statement = conn
                .prepare(&format!(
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
        self.call(move |conn| {
            let mut statement = conn
                .prepare(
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
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET staging_state = 'absent', staging_path = NULL,
                       staging_owner = NULL, staging_volume_serial = NULL, staging_file_index = NULL,
                       commit_candidate = NULL, commit_expected_size = NULL, commit_source_path = NULL,
                       commit_source_volume_serial = NULL, commit_source_file_index = NULL,
                       updated_at = ?2
                     WHERE transfer_id = ?1",
                    params![id, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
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
                       commit_source_file_index = NULL, updated_at = ?2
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
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET state = 'removed', removal_intent = 0,
                       staging_state = 'absent', staging_path = NULL, staging_owner = NULL,
                       staging_volume_serial = NULL, staging_file_index = NULL,
                       commit_candidate = NULL, commit_expected_size = NULL, commit_source_path = NULL,
                       commit_source_volume_serial = NULL, commit_source_file_index = NULL,
                       updated_at = ?2
                     WHERE transfer_id = ?1",
                    params![id, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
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
