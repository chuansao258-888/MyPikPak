use std::{
    collections::BTreeMap,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::cloud::ports::{
    ArchiveListRequest, ArchivePage, ArchiveRemote, CloudCreateRequest, CloudFuture,
    CloudListRequest, CloudListScope, CloudPage, CloudReceipt, CloudRemote, CloudTaskResult,
    ExtractReceipt, ExtractRequest, ExtractStatus,
};
use mypikpak_domain::{
    cloud::{
        ArchiveEntry, ArchiveExtractState, CloudTaskId, CloudTaskKind, CloudTaskRecord,
        CloudTaskState, TarPackReceipt, TarPackRequest, TarTaskSnapshot, TarTaskState,
    },
    error::DomainError,
    session::AccountScope,
    transfers::OperationId,
};

const CLOUD_TASKS: &str = include_str!("../../../specs/fixtures/cloud/tasks.tsv");
const ARCHIVE_ENTRIES: &str = include_str!("../../../specs/fixtures/archive/entries.tsv");
const CLOUD_PAGE_WIDTH: usize = 3;
const ARCHIVE_PAGE_WIDTH: usize = 4;
const FAKE_ARCHIVE_PASSWORD: &str = "synthetic-pass";
const DISAPPEARING_TASK: &str = "fixture-cloud-1";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloudScenario {
    #[default]
    Normal,
    RejectLines,
    CreateLostReceipt,
    ReconcileConfirmed,
    ReconcileUnknown,
    ReconcileFailed,
    ActiveDisappearsCompleted,
    ActiveDisappearsUnknown,
    ListDuplicateToken,
    ListCircularToken,
    RemoveRejected,
}

impl CloudScenario {
    pub fn parse(value: &str) -> Self {
        match value {
            "reject-lines" => Self::RejectLines,
            "create-lost-receipt" => Self::CreateLostReceipt,
            "reconcile-confirmed" => Self::ReconcileConfirmed,
            "reconcile-unknown" => Self::ReconcileUnknown,
            "reconcile-failed" => Self::ReconcileFailed,
            "active-disappears-completed" => Self::ActiveDisappearsCompleted,
            "active-disappears-unknown" => Self::ActiveDisappearsUnknown,
            "list-duplicate-token" => Self::ListDuplicateToken,
            "list-circular-token" => Self::ListCircularToken,
            "remove-rejected" => Self::RemoveRejected,
            _ => Self::Normal,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::RejectLines => "reject-lines",
            Self::CreateLostReceipt => "create-lost-receipt",
            Self::ReconcileConfirmed => "reconcile-confirmed",
            Self::ReconcileUnknown => "reconcile-unknown",
            Self::ReconcileFailed => "reconcile-failed",
            Self::ActiveDisappearsCompleted => "active-disappears-completed",
            Self::ActiveDisappearsUnknown => "active-disappears-unknown",
            Self::ListDuplicateToken => "list-duplicate-token",
            Self::ListCircularToken => "list-circular-token",
            Self::RemoveRejected => "remove-rejected",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArchiveScenario {
    #[default]
    ZipPlain,
    ZipEncrypted,
    WrongPassword,
    TimeoutBeforeExtractId,
    ExtractCompleted,
    ExtractCorrupted,
    UnsupportedFormat,
}

impl ArchiveScenario {
    pub fn parse(value: &str) -> Self {
        match value {
            "zip-encrypted" => Self::ZipEncrypted,
            "wrong-password" => Self::WrongPassword,
            "timeout-before-extract-id" => Self::TimeoutBeforeExtractId,
            "extract-completed" => Self::ExtractCompleted,
            "extract-corrupted" => Self::ExtractCorrupted,
            "unsupported-format" => Self::UnsupportedFormat,
            _ => Self::ZipPlain,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ZipPlain => "zip-plain",
            Self::ZipEncrypted => "zip-encrypted",
            Self::WrongPassword => "wrong-password",
            Self::TimeoutBeforeExtractId => "timeout-before-extract-id",
            Self::ExtractCompleted => "extract-completed",
            Self::ExtractCorrupted => "extract-corrupted",
            Self::UnsupportedFormat => "unsupported-format",
        }
    }
}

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

struct TaskRecord {
    account: &'static str,
    task_id: &'static str,
    kind: CloudTaskKind,
    state: CloudTaskState,
    name: &'static str,
    size: Option<u64>,
    progress: u32,
    error: Option<&'static str>,
}

fn fixture_tasks() -> impl Iterator<Item = TaskRecord> {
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

fn record_of(record: &TaskRecord) -> CloudTaskRecord {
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

struct CloudState {
    created: BTreeMap<String, CloudTaskRecord>,
    next: u64,
    active_seen: bool,
    tar: BTreeMap<String, TarTaskSnapshot>,
}

pub struct FakeCloud {
    scenario: CloudScenario,
    state: Mutex<CloudState>,
    creates: AtomicUsize,
    lists: AtomicUsize,
    gets: AtomicUsize,
    reconciles: AtomicUsize,
    removes: AtomicUsize,
    list_filters: Mutex<Vec<Option<String>>>,
}

impl Default for FakeCloud {
    fn default() -> Self {
        Self::new(CloudScenario::Normal)
    }
}

impl FakeCloud {
    pub fn new(scenario: CloudScenario) -> Self {
        Self {
            scenario,
            state: Mutex::new(CloudState {
                created: BTreeMap::new(),
                next: 0,
                active_seen: false,
                tar: BTreeMap::new(),
            }),
            creates: AtomicUsize::new(0),
            lists: AtomicUsize::new(0),
            gets: AtomicUsize::new(0),
            reconciles: AtomicUsize::new(0),
            removes: AtomicUsize::new(0),
            list_filters: Mutex::new(Vec::new()),
        }
    }

    pub fn list_filters(&self) -> Vec<Option<String>> {
        self.list_filters.lock().unwrap().clone()
    }

    pub fn counters(&self) -> (usize, usize, usize, usize, usize) {
        (
            self.creates.load(Relaxed),
            self.lists.load(Relaxed),
            self.gets.load(Relaxed),
            self.reconciles.load(Relaxed),
            self.removes.load(Relaxed),
        )
    }

    /// Seeds a status record for a restart harness.  The fake runtime keeps
    /// this fixture state in memory; production persistence remains owned by
    /// the desktop ledger.
    pub fn seed_tar_status(&self, snapshot: TarTaskSnapshot) {
        self.state
            .lock()
            .unwrap()
            .tar
            .insert(snapshot.operation_id.0.clone(), snapshot);
    }

    fn page(tasks: &[CloudTaskRecord], cursor: Option<&str>) -> Result<CloudPage, DomainError> {
        let offset = cursor
            .map(|value| {
                value
                    .parse::<usize>()
                    .map_err(|_| DomainError::InvalidInput)
            })
            .transpose()?
            .unwrap_or(0);
        let end = offset.saturating_add(CLOUD_PAGE_WIDTH);
        let next_cursor = (end < tasks.len()).then(|| end.to_string());
        Ok(CloudPage {
            tasks: tasks
                .iter()
                .skip(offset)
                .take(CLOUD_PAGE_WIDTH)
                .cloned()
                .collect(),
            next_cursor,
        })
    }

    fn cycle_page(&self, cursor: Option<&str>) -> Result<CloudPage, DomainError> {
        let all: Vec<CloudTaskRecord> = fixture_tasks()
            .filter(|record| record.state.is_active())
            .map(|record| record_of(&record))
            .collect();
        let first = all.first().cloned();
        let tasks = first.into_iter().collect();
        let next = match (self.scenario, cursor) {
            (CloudScenario::ListDuplicateToken, None) => "dup",
            (CloudScenario::ListDuplicateToken, Some("dup")) => "dup",
            (CloudScenario::ListCircularToken, None) => "a",
            (CloudScenario::ListCircularToken, Some("a")) => "b",
            (CloudScenario::ListCircularToken, Some("b")) => "a",
            _ => return Err(DomainError::InvalidInput),
        };
        Ok(CloudPage {
            tasks,
            next_cursor: Some(next.into()),
        })
    }

    fn list(&self, account: &str, request: CloudListRequest) -> Result<CloudPage, DomainError> {
        self.lists.fetch_add(1, Relaxed);
        self.list_filters
            .lock()
            .unwrap()
            .push(request.scope.phase_filter().map(str::to_owned));
        if matches!(
            self.scenario,
            CloudScenario::ListDuplicateToken | CloudScenario::ListCircularToken
        ) {
            return self.cycle_page(request.cursor.as_deref());
        }
        let mut state = self.state.lock().unwrap();
        let disappearing = matches!(
            self.scenario,
            CloudScenario::ActiveDisappearsCompleted | CloudScenario::ActiveDisappearsUnknown
        );
        let vanished = disappearing && state.active_seen;
        let mut tasks: Vec<CloudTaskRecord> = fixture_tasks()
            .filter(|record| record.account == account)
            .filter(|record| !(vanished && record.task_id == DISAPPEARING_TASK))
            .map(|record| record_of(&record))
            .collect();
        tasks.extend(state.created.values().cloned());
        if vanished && self.scenario == CloudScenario::ActiveDisappearsCompleted {
            let record = fixture_tasks()
                .find(|record| record.account == account && record.task_id == DISAPPEARING_TASK)
                .ok_or(DomainError::TaskNotFound)?;
            let mut completed = record_of(&record);
            completed.state = CloudTaskState::Completed;
            completed.progress_permille = 1000;
            tasks.push(completed);
        }
        if !matches!(request.scope, CloudListScope::Completed) {
            state.active_seen = true;
        }
        tasks.retain(|task| match request.scope {
            CloudListScope::Active => task.state.is_active(),
            CloudListScope::Completed => !task.state.is_active(),
            CloudListScope::All => true,
        });
        tasks.sort_by(|a, b| a.task_id.0.cmp(&b.task_id.0));
        Self::page(&tasks, request.cursor.as_deref())
    }

    fn task(&self, account: &str, task: &CloudTaskId) -> Result<CloudTaskRecord, DomainError> {
        self.gets.fetch_add(1, Relaxed);
        if let Some(task) = self.state.lock().unwrap().created.get(&task.0).cloned() {
            return Ok(task);
        }
        let record = fixture_tasks()
            .find(|record| record.account == account && record.task_id == task.0)
            .ok_or(DomainError::TaskNotFound)?;
        match self.scenario {
            CloudScenario::ActiveDisappearsUnknown if task.0 == DISAPPEARING_TASK => {
                Err(DomainError::TaskNotFound)
            }
            CloudScenario::ActiveDisappearsCompleted if task.0 == DISAPPEARING_TASK => {
                let mut completed = record_of(&record);
                completed.state = CloudTaskState::Completed;
                completed.progress_permille = 1000;
                Ok(completed)
            }
            _ => Ok(record_of(&record)),
        }
    }

    fn lost_receipt(&self) -> bool {
        matches!(
            self.scenario,
            CloudScenario::CreateLostReceipt
                | CloudScenario::ReconcileConfirmed
                | CloudScenario::ReconcileUnknown
        )
    }

    fn create(&self, request: CloudCreateRequest) -> Result<CloudReceipt, DomainError> {
        self.creates.fetch_add(1, Relaxed);
        match request.kind {
            CloudTaskKind::Torrent => {
                if request.text.is_some()
                    || request
                        .torrent_display
                        .as_deref()
                        .is_none_or(|name| name.trim().is_empty())
                {
                    return Err(DomainError::InvalidInput);
                }
            }
            CloudTaskKind::Url | CloudTaskKind::Magnet => {
                if request.torrent_display.is_some()
                    || request
                        .text
                        .as_deref()
                        .is_none_or(|text| text.trim().is_empty())
                {
                    return Err(DomainError::InvalidInput);
                }
            }
        }
        if self.scenario == CloudScenario::RejectLines
            && request
                .text
                .as_deref()
                .is_some_and(|text| text.to_ascii_lowercase().contains("reject"))
        {
            return Err(DomainError::InvalidInput);
        }
        if self.scenario == CloudScenario::ReconcileFailed {
            return Err(DomainError::OutcomeUnknown);
        }
        let mut state = self.state.lock().unwrap();
        if let Some(task) = state.created.get(&request.operation.0) {
            let task_id = task.task_id.clone();
            if self.lost_receipt() {
                return Err(DomainError::OutcomeUnknown);
            }
            return Ok(CloudReceipt { task_id });
        }
        state.next += 1;
        let index = state.next;
        let file_name = match request.kind {
            CloudTaskKind::Torrent => request.torrent_display.unwrap_or_default(),
            CloudTaskKind::Url => format!("cloud-link-{index}.bin"),
            CloudTaskKind::Magnet => format!("cloud-magnet-{index}.bin"),
        };
        let task = CloudTaskRecord {
            task_id: CloudTaskId(format!("cloud-task-{index}")),
            kind: request.kind,
            state: CloudTaskState::Queued,
            file_name,
            size_bytes: Some(index * 1024),
            progress_permille: 0,
            created_at_unix_ms: None,
            error_code: None,
        };
        state.created.insert(request.operation.0, task.clone());
        if self.lost_receipt() {
            return Err(DomainError::OutcomeUnknown);
        }
        Ok(CloudReceipt {
            task_id: task.task_id,
        })
    }

    fn result(&self, operation: &OperationId) -> Result<CloudTaskResult, DomainError> {
        self.reconciles.fetch_add(1, Relaxed);
        match self.scenario {
            CloudScenario::ReconcileUnknown => Ok(CloudTaskResult::Unknown),
            CloudScenario::ReconcileFailed => Ok(CloudTaskResult::Absent),
            _ => {
                let state = self.state.lock().unwrap();
                Ok(match state.created.get(&operation.0) {
                    Some(task) => CloudTaskResult::Confirmed(CloudReceipt {
                        task_id: task.task_id.clone(),
                    }),
                    None => CloudTaskResult::Absent,
                })
            }
        }
    }

    fn remove(&self, account: &str, task: &CloudTaskId) -> Result<(), DomainError> {
        self.removes.fetch_add(1, Relaxed);
        if self.scenario == CloudScenario::RemoveRejected {
            return Err(DomainError::NetworkFailed);
        }
        let mut state = self.state.lock().unwrap();
        let created = state
            .created
            .iter()
            .find(|(_, record)| record.task_id == *task)
            .map(|(operation, _)| operation.clone());
        if let Some(operation) = created {
            state.created.remove(&operation);
            return Ok(());
        }
        if fixture_tasks().any(|record| record.account == account && record.task_id == task.0) {
            return Ok(());
        }
        Err(DomainError::TaskNotFound)
    }
}

impl CloudRemote for FakeCloud {
    fn create_tar_pack<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: &'a TarPackRequest,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarPackReceipt> {
        Box::pin(async move {
            self.creates.fetch_add(1, Relaxed);
            let mut state = self.state.lock().unwrap();
            state
                .tar
                .entry(operation.0.clone())
                .or_insert(TarTaskSnapshot {
                    operation_id: operation.clone(),
                    state: TarTaskState::Pending,
                    file_name: Some(request.file_name.clone()),
                    origin_label: request.origin_folder_id.clone(),
                    error_code: None,
                });
            Ok(TarPackReceipt {
                remote_task_id: None,
            })
        })
    }
    fn get_tar_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarTaskSnapshot> {
        Box::pin(async move {
            self.gets.fetch_add(1, Relaxed);
            let mut state = self.state.lock().unwrap();
            let task = state
                .tar
                .get_mut(&operation.0)
                .ok_or(DomainError::TaskNotFound)?;
            task.state = match task.state {
                TarTaskState::Pending => TarTaskState::Running,
                TarTaskState::Running => TarTaskState::Confirmed,
                value => value,
            };
            Ok(task.clone())
        })
    }
    fn create_task<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: CloudCreateRequest,
    ) -> CloudFuture<'a, CloudReceipt> {
        Box::pin(async move { self.create(request) })
    }

    fn list_tasks<'a>(
        &'a self,
        account: &'a AccountScope,
        request: CloudListRequest,
    ) -> CloudFuture<'a, CloudPage> {
        Box::pin(async move { self.list(account, request) })
    }

    fn get_task<'a>(
        &'a self,
        account: &'a AccountScope,
        task: &'a CloudTaskId,
    ) -> CloudFuture<'a, CloudTaskRecord> {
        Box::pin(async move { self.task(account, task) })
    }

    fn get_task_result<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, CloudTaskResult> {
        Box::pin(async move { self.result(operation) })
    }

    fn remove_task_record<'a>(
        &'a self,
        account: &'a AccountScope,
        task: &'a CloudTaskId,
    ) -> CloudFuture<'a, ()> {
        Box::pin(async move { self.remove(account, task) })
    }
}

