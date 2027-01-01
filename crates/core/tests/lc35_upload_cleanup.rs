#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "lc35_upload_cleanup/restart.rs"]
mod restart;
#[path = "lc35_upload_cleanup/starts.rs"]
mod starts;
#[path = "trf_common/mod.rs"]
mod trf_common;

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, atomic::Ordering::Relaxed},
    time::Duration,
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    cloud::ports::{
        CloudClearRequest, CloudCreateRequest, CloudFuture, CloudListRequest, CloudPage,
        CloudReceipt, CloudRemote, CloudTaskResult,
    },
    drive::DriveService,
    session::LOGIN_OPERATION,
    tasks::TaskRegistry,
    transfers::{
        ControlAction, ENQUEUE_OPERATION, TransferService, UPLOAD_ENQUEUE_OPERATION,
        UPLOAD_RESULT_OPERATION, UploadAssembly,
        ports::{SourceGrants, TransferStore},
    },
    trash::{TrashFuture, TrashRemote},
};
use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskKind, CloudTaskRecord, CloudTaskState},
    drive::{BatchItemResult, EntryId, EntryPhase, MutationOutcome},
    error::DomainError,
    session::AccountScope,
    transfers::{OperationId, TransferState},
    trash::{EmptyOutcome, RestoreOutcome, TrashListQuery, TrashPage},
};
use trf_common::{ACCOUNT, Env, RecoveryRemote, Server, plan_parts, wait_state};

type Gate = Mutex<
    Option<(
        tokio::sync::oneshot::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    )>,
>;

/// Parks the next call that passes `gate`; returns `(entered, release)`.
fn arm(
    gate: &Gate,
) -> (
    tokio::sync::oneshot::Receiver<()>,
    tokio::sync::oneshot::Sender<()>,
) {
    let (enter, entered) = tokio::sync::oneshot::channel();
    let (release, wait) = tokio::sync::oneshot::channel();
    *gate.lock().unwrap() = Some((enter, wait));
    (entered, release)
}

async fn pass(gate: &Gate) {
    let armed = gate.lock().unwrap().take();
    if let Some((enter, wait)) = armed {
        let _ = enter.send(());
        let _ = wait.await;
    }
}

struct RecordingPorts {
    task_replies: Mutex<VecDeque<Result<CloudTaskState, DomainError>>>,
    entry_replies: Mutex<VecDeque<Result<EntryPhase, DomainError>>>,
    remove_replies: Mutex<VecDeque<Result<(), DomainError>>>,
    delete_replies: Mutex<VecDeque<Result<Vec<BatchItemResult>, DomainError>>>,
    queried_tasks: Mutex<Vec<String>>,
    queried_entries: Mutex<Vec<String>>,
    removed_tasks: Mutex<Vec<(String, bool)>>,
    deleted_files: Mutex<Vec<Vec<String>>>,
    task_gate: Gate,
    entry_gate: Gate,
    delete_gate: Gate,
}

impl RecordingPorts {
    fn new(task_states: Vec<Result<CloudTaskState, DomainError>>) -> Arc<Self> {
        Self::with_phases(task_states, vec![Ok(EntryPhase::Pending)])
    }
    fn with_phases(
        task_states: Vec<Result<CloudTaskState, DomainError>>,
        entry_phases: Vec<Result<EntryPhase, DomainError>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            task_replies: Mutex::new(task_states.into()),
            entry_replies: Mutex::new(entry_phases.into()),
            remove_replies: Mutex::new(VecDeque::new()),
            delete_replies: Mutex::new(VecDeque::new()),
            queried_tasks: Mutex::new(Vec::new()),
            queried_entries: Mutex::new(Vec::new()),
            removed_tasks: Mutex::new(Vec::new()),
            deleted_files: Mutex::new(Vec::new()),
            task_gate: Mutex::new(None),
            entry_gate: Mutex::new(None),
            delete_gate: Mutex::new(None),
        })
    }
}

