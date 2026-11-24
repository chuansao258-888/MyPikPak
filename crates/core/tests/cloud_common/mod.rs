#![allow(dead_code)]

#[path = "../transfer_common.rs"]
mod transfer_common;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    cloud::{
        ARCHIVE_EXTRACT_OPERATION, ARCHIVE_LIST_OPERATION, ARCHIVE_STATUS_OPERATION,
        CLOUD_CREATE_OPERATION, CLOUD_LIST_OPERATION, CLOUD_REMOVE_OPERATION,
        CLOUD_STATUS_OPERATION, CloudCreateInput, CloudCreateLine, CloudEvent, CloudService,
        CloudSnapshot, TAR_CREATE_OPERATION, TAR_STATUS_OPERATION,
        ports::{
            ArchiveListRequest, ArchivePage, ArchiveRemote, CloudClock, CloudCreateRequest,
            CloudFuture, CloudListRequest, CloudListScope, CloudPage, CloudReceipt, CloudRemote,
            CloudTaskResult, ExtractReceipt, ExtractRequest, ExtractStatus,
        },
    },
    ledger::{
        IssueOutcome, OperationKind, Submission, SubmissionStatus, ports::SubmissionLedgerStore,
    },
    session::LOGIN_OPERATION,
    transfers::ports::Clock,
};
use mypikpak_domain::{
    cloud::{
        ArchiveEntry, ArchiveExtractState, CloudTaskId, CloudTaskKind, CloudTaskRecord,
        CloudTaskState, SecretPassword, TarPackReceipt, TarPackRequest, TarTaskSnapshot,
        TarTaskState,
    },
    error::DomainError,
    session::AccountScope,
    transfers::OperationId,
};
use tokio::sync::mpsc;
use transfer_common::Fixture;
pub use transfer_common::TestClock;

impl CloudClock for TestClock {
    fn now_ms(&self) -> u64 {
        <TestClock as Clock>::now_ms(self)
    }

    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> CloudFuture<'a, ()> {
        <TestClock as Clock>::sleep_until(self, deadline_ms)
    }
}

#[derive(Default)]
pub struct MemoryLedger {
    rows: Mutex<HashMap<(String, String), Submission>>,
}

impl MemoryLedger {
    pub fn row(&self, account: &str, operation: &str) -> Option<Submission> {
        self.rows
            .lock()
            .unwrap()
            .get(&(account.into(), operation.into()))
            .cloned()
    }

    pub fn rows(&self) -> Vec<Submission> {
        self.rows.lock().unwrap().values().cloned().collect()
    }

    pub fn put(&self, value: Submission) {
        self.rows
            .lock()
            .unwrap()
            .insert((value.account.clone(), value.operation_id.0.clone()), value);
    }
}

impl SubmissionLedgerStore for MemoryLedger {
    fn issue_operation(&self, value: &Submission) -> Result<IssueOutcome, DomainError> {
        let mut rows = self.rows.lock().unwrap();
        let key = (value.account.clone(), value.operation_id.0.clone());
        if let Some(existing) = rows.get(&key) {
            return Ok(if existing.same_intent(value) {
                IssueOutcome::Replayed(existing.clone())
            } else {
                IssueOutcome::Conflict
            });
        }
        rows.insert(key, value.clone());
        Ok(IssueOutcome::Inserted)
    }

    fn get_operation(
        &self,
        account: &str,
        id: &OperationId,
    ) -> Result<Option<Submission>, DomainError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .get(&(account.into(), id.0.clone()))
            .cloned())
    }

    fn update_operation(
        &self,
        value: &Submission,
        previous: SubmissionStatus,
        attempt: u64,
    ) -> Result<bool, DomainError> {
        use SubmissionStatus::{Confirmed, Failed, OutcomeUnknown, Pending};
        let valid = match (previous, value.status) {
            (Pending, Confirmed | Failed | OutcomeUnknown)
            | (OutcomeUnknown, Confirmed | Failed) => value.attempts == attempt,
            (Failed, Pending) | (Pending, Pending) => {
                value.kind == OperationKind::Upload && value.attempts == attempt.saturating_add(1)
            }
            _ => false,
        };
        if !valid {
            return Ok(false);
        }
        let mut rows = self.rows.lock().unwrap();
        let key = (value.account.clone(), value.operation_id.0.clone());
        let Some(current) = rows.get_mut(&key) else {
            return Ok(false);
        };
        if current.status != previous
            || current.attempts != attempt
            || current.kind != value.kind
            || current.request_id != value.request_id
            || current.key != value.key
            || current.digest != value.digest
        {
            return Ok(false);
        }
        *current = value.clone();
        Ok(true)
    }

    fn list_unresolved(
        &self,
        account: &str,
        kind: OperationKind,
    ) -> Result<Vec<Submission>, DomainError> {
        let mut rows: Vec<_> = self
            .rows
            .lock()
            .unwrap()
            .values()
            .filter(|row| {
                row.account == account
                    && row.kind == kind
                    && matches!(
                        row.status,
                        SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown
                    )
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            (a.created_at, &a.operation_id.0).cmp(&(b.created_at, &b.operation_id.0))
        });
        Ok(rows)
    }
}