struct ArchiveRecord {
    account: &'static str,
    archive_id: &'static str,
    archive_name: &'static str,
    encrypted: bool,
    parent: &'static str,
    path: &'static str,
    directory: bool,
    size: u64,
}

fn archive_records() -> impl Iterator<Item = ArchiveRecord> {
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

struct ExtractProgress {
    total: u32,
    polls: u32,
}

#[derive(Default)]
struct ArchiveState {
    extracts: BTreeMap<String, ExtractProgress>,
}

pub struct FakeArchive {
    scenario: ArchiveScenario,
    state: Mutex<ArchiveState>,
    lists: AtomicUsize,
    extracts: AtomicUsize,
    statuses: AtomicUsize,
}

impl Default for FakeArchive {
    fn default() -> Self {
        Self::new(ArchiveScenario::ZipPlain)
    }
}

impl FakeArchive {
    pub fn new(scenario: ArchiveScenario) -> Self {
        Self {
            scenario,
            state: Mutex::new(ArchiveState::default()),
            lists: AtomicUsize::new(0),
            extracts: AtomicUsize::new(0),
            statuses: AtomicUsize::new(0),
        }
    }

    pub fn counters(&self) -> (usize, usize, usize) {
        (
            self.lists.load(Relaxed),
            self.extracts.load(Relaxed),
            self.statuses.load(Relaxed),
        )
    }

    fn password_check(
        &self,
        encrypted: bool,
        password: Option<&mypikpak_domain::cloud::SecretPassword>,
    ) -> Result<(), DomainError> {
        if !encrypted && self.scenario != ArchiveScenario::WrongPassword {
            return Ok(());
        }
        let Some(password) = password else {
            return Err(DomainError::ArchivePasswordRequired);
        };
        if self.scenario == ArchiveScenario::WrongPassword
            || password.expose() != FAKE_ARCHIVE_PASSWORD
        {
            return Err(DomainError::ArchivePasswordIncorrect);
        }
        Ok(())
    }

    fn list_entries(
        &self,
        account: &str,
        request: ArchiveListRequest,
    ) -> Result<ArchivePage, DomainError> {
        self.lists.fetch_add(1, Relaxed);
        let records: Vec<_> = archive_records()
            .filter(|record| {
                record.account == account && record.archive_id == request.archive_file_id
            })
            .collect();
        let first = records.first().ok_or(DomainError::DriveNotFound)?;
        if self.scenario == ArchiveScenario::UnsupportedFormat {
            return Err(DomainError::ArchiveUnsupported);
        }
        self.password_check(first.encrypted, request.password.as_ref())?;
        let parent = if request.inner_path.is_empty() {
            "__root__"
        } else {
            request.inner_path.as_str()
        };
        if !records.iter().any(|record| record.parent == parent) {
            return Err(DomainError::DriveNotFound);
        }
        let entries: Vec<ArchiveEntry> = records
            .iter()
            .filter(|record| record.parent == parent)
            .map(|record| ArchiveEntry {
                path: record.path.into(),
                is_directory: record.directory,
                size_bytes: record.size,
                modified_at_unix_ms: None,
            })
            .collect();
        let offset = request
            .cursor
            .as_deref()
            .map(|value| {
                value
                    .parse::<usize>()
                    .map_err(|_| DomainError::InvalidInput)
            })
            .transpose()?
            .unwrap_or(0);
        let end = offset.saturating_add(ARCHIVE_PAGE_WIDTH);
        let next_cursor = (end < entries.len()).then(|| end.to_string());
        Ok(ArchivePage {
            archive_name: first.archive_name.into(),
            encrypted: first.encrypted,
            entries: entries
                .into_iter()
                .skip(offset)
                .take(ARCHIVE_PAGE_WIDTH)
                .collect(),
            next_cursor,
        })
    }

    fn start_extract(
        &self,
        account: &str,
        request: ExtractRequest,
    ) -> Result<ExtractReceipt, DomainError> {
        self.extracts.fetch_add(1, Relaxed);
        let records: Vec<_> = archive_records()
            .filter(|record| {
                record.account == account && record.archive_id == request.archive_file_id
            })
            .collect();
        let first = records.first().ok_or(DomainError::DriveNotFound)?;
        if self.scenario == ArchiveScenario::UnsupportedFormat {
            return Err(DomainError::ArchiveUnsupported);
        }
        self.password_check(first.encrypted, request.password.as_ref())?;
        if request.selected_paths.is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let total =
            u32::try_from(request.selected_paths.len()).map_err(|_| DomainError::InvalidInput)?;
        let mut state = self.state.lock().unwrap();
        state
            .extracts
            .entry(request.operation.0.clone())
            .or_insert(ExtractProgress { total, polls: 0 });
        if self.scenario == ArchiveScenario::TimeoutBeforeExtractId {
            return Err(DomainError::OutcomeUnknown);
        }
        Ok(ExtractReceipt {
            extract_id: format!("extract-{}", request.operation.0),
        })
    }
}

impl ArchiveRemote for FakeArchive {
    fn list_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        request: ArchiveListRequest,
    ) -> CloudFuture<'a, ArchivePage> {
        Box::pin(async move { self.list_entries(account, request) })
    }

    fn start_extract<'a>(
        &'a self,
        account: &'a AccountScope,
        request: ExtractRequest,
    ) -> CloudFuture<'a, ExtractReceipt> {
        Box::pin(async move { self.start_extract(account, request) })
    }

    fn get_extract_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, ExtractStatus> {
        Box::pin(async move {
            self.statuses.fetch_add(1, Relaxed);
            let mut state = self.state.lock().unwrap();
            let progress = state
                .extracts
                .get_mut(&operation.0)
                .ok_or(DomainError::TaskNotFound)?;
            progress.polls += 1;
            let (state, completed_count) = if self.scenario == ArchiveScenario::ExtractCorrupted {
                (ArchiveExtractState::FailedCorrupted, 0)
            } else if progress.polls >= 2 || self.scenario == ArchiveScenario::ExtractCompleted {
                (ArchiveExtractState::Completed, progress.total)
            } else {
                (ArchiveExtractState::Extracting, progress.total / 2)
            };
            Ok(ExtractStatus {
                state,
                completed_count,
                total_count: progress.total,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use mypikpak_domain::cloud::SecretPassword;

    use super::*;

    const ACCOUNT: &str = "synthetic-a";

    fn create_request(
        operation: &str,
        kind: CloudTaskKind,
        text: Option<&str>,
        torrent: Option<&str>,
    ) -> CloudCreateRequest {
        CloudCreateRequest {
            operation: OperationId(operation.into()),
            kind,
            text: text.map(str::to_string),
            torrent_display: torrent.map(str::to_string),
            target_folder_id: None,
        }
    }

    fn list(api: &FakeCloud, scope: CloudListScope, cursor: Option<&str>) -> CloudPage {
        api.list(
            ACCOUNT,
            CloudListRequest {
                scope,
                cursor: cursor.map(str::to_string),
            },
        )
        .unwrap()
    }

    #[test]
    fn scenario_names_round_trip_and_unknown_values_fall_back() {
        let cloud = [
            CloudScenario::Normal,
            CloudScenario::RejectLines,
            CloudScenario::CreateLostReceipt,
            CloudScenario::ReconcileConfirmed,
            CloudScenario::ReconcileUnknown,
            CloudScenario::ReconcileFailed,
            CloudScenario::ActiveDisappearsCompleted,
            CloudScenario::ActiveDisappearsUnknown,
            CloudScenario::ListDuplicateToken,
            CloudScenario::ListCircularToken,
            CloudScenario::RemoveRejected,
        ];
        for scenario in cloud {
            assert_eq!(CloudScenario::parse(scenario.name()), scenario);
        }
        assert_eq!(CloudScenario::parse("missing"), CloudScenario::Normal);
        let archive = [
            ArchiveScenario::ZipPlain,
            ArchiveScenario::ZipEncrypted,
            ArchiveScenario::WrongPassword,
            ArchiveScenario::TimeoutBeforeExtractId,
            ArchiveScenario::ExtractCompleted,
            ArchiveScenario::ExtractCorrupted,
            ArchiveScenario::UnsupportedFormat,
        ];
        for scenario in archive {
            assert_eq!(ArchiveScenario::parse(scenario.name()), scenario);
        }
        assert_eq!(ArchiveScenario::parse("missing"), ArchiveScenario::ZipPlain);
    }

    #[test]
    fn scopes_and_cursors_are_deterministic_and_account_scoped() {
        let api = FakeCloud::default();
        let active = list(&api, CloudListScope::Active, None);
        assert_eq!(active.tasks.len(), 2);
        assert!(active.next_cursor.is_none());
        assert!(active.tasks.iter().all(|task| task.state.is_active()));
        let completed = list(&api, CloudListScope::Completed, None);
        assert_eq!(completed.tasks.len(), 2);
        assert_eq!(completed.tasks[0].task_id.0, "fixture-cloud-3");
        assert_eq!(
            completed.tasks[1].error_code.as_deref(),
            Some("cloud_source_invalid")
        );
        let first = list(&api, CloudListScope::All, None);
        assert_eq!(first.tasks.len(), CLOUD_PAGE_WIDTH);
        assert_eq!(first.next_cursor.as_deref(), Some("3"));
        let second = list(&api, CloudListScope::All, first.next_cursor.as_deref());
        assert_eq!(second.tasks.len(), 1);
        assert!(second.next_cursor.is_none());
        let other = api
            .list(
                "synthetic-b",
                CloudListRequest {
                    scope: CloudListScope::Active,
                    cursor: None,
                },
            )
            .unwrap();
        assert_eq!(other.tasks.len(), 1);
        assert_eq!(api.counters(), (0, 5, 0, 0, 0));
        assert_eq!(
            api.list_filters(),
            vec![
                Some("PHASE_TYPE_PENDING,PHASE_TYPE_RUNNING,PHASE_TYPE_ERROR".to_string()),
                Some("PHASE_TYPE_COMPLETE".to_string()),
                None,
                None,
                Some("PHASE_TYPE_PENDING,PHASE_TYPE_RUNNING,PHASE_TYPE_ERROR".to_string()),
            ]
        );
    }

    #[test]
    fn created_tasks_replay_by_operation_and_lost_receipts_reconcile() {
        let api = FakeCloud::new(CloudScenario::CreateLostReceipt);
        let request = create_request("op-cloud-1", CloudTaskKind::Url, Some("https://a/b"), None);
        assert_eq!(
            api.create(request.clone()).err(),
            Some(DomainError::OutcomeUnknown)
        );
        assert_eq!(api.create(request).err(), Some(DomainError::OutcomeUnknown));
        assert_eq!(api.counters().0, 2);
        assert_eq!(list(&api, CloudListScope::Active, None).tasks.len(), 3);
        let result = api.result(&OperationId("op-cloud-1".into())).unwrap();
        match result {
            CloudTaskResult::Confirmed(receipt) => assert_eq!(receipt.task_id.0, "cloud-task-1"),
            other => panic!("unexpected reconcile result: {other:?}"),
        }
        api.remove("synthetic-a", &CloudTaskId("cloud-task-1".into()))
            .unwrap();
        assert_eq!(list(&api, CloudListScope::Active, None).tasks.len(), 2);
        assert_eq!(
            api.remove("synthetic-a", &CloudTaskId("cloud-task-1".into()))
                .err(),
            Some(DomainError::TaskNotFound)
        );
        assert_eq!(
            api.create(create_request(
                "op-torrent",
                CloudTaskKind::Torrent,
                Some("https://not-allowed"),
                Some("包.torrent")
            ))
            .err(),
            Some(DomainError::InvalidInput)
        );
        assert_eq!(
            api.create(create_request(
                "op-empty",
                CloudTaskKind::Magnet,
                Some(" "),
                None
            ))
            .err(),
            Some(DomainError::InvalidInput)
        );
    }

    #[test]
    fn rejecting_and_unknown_or_failed_reconcile_scenarios_are_distinct() {
        let rejecting = FakeCloud::new(CloudScenario::RejectLines);
        assert_eq!(
            rejecting
                .create(create_request(
                    "op-1",
                    CloudTaskKind::Magnet,
                    Some("magnet:?xt=urn:btih:REJECT"),
                    None
                ))
                .err(),
            Some(DomainError::InvalidInput)
        );
        assert!(
            rejecting
                .create(create_request(
                    "op-2",
                    CloudTaskKind::Magnet,
                    Some("magnet:?xt=urn:btih:keep"),
                    None
                ))
                .is_ok()
        );
        let unknown = FakeCloud::new(CloudScenario::ReconcileUnknown);
        assert_eq!(
            unknown
                .create(create_request(
                    "op-3",
                    CloudTaskKind::Url,
                    Some("https://a/b"),
                    None
                ))
                .err(),
            Some(DomainError::OutcomeUnknown)
        );
        assert_eq!(
            unknown.result(&OperationId("op-3".into())).unwrap(),
            CloudTaskResult::Unknown
        );
        let failed = FakeCloud::new(CloudScenario::ReconcileFailed);
        assert_eq!(
            failed
                .create(create_request(
                    "op-4",
                    CloudTaskKind::Url,
                    Some("https://a/b"),
                    None
                ))
                .err(),
            Some(DomainError::OutcomeUnknown)
        );
        assert_eq!(
            failed.result(&OperationId("op-4".into())).unwrap(),
            CloudTaskResult::Absent
        );
    }

    #[test]
    fn vanishing_active_tasks_resolve_by_id_only_after_the_first_listing() {
        for (scenario, expected) in [
            (
                CloudScenario::ActiveDisappearsCompleted,
                Some(CloudTaskState::Completed),
            ),
            (CloudScenario::ActiveDisappearsUnknown, None),
        ] {
            let api = FakeCloud::new(scenario);
            let first = list(&api, CloudListScope::Active, None);
            assert!(
                first
                    .tasks
                    .iter()
                    .any(|task| task.task_id.0 == DISAPPEARING_TASK)
            );
            let second = list(&api, CloudListScope::Active, None);
            assert!(
                second
                    .tasks
                    .iter()
                    .all(|task| task.task_id.0 != DISAPPEARING_TASK)
            );
            let probed = api.task(ACCOUNT, &CloudTaskId(DISAPPEARING_TASK.into()));
            match expected {
                Some(state) => assert_eq!(probed.unwrap().state, state),
                None => assert_eq!(probed.err(), Some(DomainError::TaskNotFound)),
            }
        }
    }

    #[test]
    fn cyclic_and_duplicate_cursors_repeat_the_same_token() {
        let duplicate = FakeCloud::new(CloudScenario::ListDuplicateToken);
        let first = list(&duplicate, CloudListScope::Active, None);
        assert_eq!(first.next_cursor.as_deref(), Some("dup"));
        let second = list(
            &duplicate,
            CloudListScope::Active,
            first.next_cursor.as_deref(),
        );
        assert_eq!(second.next_cursor.as_deref(), Some("dup"));
        let circular = FakeCloud::new(CloudScenario::ListCircularToken);
        let a = list(&circular, CloudListScope::Active, None);
        assert_eq!(a.next_cursor.as_deref(), Some("a"));
        let b = list(&circular, CloudListScope::Active, a.next_cursor.as_deref());
        assert_eq!(b.next_cursor.as_deref(), Some("b"));
        let again = list(&circular, CloudListScope::Active, b.next_cursor.as_deref());
        assert_eq!(again.next_cursor.as_deref(), Some("a"));
        assert_eq!(
            circular
                .list(
                    ACCOUNT,
                    CloudListRequest {
                        scope: CloudListScope::Active,
                        cursor: Some("unknown".into()),
                    },
                )
                .err(),
            Some(DomainError::InvalidInput)
        );
    }

    fn archive_page(
        api: &FakeArchive,
        archive: &str,
        inner: &str,
        cursor: Option<&str>,
        password: Option<&str>,
    ) -> Result<ArchivePage, DomainError> {
        api.list_entries(
            ACCOUNT,
            ArchiveListRequest {
                archive_file_id: archive.into(),
                inner_path: inner.into(),
                cursor: cursor.map(str::to_string),
                password: password.map(|value| SecretPassword::new(value.into())),
            },
        )
    }

    #[test]
    fn archive_listing_pages_and_returns_raw_paths_for_the_service_to_filter() {
        let api = FakeArchive::default();
        let first = archive_page(&api, "fixture-archive-1", "", None, None).unwrap();
        assert_eq!(first.archive_name, "归档包.zip");
        assert!(!first.encrypted);
        assert_eq!(first.entries.len(), ARCHIVE_PAGE_WIDTH);
        assert_eq!(first.entries[0].path, "docs");
        assert!(first.entries[0].is_directory);
        assert_eq!(first.next_cursor.as_deref(), Some("4"));
        let mut paths = Vec::new();
        let mut cursor = first.next_cursor;
        while let Some(token) = cursor {
            let page = archive_page(&api, "fixture-archive-1", "", Some(&token), None).unwrap();
            cursor = page.next_cursor;
            paths.extend(page.entries.into_iter().map(|entry| entry.path));
        }
        assert_eq!(paths.len(), 5);
        for malicious in [
            "../escape.bin",
            "/abs.bin",
            "C:evil.exe",
            "back\\\\slash.bin",
        ] {
            assert!(
                paths.contains(&malicious.to_string()),
                "missing {malicious}"
            );
        }
        let docs = archive_page(&api, "fixture-archive-1", "docs", None, None).unwrap();
        assert_eq!(docs.entries.len(), 3);
        assert!(
            docs.entries
                .iter()
                .any(|entry| entry.path == "docs/../../evil.sh")
        );
        assert_eq!(
            archive_page(&api, "fixture-archive-1", "missing", None, None).err(),
            Some(DomainError::DriveNotFound)
        );
        assert_eq!(
            archive_page(&api, "fixture-archive-9", "", None, None).err(),
            Some(DomainError::DriveNotFound)
        );
    }

    #[test]
    fn encrypted_archives_require_the_fixed_synthetic_password() {
        let api = FakeArchive::new(ArchiveScenario::ZipEncrypted);
        assert_eq!(
            archive_page(&api, "fixture-archive-2", "", None, None).err(),
            Some(DomainError::ArchivePasswordRequired)
        );
        assert_eq!(
            archive_page(&api, "fixture-archive-2", "", None, Some("nope")).err(),
            Some(DomainError::ArchivePasswordIncorrect)
        );
        let page = archive_page(
            &api,
            "fixture-archive-2",
            "",
            None,
            Some(FAKE_ARCHIVE_PASSWORD),
        )
        .unwrap();
        assert!(page.encrypted);
        assert_eq!(page.entries.len(), 1);
        let wrong = FakeArchive::new(ArchiveScenario::WrongPassword);
        assert_eq!(
            archive_page(&wrong, "fixture-archive-1", "", None, None).err(),
            Some(DomainError::ArchivePasswordRequired)
        );
        assert_eq!(
            archive_page(
                &wrong,
                "fixture-archive-1",
                "",
                None,
                Some(FAKE_ARCHIVE_PASSWORD)
            )
            .err(),
            Some(DomainError::ArchivePasswordIncorrect)
        );
    }

    fn extract_request(operation: &str, archive: &str, password: Option<&str>) -> ExtractRequest {
        ExtractRequest {
            operation: OperationId(operation.into()),
            archive_file_id: archive.into(),
            target_folder_id: "fixture-folder-travel".into(),
            selected_paths: vec!["docs".into(), "readme.txt".into()],
            password: password.map(|value| SecretPassword::new(value.into())),
        }
    }

    #[tokio::test]
    async fn extract_progresses_and_terminal_failures_are_visible() {
        let account = ACCOUNT.to_string();
        let api = FakeArchive::default();
        let receipt = api
            .start_extract(ACCOUNT, extract_request("op-x", "fixture-archive-1", None))
            .unwrap();
        assert_eq!(receipt.extract_id, "extract-op-x");
        let operation = OperationId("op-x".into());
        let first = api.get_extract_status(&account, &operation).await.unwrap();
        assert_eq!(first.state, ArchiveExtractState::Extracting);
        assert_eq!((first.completed_count, first.total_count), (1, 2));
        let second = api.get_extract_status(&account, &operation).await.unwrap();
        assert_eq!(second.state, ArchiveExtractState::Completed);
        assert_eq!(second.completed_count, 2);
        assert_eq!(
            api.get_extract_status(&account, &OperationId("missing".into()))
                .await
                .err(),
            Some(DomainError::TaskNotFound)
        );

        let corrupted = FakeArchive::new(ArchiveScenario::ExtractCorrupted);
        corrupted
            .start_extract(ACCOUNT, extract_request("op-c", "fixture-archive-1", None))
            .unwrap();
        let status = corrupted
            .get_extract_status(&account, &OperationId("op-c".into()))
            .await
            .unwrap();
        assert_eq!(status.state, ArchiveExtractState::FailedCorrupted);

        let lost = FakeArchive::new(ArchiveScenario::TimeoutBeforeExtractId);
        assert_eq!(
            lost.start_extract(ACCOUNT, extract_request("op-l", "fixture-archive-1", None))
                .err(),
            Some(DomainError::OutcomeUnknown)
        );
        assert_eq!(
            lost.get_extract_status(&account, &OperationId("op-l".into()))
                .await
                .unwrap()
                .state,
            ArchiveExtractState::Extracting
        );
        assert_eq!(lost.counters(), (0, 1, 1));
    }

    #[test]
    fn unsupported_and_wrong_password_extractions_never_start() {
        let unsupported = FakeArchive::new(ArchiveScenario::UnsupportedFormat);
        assert_eq!(
            unsupported
                .list_entries(
                    ACCOUNT,
                    ArchiveListRequest {
                        archive_file_id: "fixture-archive-1".into(),
                        inner_path: String::new(),
                        cursor: None,
                        password: None,
                    },
                )
                .err(),
            Some(DomainError::ArchiveUnsupported)
        );
        let wrong = FakeArchive::new(ArchiveScenario::WrongPassword);
        assert_eq!(
            wrong
                .start_extract(
                    ACCOUNT,
                    extract_request("op-w", "fixture-archive-1", Some(FAKE_ARCHIVE_PASSWORD))
                )
                .err(),
            Some(DomainError::ArchivePasswordIncorrect)
        );
        assert_eq!(wrong.counters(), (0, 1, 0));
    }
}