impl CloudRemote for RecordingPorts {
    fn create_task<'a>(
        &'a self,
        _: &'a AccountScope,
        _: CloudCreateRequest,
    ) -> CloudFuture<'a, CloudReceipt> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn list_tasks<'a>(
        &'a self,
        _: &'a AccountScope,
        _: CloudListRequest,
    ) -> CloudFuture<'a, CloudPage> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn get_task<'a>(
        &'a self,
        _: &'a AccountScope,
        task: &'a CloudTaskId,
    ) -> CloudFuture<'a, CloudTaskRecord> {
        Box::pin(async move {
            self.queried_tasks.lock().unwrap().push(task.0.clone());
            pass(&self.task_gate).await;
            let state = self
                .task_replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(CloudTaskState::OutcomeUnknown))?;
            Ok(CloudTaskRecord {
                task_id: task.clone(),
                kind: CloudTaskKind::Url,
                state,
                file_name: "placeholder.bin".into(),
                file_id: None,
                size_bytes: None,
                progress_permille: 0,
                created_at_unix_ms: None,
                error_code: None,
            })
        })
    }
    fn get_task_result<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a OperationId,
    ) -> CloudFuture<'a, CloudTaskResult> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn remove_task_record<'a>(
        &'a self,
        _: &'a AccountScope,
        task: &'a CloudTaskId,
        delete_files: bool,
    ) -> CloudFuture<'a, ()> {
        Box::pin(async move {
            self.removed_tasks
                .lock()
                .unwrap()
                .push((task.0.clone(), delete_files));
            self.remove_replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(()))
        })
    }
    fn clear_tasks<'a>(
        &'a self,
        _: &'a AccountScope,
        _: CloudClearRequest,
    ) -> CloudFuture<'a, u32> {
        Box::pin(async { Ok(0) })
    }
}

impl TrashRemote for RecordingPorts {
    fn move_to_trash<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn list_trash<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a TrashListQuery,
    ) -> TrashFuture<'a, TrashPage> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn restore_entries<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a [EntryId],
        _: Option<&'a EntryId>,
    ) -> TrashFuture<'a, RestoreOutcome> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn delete_permanently<'a>(
        &'a self,
        _: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            let owned: Vec<String> = ids.iter().map(|id| id.0.clone()).collect();
            self.deleted_files.lock().unwrap().push(owned);
            pass(&self.delete_gate).await;
            match self.delete_replies.lock().unwrap().pop_front() {
                Some(res) => res,
                None => Ok(ids
                    .iter()
                    .map(|id| BatchItemResult {
                        entry_id: id.clone(),
                        name: id.0.clone(),
                        outcome: MutationOutcome::Succeeded,
                        final_name: None,
                        code: None,
                        receipt: None,
                    })
                    .collect()),
            }
        })
    }
    fn empty_trash<'a>(&'a self, _: &'a AccountScope) -> TrashFuture<'a, EmptyOutcome> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn entry_phase<'a>(
        &'a self,
        _: &'a AccountScope,
        id: &'a EntryId,
    ) -> TrashFuture<'a, EntryPhase> {
        Box::pin(async move {
            self.queried_entries.lock().unwrap().push(id.0.clone());
            pass(&self.entry_gate).await;
            self.entry_replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(EntryPhase::Pending))
        })
    }
}

fn attach_with_cleanup(
    env: &Env,
    remote: Arc<RecoveryRemote>,
    ports: Arc<RecordingPorts>,
    diag_lines: Option<Arc<Mutex<Vec<String>>>>,
) -> Arc<TransferService> {
    attach_with_cleanup_tasks(env, remote, ports, diag_lines, TaskRegistry::default())
}

