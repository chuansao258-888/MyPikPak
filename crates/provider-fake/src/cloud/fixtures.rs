use mypikpak_domain::cloud::{CloudTaskId, CloudTaskKind, CloudTaskRecord, CloudTaskState};

pub(super) const CLOUD_TASKS: &str = include_str!("../../../../specs/fixtures/cloud/tasks.tsv");
pub(super) const ARCHIVE_ENTRIES: &str =
    include_str!("../../../../specs/fixtures/archive/entries.tsv");
pub(super) const FAKE_ARCHIVE_PASSWORD: &str = "synthetic-pass";
pub(super) const DISAPPEARING_TASK: &str = "fixture-cloud-1";
pub(super) use crate::limits::{ARCHIVE_PAGE_WIDTH, CLOUD_PAGE_WIDTH};

fn task_kind(value: &str) -> Option<CloudTaskKind> {
    match value {
        "url" => Some(CloudTaskKind::Url),
        "magnet" => Some(CloudTaskKind::Magnet),
        "torrent" => Some(CloudTaskKind::Torrent),
        _ => None,
    }
}

fn task_state(value: &str) -> Option<CloudTaskState> {
    match value {
        "queued" => Some(CloudTaskState::Queued),
        "running" => Some(CloudTaskState::Running),
        "paused" => Some(CloudTaskState::Paused),
        "completed" => Some(CloudTaskState::Completed),
        "failed" => Some(CloudTaskState::Failed),
        "removed" => Some(CloudTaskState::Removed),
        "outcome_unknown" => Some(CloudTaskState::OutcomeUnknown),
        _ => None,
    }
}

pub(super) struct TaskRecord {
    pub(super) account: &'static str,
    pub(super) task_id: &'static str,
    kind: CloudTaskKind,
    pub(super) state: CloudTaskState,
    name: &'static str,
    size: Option<u64>,
    progress: u32,
    error: Option<&'static str>,
}

pub(super) fn fixture_tasks() -> impl Iterator<Item = TaskRecord> {
    CLOUD_TASKS.lines().skip(1).filter_map(|line| {
        let columns: Vec<_> = line.split('\t').collect();
        let [account, task_id, kind, state, name, size, progress, error] = columns[..] else {
            return None;
        };
        let size = if size.is_empty() {
            None
        } else {
            Some(size.parse().ok()?)
        };
        Some(TaskRecord {
            account,
            task_id,
            kind: task_kind(kind)?,
            state: task_state(state)?,
            name,
            size,
            progress: progress.parse().ok()?,
            error: (!error.is_empty()).then_some(error),
        })
    })
}

pub(super) fn record_of(record: &TaskRecord) -> CloudTaskRecord {
    CloudTaskRecord {
        task_id: CloudTaskId(record.task_id.into()),
        kind: record.kind,
        state: record.state,
        file_name: record.name.into(),
        file_id: None,
        size_bytes: record.size,
        progress_permille: record.progress,
        created_at_unix_ms: None,
        error_code: record.error.map(str::to_string),
    }
}

pub(super) struct ArchiveRecord {
    pub(super) account: &'static str,
    pub(super) archive_id: &'static str,
    pub(super) archive_name: &'static str,
    pub(super) encrypted: bool,
    pub(super) parent: &'static str,
    pub(super) path: &'static str,
    pub(super) directory: bool,
    pub(super) size: u64,
}

pub(super) fn archive_records() -> impl Iterator<Item = ArchiveRecord> {
    ARCHIVE_ENTRIES.lines().skip(1).filter_map(|line| {
        let columns: Vec<_> = line.split('\t').collect();
        let [
            account,
            archive_id,
            archive_name,
            encrypted,
            parent,
            path,
            kind,
            size,
            _modified,
        ] = columns[..]
        else {
            return None;
        };
        Some(ArchiveRecord {
            account,
            archive_id,
            archive_name,
            encrypted: encrypted == "1",
            parent,
            path,
            directory: kind == "folder",
            size: size.parse().ok()?,
        })
    })
}
