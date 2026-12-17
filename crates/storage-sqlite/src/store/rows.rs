use rusqlite::{Connection, Row, params};

use mypikpak_core::transfers::ports::StorageError;
use mypikpak_domain::{
    drive::{EntryCategory, EntryId, EntryKind},
    error::DomainError,
    transfers::{
        CommitIntent, FileIdentity, FinalFile, PrivatePath, RequestItem, RequestItemOutcome,
        StagingFile, StagingState, TransferId, TransferState, TransferTask,
    },
};

pub(super) const TRANSFER_COLUMNS: &str = "transfer_id, account_scope, request_id, source_entry_id, \
     source_identity, display_name, category, relative_dir, total_bytes, transferred_bytes, \
     state, staging_path, staging_owner, staging_state, destination_path, destination_label, \
     commit_candidate, commit_expected_size, commit_source_path, commit_source_volume_serial, \
     commit_source_file_index, staging_volume_serial, staging_file_index, final_path, \
     final_volume_serial, final_file_index, removal_intent, error_code, created_at, \
     updated_at, completed_at";
pub(super) fn state_str(state: TransferState) -> &'static str {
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

pub(super) fn state_from(value: &str) -> rusqlite::Result<TransferState> {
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

pub(super) fn category_str(category: EntryCategory) -> &'static str {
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

pub(super) fn kind_str(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Folder => "folder",
        EntryKind::File => "file",
    }
}

pub(super) fn kind_from(value: &str) -> Result<EntryKind, DomainError> {
    match value {
        "folder" => Ok(EntryKind::Folder),
        "file" => Ok(EntryKind::File),
        _ => Err(DomainError::StorageFailed),
    }
}

pub(super) fn category_from(value: &str) -> rusqlite::Result<EntryCategory> {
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

pub(super) fn staging_str(state: StagingState) -> &'static str {
    match state {
        StagingState::None => "none",
        StagingState::Owned => "owned",
        StagingState::Committing => "committing",
        StagingState::Absent => "absent",
    }
}

pub(super) fn staging_from(value: &str) -> rusqlite::Result<StagingState> {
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

pub(super) fn identity_from(serial: Option<String>, index: Option<String>) -> Option<FileIdentity> {
    Some(FileIdentity {
        volume_serial: serial?,
        file_index: index?,
    })
}

pub(super) fn task_from_row(row: &Row<'_>) -> rusqlite::Result<TransferTask> {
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

pub(super) fn read_items(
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

pub(super) fn insert_task(conn: &Connection, task: &TransferTask) -> Result<(), StorageError> {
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

pub(super) fn affected(rows: usize) -> Result<(), StorageError> {
    if rows == 1 {
        Ok(())
    } else {
        Err(StorageError::Failed)
    }
}