fn attach_with_cleanup_tasks(
    env: &Env,
    remote: Arc<RecoveryRemote>,
    ports: Arc<RecordingPorts>,
    diag_lines: Option<Arc<Mutex<Vec<String>>>>,
    tasks: TaskRegistry,
) -> Arc<TransferService> {
    let capability = Arc::new(
        CapabilityService::new(
            include_str!("../../../specs/providers/pikpak/catalog.json"),
            &[
                (LOGIN_OPERATION, AdapterKind::Fake),
                (ENQUEUE_OPERATION, AdapterKind::Fake),
                (UPLOAD_ENQUEUE_OPERATION, AdapterKind::Fake),
                (UPLOAD_RESULT_OPERATION, AdapterKind::Fake),
                ("transfer.upload.probe", AdapterKind::Fake),
                ("transfer.upload.put", AdapterKind::Fake),
                ("transfer.upload.complete", AdapterKind::Fake),
            ],
        )
        .unwrap(),
    );
    let drive = Arc::new(DriveService::new(
        capability.clone(),
        env.session_service(),
        None,
    ));
    let diag = diag_lines.map(|lines| {
        Arc::new(move |line: String| {
            lines.lock().unwrap().push(line);
        }) as mypikpak_core::transfers::ports::DiagSink
    });
    TransferService::with_uploads_and_tasks(
        tasks,
        capability,
        env.session_service(),
        env.download_remote(),
        Some(env.store.clone() as Arc<dyn TransferStore>),
        env.fs(),
        env.clock.clone(),
        0,
        Some(UploadAssembly {
            source: Arc::clone(&env.source) as Arc<dyn SourceGrants>,
            remote,
            drive,
            completion: Arc::clone(&env.completion),
            cloud: Some(ports.clone()),
            trash: Some(ports),
        }),
        diag,
    )
}

async fn settle_bg() {
    for _ in 0..30 {
        tokio::task::yield_now().await;
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The clean-up writes in the background; a busy machine needs longer than `settle_bg`.
async fn settle_cleanups(env: &Env) {
    for _ in 0..1000 {
        if env
            .store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn wait_removed(
    stream: &mut tokio::sync::mpsc::Receiver<mypikpak_core::transfers::TransferEvent>,
    id: &mypikpak_domain::transfers::TransferId,
) {
    use mypikpak_core::transfers::{TransferEvent, TransferUpdate};
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match stream.recv().await.expect("open projection") {
                TransferEvent::Delta {
                    update: TransferUpdate::Removed(removed),
                    ..
                } if &removed == id => return,
                _ => {}
            }
        }
    })
    .await
    .expect("the upload did not settle as Removed");
}

#[tokio::test]
async fn lc35_pending_upload_removal_deletes_task_and_placeholder_only() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server,
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Queued)]);
    let service = attach_with_cleanup(&env, remote.clone(), ports.clone(), None);
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let task = env.admit(&service, "req-lc35-pending").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    drop(release);
    wait_state(&mut stream, &task, TransferState::Paused).await;

    let row = env.row(&task);
    let expected_task_id = row.remote_task_id.clone().unwrap();
    let expected_file_id = row.remote_file_id.clone().unwrap();

    let outcome = service
        .remove(&env.sid, vec![task.clone()], false)
        .await
        .unwrap();
    assert!(outcome.snapshot.tasks.is_empty());

    settle_bg().await;
    assert_eq!(
        *ports.queried_tasks.lock().unwrap(),
        vec![expected_task_id.clone()]
    );
    assert_eq!(
        *ports.removed_tasks.lock().unwrap(),
        vec![(expected_task_id, false)]
    );
    assert_eq!(
        *ports.deleted_files.lock().unwrap(),
        vec![vec![expected_file_id.clone()]]
    );
    assert_eq!(
        *ports.queried_entries.lock().unwrap(),
        vec![expected_file_id]
    );
    settle_cleanups(&env).await;
    assert!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn lc35_completed_during_removal_deletes_nothing() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server,
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Completed)]);
    let service = attach_with_cleanup(&env, remote.clone(), ports.clone(), None);
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let task = env.admit(&service, "req-lc35-complete").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    drop(release);
    wait_state(&mut stream, &task, TransferState::Paused).await;

    service.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;

    assert_eq!(ports.queried_tasks.lock().unwrap().len(), 1);
    assert!(ports.queried_entries.lock().unwrap().is_empty());
    assert!(ports.removed_tasks.lock().unwrap().is_empty());
    assert!(ports.deleted_files.lock().unwrap().is_empty());
}

