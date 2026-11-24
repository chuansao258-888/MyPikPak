use mypikpak_domain::cloud::{CloudTaskId, CloudTaskKind, CloudTaskRecord, CloudTaskState};

pub(super) const CLOUD_TASKS: &str = include_str!("../../../../specs/fixtures/cloud/tasks.tsv");
pub(super) const ARCHIVE_ENTRIES: &str =
    include_str!("../../../../specs/fixtures/archive/entries.tsv");
pub(super) const CLOUD_PAGE_WIDTH: usize = 3;
pub(super) const ARCHIVE_PAGE_WIDTH: usize = 4;
pub(super) const FAKE_ARCHIVE_PASSWORD: &str = "synthetic-pass";
pub(super) const DISAPPEARING_TASK: &str = "fixture-cloud-1";

fn task_kind(value: &str) -> CloudTaskKind {
    match value {
        "url" => CloudTaskKind::Url,
        "magnet" => CloudTaskKind::Magnet,
        "torrent" => CloudTaskKind::Torrent,
        _ => panic!("invalid synthetic cloud task kind"),
    }
}

fn task_state(value: &str) -> CloudTaskState {
    match value {
        "queued" => CloudTaskState::Queued,
        "running" => CloudTaskState::Running,
        "paused" => CloudTaskState::Paused,
        "completed" => CloudTaskState::Completed,
        "failed" => CloudTaskState::Failed,
        "removed" => CloudTaskState::Removed,
        "outcome_unknown" => CloudTaskState::OutcomeUnknown,
        _ => panic!("invalid synthetic cloud task state"),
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
    CLOUD_TASKS.lines().skip(1).map(|line| {
        let columns: Vec<_> = line.split('\t').collect();
        let [account, task_id, kind, state, name, size, progress, error] = columns[..] else {
            panic!("invalid synthetic cloud task record");
        };
        TaskRecord {
            account,
            task_id,
            kind: task_kind(kind),
            state: task_state(state),
            name,
            size: (!size.is_empty()).then(|| size.parse().expect("synthetic cloud task size")),
            progress: progress.parse().expect("synthetic cloud task progress"),
            error: (!error.is_empty()).then_some(error),
        }
    })
}

pub(super) fn record_of(record: &TaskRecord) -> CloudTaskRecord {
    CloudTaskRecord {
        task_id: CloudTaskId(record.task_id.into()),
        kind: record.kind,
        state: record.state,
        file_name: record.name.into(),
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
    ARCHIVE_ENTRIES.lines().skip(1).map(|line| {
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
            panic!("invalid synthetic archive record");
        };
        ArchiveRecord {
            account,
            archive_id,
            archive_name,
            encrypted: encrypted == "1",
            parent,
            path,
            directory: kind == "folder",
            size: size.parse().expect("synthetic archive entry size"),
        }
    })
}