#[derive(Default)]
pub struct PeerState {
    pub tasks: Vec<CloudTaskRecord>,
    pub created: HashMap<String, CloudTaskRecord>,
    pub create_error: Option<DomainError>,
    pub lost_create_after_effect: bool,
    pub reconcile: Option<CloudTaskResult>,
    pub duplicate_cursor: bool,
    pub list_error: Option<DomainError>,
    pub remove_error: Option<DomainError>,
    pub archive_entries: Vec<ArchiveEntry>,
    pub archive_name: String,
    pub archive_encrypted: bool,
    pub archive_password: Option<String>,
    pub archive_error: Option<DomainError>,
    pub extract_error: Option<DomainError>,
    pub extract_lost_after_effect: bool,
    pub extract_initial: Option<ArchiveExtractState>,
    pub extract_final: Option<ArchiveExtractState>,
    pub extract_polls: HashMap<String, (u32, u32)>,
    pub tar: HashMap<String, TarTaskSnapshot>,
    pub tar_create_error: Option<DomainError>,
    pub tar_status_error: Option<DomainError>,
}

#[derive(Default)]
pub struct CloudPeer {
    pub state: Mutex<PeerState>,
    pub creates: AtomicUsize,
    pub lists: AtomicUsize,
    pub gets: AtomicUsize,
    pub results: AtomicUsize,
    pub removes: AtomicUsize,
    pub archive_lists: AtomicUsize,
    pub archive_extracts: AtomicUsize,
    pub archive_statuses: AtomicUsize,
    pub tar_creates: AtomicUsize,
    pub tar_statuses: AtomicUsize,
    tar_create_release: Mutex<Option<Arc<tokio::sync::Notify>>>,
    pub tar_create_entered: tokio::sync::Notify,
    tar_status_release: Mutex<Option<Arc<tokio::sync::Notify>>>,
    pub tar_status_entered: tokio::sync::Notify,
}

impl CloudPeer {
    pub fn counters(&self) -> (usize, usize, usize, usize, usize) {
        (
            self.creates.load(Relaxed),
            self.lists.load(Relaxed),
            self.gets.load(Relaxed),
            self.results.load(Relaxed),
            self.removes.load(Relaxed),
        )
    }

    pub fn archive_counters(&self) -> (usize, usize, usize) {
        (
            self.archive_lists.load(Relaxed),
            self.archive_extracts.load(Relaxed),
            self.archive_statuses.load(Relaxed),
        )
    }

    pub fn pause_tar_create(&self) -> Arc<tokio::sync::Notify> {
        let release = Arc::new(tokio::sync::Notify::new());
        *self.tar_create_release.lock().unwrap() = Some(release.clone());
        release
    }

    pub fn pause_tar_status(&self) -> Arc<tokio::sync::Notify> {
        let release = Arc::new(tokio::sync::Notify::new());
        *self.tar_status_release.lock().unwrap() = Some(release.clone());
        release
    }

    async fn tar_create(
        &self,
        request: &TarPackRequest,
        operation: &OperationId,
    ) -> Result<TarPackReceipt, DomainError> {
        self.tar_creates.fetch_add(1, Relaxed);
        self.tar_create_entered.notify_waiters();
        let release = self.tar_create_release.lock().unwrap().take();
        if let Some(release) = release {
            release.notified().await;
        }
        let mut state = self.state.lock().unwrap();
        if let Some(error) = state.tar_create_error {
            return Err(error);
        }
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
    }

    async fn tar_status(&self, operation: &OperationId) -> Result<TarTaskSnapshot, DomainError> {
        self.tar_statuses.fetch_add(1, Relaxed);
        self.tar_status_entered.notify_waiters();
        let release = self.tar_status_release.lock().unwrap().take();
        if let Some(release) = release {
            release.notified().await;
        }
        let state = self.state.lock().unwrap();
        if let Some(error) = state.tar_status_error {
            return Err(error);
        }
        state
            .tar
            .get(&operation.0)
            .cloned()
            .ok_or(DomainError::TaskNotFound)
    }