#[tokio::test]
async fn lc35_unknown_answer_and_no_reference_and_completed_delete_nothing() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server,
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let ports = RecordingPorts::new(vec![Ok(CloudTaskState::OutcomeUnknown)]);
    let service = attach_with_cleanup(&env, remote.clone(), ports.clone(), None);
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let unknown_task = env.admit(&service, "req-lc35-unknown").await;
    entered.await.unwrap();
    assert_eq!(
        env.control(&service, ControlAction::Pause, &unknown_task)
            .await,
        0
    );
    drop(release);
    wait_state(&mut stream, &unknown_task, TransferState::Paused).await;
    service
        .remove(&env.sid, vec![unknown_task], false)
        .await
        .unwrap();
    settle_bg().await;
    assert_eq!(ports.queried_tasks.lock().unwrap().len(), 1);
    assert!(ports.queried_entries.lock().unwrap().is_empty());
    assert!(ports.removed_tasks.lock().unwrap().is_empty());
    assert!(ports.deleted_files.lock().unwrap().is_empty());

    // Completed upload removed: queries and deletes nothing.
    let done_task = env.admit(&service, "req-lc35-done").await;
    wait_state(&mut stream, &done_task, TransferState::Completed).await;
    service
        .remove(&env.sid, vec![done_task], false)
        .await
        .unwrap();
    settle_bg().await;
    assert_eq!(ports.queried_tasks.lock().unwrap().len(), 1);
    assert!(ports.queried_entries.lock().unwrap().is_empty());
    assert!(ports.removed_tasks.lock().unwrap().is_empty());
    assert!(ports.deleted_files.lock().unwrap().is_empty());
}

#[tokio::test]
async fn lc35_missing_reference_deletes_nothing() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server,
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    remote.report_ref.store(false, Relaxed);
    let ports = RecordingPorts::new(Vec::new());
    let service = attach_with_cleanup(&env, remote.clone(), ports.clone(), None);
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let task = env.admit(&service, "req-lc35-noref").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    drop(release);
    wait_state(&mut stream, &task, TransferState::Paused).await;
    let row = env.row(&task);
    assert!(row.remote_task_id.is_none());
    assert!(row.remote_file_id.is_none());

    service.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;
    assert!(ports.queried_tasks.lock().unwrap().is_empty());
    assert!(ports.removed_tasks.lock().unwrap().is_empty());
    assert!(ports.deleted_files.lock().unwrap().is_empty());
    settle_cleanups(&env).await;
    assert!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn lc35_failed_cleanup_logs_and_retries_once_on_next_start() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let first = RecoveryRemote::new(
        server.clone(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let diag1 = Arc::new(Mutex::new(Vec::new()));
    let ports1 = RecordingPorts::new(vec![Err(DomainError::NetworkFailed)]);
    let service1 = attach_with_cleanup(&env, first.clone(), ports1.clone(), Some(diag1.clone()));
    let mut stream1 = service1.subscribe(&env.sid).await.unwrap();
    let (entered, release) = first.gate_part();
    let task = env.admit(&service1, "req-lc35-retry").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service1, ControlAction::Pause, &task).await, 0);
    drop(release);
    wait_state(&mut stream1, &task, TransferState::Paused).await;
    let expected_task_id = env.row(&task).remote_task_id.unwrap();
    let expected_file_id = env.row(&task).remote_file_id.unwrap();

    service1.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;
    assert_eq!(ports1.queried_tasks.lock().unwrap().len(), 1);
    assert!(ports1.removed_tasks.lock().unwrap().is_empty());
    assert!(!diag1.lock().unwrap().is_empty());
    assert_eq!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .len(),
        1
    );

    // Restart: retries once on startup and clears.
    let second = RecoveryRemote::new(
        server,
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let ports2 = RecordingPorts::new(vec![Ok(CloudTaskState::Failed)]);
    let service2 = attach_with_cleanup(&env, second, ports2.clone(), None);
    let _stream2 = service2.subscribe(&env.sid).await.unwrap();
    settle_bg().await;
    assert_eq!(
        *ports2.queried_tasks.lock().unwrap(),
        vec![expected_task_id.clone()]
    );
    assert_eq!(
        *ports2.removed_tasks.lock().unwrap(),
        vec![(expected_task_id, false)]
    );
    assert_eq!(
        *ports2.deleted_files.lock().unwrap(),
        vec![vec![expected_file_id.clone()]]
    );
    assert_eq!(
        *ports2.queried_entries.lock().unwrap(),
        vec![expected_file_id]
    );
    settle_cleanups(&env).await;
    assert!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn lc35_removed_task_deletes_nothing() {
    let env = Env::new(trf_common::SIZE).await;
    let server = Server::new();
    let remote = RecoveryRemote::new(
        server,
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Removed)]);
    let service = attach_with_cleanup(&env, remote.clone(), ports.clone(), None);
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let task = env.admit(&service, "req-lc35-removed").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    drop(release);
    wait_state(&mut stream, &task, TransferState::Paused).await;

    service.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;

    assert_eq!(ports.queried_tasks.lock().unwrap().len(), 1);
    assert!(ports.queried_entries.lock().unwrap().is_empty());
    assert!(ports.removed_tasks.lock().unwrap().is_empty());
    assert!(
        ports.deleted_files.lock().unwrap().is_empty(),
        "a Removed server task must not delete its file"
    );
}

async fn paused_upload(
    env: &Env,
    remote: &Arc<RecoveryRemote>,
    ports: Arc<RecordingPorts>,
    request: &str,
) -> (
    Arc<TransferService>,
    tokio::sync::mpsc::Receiver<mypikpak_core::transfers::TransferEvent>,
    mypikpak_domain::transfers::TransferId,
    String,
    String,
) {
    let service = attach_with_cleanup(env, remote.clone(), ports, None);
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let task = env.admit(&service, request).await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    drop(release);
    wait_state(&mut stream, &task, TransferState::Paused).await;
    let row = env.row(&task);
    let task_id = row.remote_task_id.clone().unwrap();
    let file_id = row.remote_file_id.clone().unwrap();
    (service, stream, task, task_id, file_id)
}