    fn create(&self, request: CloudCreateRequest) -> Result<CloudReceipt, DomainError> {
        self.creates.fetch_add(1, Relaxed);
        let mut state = self.state.lock().unwrap();
        if let Some(error) = state.create_error {
            return Err(error);
        }
        let suspicious = request
            .text
            .as_deref()
            .is_some_and(|text| text.to_ascii_lowercase().contains("reject"));
        if suspicious {
            return Err(DomainError::InvalidInput);
        }
        if let Some(task) = state.created.get(&request.operation.0) {
            return Ok(CloudReceipt {
                task_id: task.task_id.clone(),
            });
        }
        let index = state.created.len() + 1;
        let file_name = match request.kind {
            CloudTaskKind::Torrent => request.torrent_display.unwrap_or_else(|| "torrent".into()),
            CloudTaskKind::Url => format!("link-{index}.bin"),
            CloudTaskKind::Magnet => format!("magnet-{index}.bin"),
        };
        let task = CloudTaskRecord {
            task_id: CloudTaskId(format!("task-{index}")),
            kind: request.kind,
            state: CloudTaskState::Queued,
            file_name,
            size_bytes: Some(1024),
            progress_permille: 0,
            created_at_unix_ms: None,
            error_code: None,
        };
        state.tasks.push(task.clone());
        state.created.insert(request.operation.0, task.clone());
        if state.lost_create_after_effect {
            return Err(DomainError::OutcomeUnknown);
        }
        Ok(CloudReceipt {
            task_id: task.task_id,
        })
    }

    fn list(&self, request: CloudListRequest) -> Result<CloudPage, DomainError> {
        self.lists.fetch_add(1, Relaxed);
        let state = self.state.lock().unwrap();
        if let Some(error) = state.list_error {
            return Err(error);
        }
        if state.duplicate_cursor {
            let next = request.cursor.as_deref().unwrap_or("0");
            return Ok(CloudPage {
                tasks: state.tasks.iter().take(1).cloned().collect(),
                next_cursor: Some(next.into()),
            });
        }
        let mut tasks: Vec<_> = state
            .tasks
            .iter()
            .filter(|task| match request.scope {
                CloudListScope::Active => task.state.is_active(),
                CloudListScope::Completed => !task.state.is_active(),
                CloudListScope::All => true,
            })
            .cloned()
            .collect();
        tasks.sort_by(|a, b| a.task_id.0.cmp(&b.task_id.0));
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
        let end = offset.saturating_add(3);
        Ok(CloudPage {
            tasks: tasks.iter().skip(offset).take(3).cloned().collect(),
            next_cursor: (end < tasks.len()).then(|| end.to_string()),
        })
    }

    fn task(&self, task: &CloudTaskId) -> Result<CloudTaskRecord, DomainError> {
        self.gets.fetch_add(1, Relaxed);
        self.state
            .lock()
            .unwrap()
            .tasks
            .iter()
            .find(|record| record.task_id == *task)
            .cloned()
            .ok_or(DomainError::TaskNotFound)
    }

    fn result(&self, operation: &OperationId) -> Result<CloudTaskResult, DomainError> {
        self.results.fetch_add(1, Relaxed);
        let state = self.state.lock().unwrap();
        if let Some(result) = state.reconcile.clone() {
            return Ok(result);
        }
        Ok(match state.created.get(&operation.0) {
            Some(task) => CloudTaskResult::Confirmed(CloudReceipt {
                task_id: task.task_id.clone(),
            }),
            None => CloudTaskResult::Absent,
        })
    }

    fn remove(&self, task: &CloudTaskId) -> Result<(), DomainError> {
        self.removes.fetch_add(1, Relaxed);
        let mut state = self.state.lock().unwrap();
        if let Some(error) = state.remove_error {
            return Err(error);
        }
        let removed = state.tasks.iter().any(|record| record.task_id == *task);
        state.tasks.retain(|record| record.task_id != *task);
        state.created.retain(|_, record| record.task_id != *task);
        if removed {
            Ok(())
        } else {
            Err(DomainError::TaskNotFound)
        }
    }