#[tokio::test]
async fn lc35_task_not_found_deletes_nothing() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let ports = RecordingPorts::with_phases(vec![Err(DomainError::TaskNotFound)], Vec::new());
    let (service, _stream, task, _task_id, _file_id) =
        paused_upload(&env, &remote, ports.clone(), "req-lc35-notfound").await;

    service.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;

    assert_eq!(ports.queried_tasks.lock().unwrap().len(), 1);
    assert!(ports.queried_entries.lock().unwrap().is_empty());
    assert!(ports.removed_tasks.lock().unwrap().is_empty());
    assert!(ports.deleted_files.lock().unwrap().is_empty());
    settle_cleanups(&env).await;
    assert!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn lc35_running_task_with_complete_entry_keeps_file() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let ports = RecordingPorts::with_phases(
        vec![Ok(CloudTaskState::Running)],
        vec![Ok(EntryPhase::Complete)],
    );
    let (service, _stream, task, task_id, file_id) =
        paused_upload(&env, &remote, ports.clone(), "req-lc35-running-complete").await;

    service.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;

    assert_eq!(*ports.queried_tasks.lock().unwrap(), vec![task_id.clone()]);
    assert_eq!(*ports.removed_tasks.lock().unwrap(), vec![(task_id, false)]);
    assert_eq!(*ports.queried_entries.lock().unwrap(), vec![file_id]);
    assert!(ports.deleted_files.lock().unwrap().is_empty());
    settle_cleanups(&env).await;
    assert!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn lc35_running_task_with_missing_or_unknown_entry_deletes_nothing() {
    for phase in [EntryPhase::Missing, EntryPhase::Unknown] {
        let env = Env::new(trf_common::SIZE).await;
        let remote = RecoveryRemote::new(
            Server::new(),
            env.store.clone(),
            env.clock.clone(),
            plan_parts(),
            false,
        );
        let ports = RecordingPorts::with_phases(vec![Ok(CloudTaskState::Running)], vec![Ok(phase)]);
        let (service, _stream, task, task_id, file_id) =
            paused_upload(&env, &remote, ports.clone(), "req-lc35-noentry").await;

        service.remove(&env.sid, vec![task], false).await.unwrap();
        settle_bg().await;

        assert_eq!(*ports.removed_tasks.lock().unwrap(), vec![(task_id, false)]);
        assert_eq!(*ports.queried_entries.lock().unwrap(), vec![file_id]);
        assert!(
            ports.deleted_files.lock().unwrap().is_empty(),
            "{phase:?} entry must not be deleted"
        );
        assert!(
            env.store
                .load_upload_remote_cleanups(ACCOUNT)
                .unwrap()
                .is_empty()
        );
    }
}

#[tokio::test]
async fn lc35_running_task_with_pending_entry_deletes_only_its_id() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let ports = RecordingPorts::with_phases(
        vec![Ok(CloudTaskState::Running)],
        vec![Ok(EntryPhase::Pending)],
    );
    let (service, _stream, task, task_id, file_id) =
        paused_upload(&env, &remote, ports.clone(), "req-lc35-running-pending").await;

    service.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;

    assert_eq!(*ports.removed_tasks.lock().unwrap(), vec![(task_id, false)]);
    assert_eq!(
        *ports.queried_entries.lock().unwrap(),
        vec![file_id.clone()]
    );
    assert_eq!(*ports.deleted_files.lock().unwrap(), vec![vec![file_id]]);
    settle_cleanups(&env).await;
    assert!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn lc35_failed_task_with_pending_entry_deletes_only_its_id() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let ports = RecordingPorts::with_phases(
        vec![Ok(CloudTaskState::Failed)],
        vec![Ok(EntryPhase::Pending)],
    );
    let (service, _stream, task, task_id, file_id) =
        paused_upload(&env, &remote, ports.clone(), "req-lc35-failed-pending").await;

    service.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;

    assert_eq!(*ports.removed_tasks.lock().unwrap(), vec![(task_id, false)]);
    assert_eq!(
        *ports.queried_entries.lock().unwrap(),
        vec![file_id.clone()]
    );
    assert_eq!(*ports.deleted_files.lock().unwrap(), vec![vec![file_id]]);
    settle_cleanups(&env).await;
    assert!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn lc35_r1_account_switch_mid_cleanup_keeps_marker_for_next_start() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Queued)]);
    let tasks = TaskRegistry::new();
    let service =
        attach_with_cleanup_tasks(&env, remote.clone(), ports.clone(), None, tasks.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let task = env.admit(&service, "req-lc35-r1-mid").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    drop(release);
    wait_state(&mut stream, &task, TransferState::Paused).await;
    let row = env.row(&task);
    let expected_task_id = row.remote_task_id.clone().unwrap();
    let expected_file_id = row.remote_file_id.clone().unwrap();

    let (cleanup_entered, cleanup_release) = arm(&ports.task_gate);
    service.remove(&env.sid, vec![task], false).await.unwrap();
    cleanup_entered.await.unwrap();

    env.logout_session(&env.sid).await;
    let sid_b = env.login_account("synthetic-b").await;
    let transition = tasks.transition_account(Some(ACCOUNT), Some("synthetic-b"));
    let cancelled = transition.cancel_previous().await;
    assert_eq!(
        cancelled, 1,
        "the cleanup task is fenced to the old account"
    );
    drop(cleanup_release);
    settle_bg().await;
    assert_eq!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .len(),
        1,
        "an account switch must leave the marker open"
    );
    assert!(ports.removed_tasks.lock().unwrap().is_empty());
    assert!(ports.deleted_files.lock().unwrap().is_empty());

    env.logout_session(&sid_b).await;
    let sid_a = env.login_account(ACCOUNT).await;
    let transition = tasks.transition_account(Some("synthetic-b"), Some(ACCOUNT));
    transition.cancel_previous().await;
    let ports2 = RecordingPorts::new(vec![Ok(CloudTaskState::Running)]);
    let service2 =
        attach_with_cleanup_tasks(&env, remote.clone(), ports2.clone(), None, tasks.clone());
    let _stream2 = service2.subscribe(&sid_a).await.unwrap();
    settle_bg().await;
    assert_eq!(
        *ports2.queried_tasks.lock().unwrap(),
        vec![expected_task_id.clone()]
    );
    assert_eq!(
        *ports2.removed_tasks.lock().unwrap(),
        vec![(expected_task_id, false)]
    );
    assert_eq!(
        *ports2.deleted_files.lock().unwrap(),
        vec![vec![expected_file_id]]
    );
    settle_cleanups(&env).await;
    assert!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn lc35_r1_account_switch_during_startup_retry_keeps_marker() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let tasks = TaskRegistry::new();
    let ports1 = RecordingPorts::with_phases(vec![Err(DomainError::NetworkFailed)], Vec::new());
    let (service1, _stream1, task, task_id, file_id) =
        paused_upload_with_tasks(&env, &remote, ports1.clone(), "req-lc35-r1-start", &tasks).await;

    service1.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;
    assert_eq!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .len(),
        1
    );

    let ports2 = RecordingPorts::new(vec![Ok(CloudTaskState::Queued)]);
    let service2 =
        attach_with_cleanup_tasks(&env, remote.clone(), ports2.clone(), None, tasks.clone());
    let (cleanup_entered, cleanup_release) = arm(&ports2.task_gate);
    let _stream2 = service2.subscribe(&env.sid).await.unwrap();
    cleanup_entered.await.unwrap();

    env.logout_session(&env.sid).await;
    let sid_b = env.login_account("synthetic-b").await;
    let transition = tasks.transition_account(Some(ACCOUNT), Some("synthetic-b"));
    let cancelled = transition.cancel_previous().await;
    assert_eq!(cancelled, 1, "the startup cleanup is scoped to the account");
    drop(cleanup_release);
    settle_bg().await;
    assert_eq!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .len(),
        1,
        "an account switch must leave the marker open"
    );
    assert!(ports2.removed_tasks.lock().unwrap().is_empty());
    assert!(ports2.deleted_files.lock().unwrap().is_empty());

    env.logout_session(&sid_b).await;
    let sid_a = env.login_account(ACCOUNT).await;
    let transition = tasks.transition_account(Some("synthetic-b"), Some(ACCOUNT));
    transition.cancel_previous().await;
    let ports3 = RecordingPorts::new(vec![Ok(CloudTaskState::Failed)]);
    let service3 =
        attach_with_cleanup_tasks(&env, remote.clone(), ports3.clone(), None, tasks.clone());
    let _stream3 = service3.subscribe(&sid_a).await.unwrap();
    settle_bg().await;
    assert_eq!(*ports3.queried_tasks.lock().unwrap(), vec![task_id.clone()]);
    assert_eq!(
        *ports3.removed_tasks.lock().unwrap(),
        vec![(task_id, false)]
    );
    assert_eq!(*ports3.deleted_files.lock().unwrap(), vec![vec![file_id]]);
    settle_cleanups(&env).await;
    assert!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
    );
}