    fn archive_list(&self, request: ArchiveListRequest) -> Result<ArchivePage, DomainError> {
        self.archive_lists.fetch_add(1, Relaxed);
        let state = self.state.lock().unwrap();
        if let Some(error) = state.archive_error {
            return Err(error);
        }
        if state.archive_encrypted {
            let Some(password) = request.password.as_ref() else {
                return Err(DomainError::ArchivePasswordRequired);
            };
            let expected = state
                .archive_password
                .as_deref()
                .unwrap_or("synthetic-pass");
            if password.expose() != expected {
                return Err(DomainError::ArchivePasswordIncorrect);
            }
        }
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
        let end = offset.saturating_add(2);
        Ok(ArchivePage {
            archive_name: if state.archive_name.is_empty() {
                "archive.zip".into()
            } else {
                state.archive_name.clone()
            },
            encrypted: state.archive_encrypted,
            entries: state
                .archive_entries
                .iter()
                .skip(offset)
                .take(2)
                .cloned()
                .collect(),
            next_cursor: (end < state.archive_entries.len()).then(|| end.to_string()),
        })
    }

    fn archive_start(&self, request: ExtractRequest) -> Result<ExtractReceipt, DomainError> {
        self.archive_extracts.fetch_add(1, Relaxed);
        let mut state = self.state.lock().unwrap();
        if let Some(error) = state.extract_error {
            return Err(error);
        }
        if state.archive_encrypted {
            let expected = state
                .archive_password
                .as_deref()
                .unwrap_or("synthetic-pass");
            if request
                .password
                .as_ref()
                .is_none_or(|password| password.expose() != expected)
            {
                return Err(DomainError::ArchivePasswordIncorrect);
            }
        }
        let total = u32::try_from(request.selected_paths.len()).unwrap_or(0);
        state
            .extract_polls
            .entry(request.operation.0.clone())
            .or_insert((total, 0));
        if state.extract_lost_after_effect {
            return Err(DomainError::OutcomeUnknown);
        }
        Ok(ExtractReceipt {
            extract_id: format!("extract-{}", request.operation.0),
        })
    }

    fn archive_status(&self, operation: &OperationId) -> Result<ExtractStatus, DomainError> {
        self.archive_statuses.fetch_add(1, Relaxed);
        let mut state = self.state.lock().unwrap();
        let initial = state
            .extract_initial
            .unwrap_or(ArchiveExtractState::Extracting);
        let final_state = state
            .extract_final
            .unwrap_or(ArchiveExtractState::Completed);
        let (total, polls) = state
            .extract_polls
            .get_mut(&operation.0)
            .ok_or(DomainError::TaskNotFound)?;
        *polls += 1;
        let state_value = if *polls <= 1 { initial } else { final_state };
        let completed = if state_value == ArchiveExtractState::Completed {
            *total
        } else {
            *total / 2
        };
        Ok(ExtractStatus {
            state: state_value,
            completed_count: completed,
            total_count: *total,
        })
    }
}

impl CloudRemote for CloudPeer {
    fn create_tar_pack<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: &'a TarPackRequest,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarPackReceipt> {
        Box::pin(async move { self.tar_create(request, operation).await })
    }

    fn get_tar_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarTaskSnapshot> {
        Box::pin(async move { self.tar_status(operation).await })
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
        _account: &'a AccountScope,
        request: CloudListRequest,
    ) -> CloudFuture<'a, CloudPage> {
        Box::pin(async move { self.list(request) })
    }

    fn get_task<'a>(
        &'a self,
        _account: &'a AccountScope,
        task: &'a CloudTaskId,
    ) -> CloudFuture<'a, CloudTaskRecord> {
        Box::pin(async move { self.task(task) })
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
        _account: &'a AccountScope,
        task: &'a CloudTaskId,
    ) -> CloudFuture<'a, ()> {
        Box::pin(async move { self.remove(task) })
    }
}

impl ArchiveRemote for CloudPeer {
    fn list_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: ArchiveListRequest,
    ) -> CloudFuture<'a, ArchivePage> {
        Box::pin(async move { self.archive_list(request) })
    }

    fn start_extract<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: ExtractRequest,
    ) -> CloudFuture<'a, ExtractReceipt> {
        Box::pin(async move { self.archive_start(request) })
    }

    fn get_extract_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, ExtractStatus> {
        Box::pin(async move { self.archive_status(operation) })
    }
}

pub struct CloudFixture {
    fixture: Fixture,
    pub sid: String,
    pub account: String,
    pub ledger: Option<Arc<MemoryLedger>>,
    pub peer: Arc<CloudPeer>,
    pub clock: Arc<TestClock>,
    pub service: Arc<CloudService>,
}

impl CloudFixture {
    pub async fn new() -> Self {
        Self::build(true, true, true, TestClock::manual()).await
    }