async fn paused_upload_with_tasks(
    env: &Env,
    remote: &Arc<RecoveryRemote>,
    ports: Arc<RecordingPorts>,
    request: &str,
    tasks: &TaskRegistry,
) -> (
    Arc<TransferService>,
    tokio::sync::mpsc::Receiver<mypikpak_core::transfers::TransferEvent>,
    mypikpak_domain::transfers::TransferId,
    String,
    String,
) {
    let service = attach_with_cleanup_tasks(env, remote.clone(), ports, None, tasks.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let task = env.admit(&service, request).await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Pause, &task).await, 0);
    drop(release);
    wait_state(&mut stream, &task, TransferState::Paused).await;
    let row = env.row(&task);
    let task_id = row.remote_task_id.clone().unwrap();
    let file_id = row.remote_file_id.clone().unwrap();
    (service, stream, task, task_id, file_id)
}

#[tokio::test]
async fn lc35_cancel_running_upload_cleans_up_after_worker_stops() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Queued)]);
    let service = attach_with_cleanup(&env, remote.clone(), ports.clone(), None);
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_part();
    let task = env.admit(&service, "req-lc35-cancel-running").await;
    entered.await.unwrap();
    let row = env.row(&task);
    let expected_task_id = row.remote_task_id.clone().unwrap();
    let expected_file_id = row.remote_file_id.clone().unwrap();
    assert_eq!(env.control(&service, ControlAction::Cancel, &task).await, 0);
    drop(release);
    wait_removed(&mut stream, &task).await;

    settle_bg().await;
    assert_eq!(
        *ports.queried_tasks.lock().unwrap(),
        vec![expected_task_id.clone()]
    );
    assert_eq!(
        *ports.removed_tasks.lock().unwrap(),
        vec![(expected_task_id, false)]
    );
    assert_eq!(
        *ports.queried_entries.lock().unwrap(),
        vec![expected_file_id.clone()]
    );
    assert_eq!(
        *ports.deleted_files.lock().unwrap(),
        vec![vec![expected_file_id]]
    );
    settle_cleanups(&env).await;
    assert!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn lc35_whole_upload_completing_during_cancel_deletes_nothing() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        trf_common::plan_whole(),
        false,
    );
    let ports = RecordingPorts::new(Vec::new());
    let service = attach_with_cleanup(&env, remote.clone(), ports.clone(), None);
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let (entered, release) = remote.gate_whole();
    let task = env.admit(&service, "req-lc35-cancel-whole").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Cancel, &task).await, 0);
    drop(release);
    wait_removed(&mut stream, &task).await;

    settle_bg().await;
    assert!(ports.queried_tasks.lock().unwrap().is_empty());
    assert!(ports.queried_entries.lock().unwrap().is_empty());
    assert!(ports.removed_tasks.lock().unwrap().is_empty());
    assert!(ports.deleted_files.lock().unwrap().is_empty());
    settle_cleanups(&env).await;
    assert!(
        env.store
            .load_upload_remote_cleanups(ACCOUNT)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn lc35_r6_startup_retry_load_failure_is_logged() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    env.store.fail_cleanup_loads(true);
    let diag = Arc::new(Mutex::new(Vec::new()));
    let ports = RecordingPorts::new(Vec::new());
    let service = attach_with_cleanup(&env, remote, ports, Some(diag.clone()));
    let _stream = service.subscribe(&env.sid).await.unwrap();
    settle_bg().await;
    let lines = diag.lock().unwrap();
    assert!(
        lines
            .iter()
            .any(|line| line == "op=transfer.upload_cleanup code=storage_failed"),
        "a failed startup cleanup load must be logged: {lines:?}"
    );
}