    pub async fn build(cloud: bool, archive: bool, ledger: bool, clock: Arc<TestClock>) -> Self {
        let fixture = Fixture::build(false, false, clock.clone(), 0);
        let account = "synthetic-a".to_string();
        let sid = fixture.login(&account).await;
        let mut wired = vec![(LOGIN_OPERATION, AdapterKind::Fake)];
        if cloud {
            wired.extend([
                (CLOUD_CREATE_OPERATION, AdapterKind::Fake),
                (CLOUD_LIST_OPERATION, AdapterKind::Fake),
                (CLOUD_STATUS_OPERATION, AdapterKind::Fake),
                (CLOUD_REMOVE_OPERATION, AdapterKind::Fake),
                (TAR_CREATE_OPERATION, AdapterKind::Fake),
                (TAR_STATUS_OPERATION, AdapterKind::Fake),
            ]);
        }
        if archive {
            wired.extend([
                (ARCHIVE_LIST_OPERATION, AdapterKind::Fake),
                (ARCHIVE_EXTRACT_OPERATION, AdapterKind::Fake),
                (ARCHIVE_STATUS_OPERATION, AdapterKind::Fake),
            ]);
        }
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
                &wired,
            )
            .unwrap(),
        );
        let peer = Arc::new(CloudPeer::default());
        let ledger = ledger.then(|| Arc::new(MemoryLedger::default()));
        let service = CloudService::new(
            capability,
            fixture.session.clone(),
            cloud.then(|| peer.clone() as Arc<dyn CloudRemote>),
            archive.then(|| peer.clone() as Arc<dyn ArchiveRemote>),
            ledger
                .clone()
                .map(|ledger| ledger as Arc<dyn SubmissionLedgerStore>),
            clock.clone(),
        );
        Self {
            fixture,
            sid,
            account,
            ledger,
            peer,
            clock,
            service,
        }
    }

    pub fn ledger(&self) -> &Arc<MemoryLedger> {
        self.ledger.as_ref().expect("ledger enabled")
    }

    pub async fn logout(&self) {
        self.fixture.logout(&self.sid).await;
    }

    pub async fn login_as(&self, account: &str) -> String {
        self.fixture.login(account).await
    }

    pub fn row(&self, operation: &str) -> Option<Submission> {
        self.ledger().row(&self.account, operation)
    }

    pub async fn create(
        &self,
        input: CloudCreateInput,
    ) -> Result<Vec<mypikpak_domain::cloud::CloudAdmission>, DomainError> {
        self.service.create_tasks(&self.sid, input).await
    }

    pub async fn subscribe(&self) -> mpsc::Receiver<CloudEvent> {
        self.service.subscribe(&self.sid).await.unwrap()
    }

    pub fn client_password(value: &str) -> SecretPassword {
        SecretPassword::new(value.into())
    }
}

pub fn line(
    index: u32,
    kind: CloudTaskKind,
    text: Option<&str>,
    torrent: Option<&str>,
    operation: &str,
) -> CloudCreateLine {
    CloudCreateLine {
        index,
        kind,
        text: text.map(str::to_string),
        torrent_display_name: torrent.map(str::to_string),
        operation_id: OperationId(operation.into()),
    }
}

pub fn input(request_id: &str, lines: Vec<CloudCreateLine>) -> CloudCreateInput {
    CloudCreateInput {
        request_id: request_id.into(),
        target_folder_id: None,
        lines,
    }
}

pub fn task(id: &str, state: CloudTaskState, progress: u32, size: u64) -> CloudTaskRecord {
    CloudTaskRecord {
        task_id: CloudTaskId(id.into()),
        kind: CloudTaskKind::Url,
        state,
        file_name: format!("{id}.bin"),
        size_bytes: Some(size),
        progress_permille: progress,
        created_at_unix_ms: None,
        error_code: None,
    }
}

pub fn entry(path: &str, directory: bool, size: u64) -> ArchiveEntry {
    ArchiveEntry {
        path: path.into(),
        is_directory: directory,
        size_bytes: size,
        modified_at_unix_ms: None,
    }
}

pub async fn next_snapshot(events: &mut mpsc::Receiver<CloudEvent>) -> CloudSnapshot {
    let event = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("cloud snapshot timed out")
        .expect("cloud subscription closed");
    match event {
        CloudEvent::Snapshot(snapshot) => snapshot,
    }
}

pub async fn no_snapshot(events: &mut mpsc::Receiver<CloudEvent>) {
    assert!(
        tokio::time::timeout(Duration::from_millis(200), events.recv())
            .await
            .is_err(),
        "unexpected cloud snapshot"
    );
}

pub fn row_has_secret(row: &Submission, secret: &str) -> bool {
    row.digest.contains(secret)
        || row.key.contains(secret)
        || row.request_id.contains(secret)
        || row.remote_ids.iter().any(|value| value.contains(secret))
        || row
            .extract_id
            .as_deref()
            .is_some_and(|value| value.contains(secret))
}
