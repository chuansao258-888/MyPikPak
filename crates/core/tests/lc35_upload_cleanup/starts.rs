//! LC-35 / S7 to S10: when the retry of a start runs, what closes a marker,
//! and which server task a resumed upload leaves behind.

use super::restart::{env_with_remote, open_cleanups};
use super::trf_common::wait_state_long;
use super::*;
use mypikpak_domain::transfers::TransferId;

/// Waits until no cleanup run is registered any more. The clock of these tests
/// is paused, so this takes no real time, and it stands still while a store
/// call runs.
async fn cleanup_runs_end(tasks: &TaskRegistry) {
    for _ in 0..1_000 {
        let names = tasks.active_names();
        if !names.iter().any(|name| name == "transfer.upload-cleanup") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("the cleanup did not end");
}

/// A removed upload whose first run ended with `first`; the marker is open.
/// Returns the ids of its server task and its placeholder.
async fn open_marker(
    env: &Env,
    remote: &Arc<RecoveryRemote>,
    tasks: &TaskRegistry,
    first: &Arc<RecordingPorts>,
) -> (String, String) {
    let (service, _stream, task, task_id, file_id) =
        paused_upload_with_tasks(env, remote, first.clone(), "req-s8", tasks).await;
    service.remove(&env.sid, vec![task], false).await.unwrap();
    cleanup_runs_end(tasks).await;
    assert_eq!(open_cleanups(env), 1);
    (task_id, file_id)
}

/// A next start of the app on the same store, until its retry is over.
async fn start_with(
    env: &Env,
    remote: &Arc<RecoveryRemote>,
    tasks: &TaskRegistry,
    ports: &Arc<RecordingPorts>,
) {
    let service =
        attach_with_cleanup_tasks(env, remote.clone(), ports.clone(), None, tasks.clone());
    let _stream = service.subscribe(&env.sid).await.unwrap();
    cleanup_runs_end(tasks).await;
}

fn answer_of_delete(id: &str, outcome: MutationOutcome) -> Vec<BatchItemResult> {
    vec![BatchItemResult {
        entry_id: EntryId(id.into()),
        name: id.into(),
        outcome,
        final_name: None,
        code: None,
        receipt: None,
    }]
}

/// The first start fails while it recovers another upload, the second one is
/// complete: one marker gets one run, although the first start is repeated.
#[tokio::test(start_paused = true)]
async fn lc35_s7_a_repeated_session_start_runs_each_marker_once() {
    let (env, remote) = env_with_remote().await;
    let tasks = TaskRegistry::new();
    let first = RecordingPorts::new(vec![Err(DomainError::NetworkFailed)]);
    let (service, mut stream, task, task_id, file_id) =
        paused_upload_with_tasks(&env, &remote, first, "req-s7", &tasks).await;
    let (entered, release) = remote.gate_part();
    let other: TransferId = env.admit(&service, "req-s7-other").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Pause, &other).await, 0);
    drop(release);
    wait_state(&mut stream, &other, TransferState::Paused).await;
    service.remove(&env.sid, vec![task], false).await.unwrap();
    cleanup_runs_end(&tasks).await;
    assert_eq!(open_cleanups(&env), 1);

    let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Running)]);
    // A run that starts too early stands here, with its marker still open.
    let (entered, release) = arm(&ports.task_gate);
    let next = attach_with_cleanup_tasks(&env, remote.clone(), ports.clone(), None, tasks.clone());
    env.store.fail_upload_saves(true);
    assert!(next.subscribe(&env.sid).await.is_err());
    env.store.fail_upload_saves(false);
    let _stream = next.subscribe(&env.sid).await.unwrap();
    entered.await.unwrap();
    drop(release);
    cleanup_runs_end(&tasks).await;

    assert_eq!(*ports.queried_tasks.lock().unwrap(), vec![task_id]);
    assert_eq!(*ports.deleted_files.lock().unwrap(), vec![vec![file_id]]);
    assert_eq!(open_cleanups(&env), 0);
}

#[tokio::test(start_paused = true)]
async fn lc35_s8_without_an_answer_the_fifth_start_closes_the_marker() {
    let (env, remote) = env_with_remote().await;
    let tasks = TaskRegistry::new();
    let first = RecordingPorts::new(vec![Err(DomainError::NetworkFailed)]);
    let (task_id, _file_id) = open_marker(&env, &remote, &tasks, &first).await;
    for start in 1..=5 {
        let error = if start % 2 == 0 {
            DomainError::DriveTimeout
        } else {
            DomainError::NetworkFailed
        };
        let ports = RecordingPorts::new(vec![Err(error)]);
        start_with(&env, &remote, &tasks, &ports).await;
        assert_eq!(
            *ports.queried_tasks.lock().unwrap(),
            vec![task_id.clone()],
            "start {start}"
        );
        assert!(ports.deleted_files.lock().unwrap().is_empty());
        assert_eq!(open_cleanups(&env), usize::from(start < 5), "start {start}");
    }
}

/// The task was deleted, its answer was lost and the next start had no
/// network: the placeholder is still found and deleted later.
#[tokio::test(start_paused = true)]
async fn lc35_s8_a_start_without_network_does_not_give_up_the_placeholder() {
    let (env, remote) = env_with_remote().await;
    let tasks = TaskRegistry::new();
    let first = RecordingPorts::new(vec![Ok(CloudTaskState::Running)]);
    first
        .remove_replies
        .lock()
        .unwrap()
        .push_back(Err(DomainError::MutationUnknown));
    let (_task_id, file_id) = open_marker(&env, &remote, &tasks, &first).await;

    let offline = RecordingPorts::new(vec![Err(DomainError::NetworkFailed)]);
    start_with(&env, &remote, &tasks, &offline).await;
    assert_eq!(open_cleanups(&env), 1);

    let online = RecordingPorts::new(vec![Err(DomainError::TaskNotFound)]);
    start_with(&env, &remote, &tasks, &online).await;
    assert_eq!(*online.deleted_files.lock().unwrap(), vec![vec![file_id]]);
    assert_eq!(open_cleanups(&env), 0);
}

#[tokio::test(start_paused = true)]
async fn lc35_s8_a_refusal_closes_the_marker_and_a_lost_answer_does_not() {
    for (outcome, open) in [(MutationOutcome::Failed, 0), (MutationOutcome::Unknown, 1)] {
        let (env, remote) = env_with_remote().await;
        let tasks = TaskRegistry::new();
        let first = RecordingPorts::new(vec![Err(DomainError::NetworkFailed)]);
        let (_task_id, file_id) = open_marker(&env, &remote, &tasks, &first).await;
        let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Running)]);
        ports
            .delete_replies
            .lock()
            .unwrap()
            .push_back(Ok(answer_of_delete(&file_id, outcome)));
        start_with(&env, &remote, &tasks, &ports).await;
        assert_eq!(ports.deleted_files.lock().unwrap().len(), 1);
        assert_eq!(open_cleanups(&env), open, "delete answered {outcome:?}");
    }
    let (env, remote) = env_with_remote().await;
    let tasks = TaskRegistry::new();
    let first = RecordingPorts::new(vec![Err(DomainError::NetworkFailed)]);
    open_marker(&env, &remote, &tasks, &first).await;
    let refused = RecordingPorts::new(vec![Err(DomainError::PermissionDenied)]);
    start_with(&env, &remote, &tasks, &refused).await;
    assert_eq!(open_cleanups(&env), 0, "the server refused the task query");
}

/// The create of a resume can name a new server task; the removal has to look
/// at that one.
#[tokio::test(start_paused = true)]
async fn lc35_s9_a_resumed_multipart_upload_is_cleaned_up_by_its_new_task() {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        true,
    );
    remote.drop_part_numbers.lock().unwrap().insert(2);
    let tasks = TaskRegistry::new();
    let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Running)]);
    let service =
        attach_with_cleanup_tasks(&env, remote.clone(), ports.clone(), None, tasks.clone());
    let mut stream = service.subscribe(&env.sid).await.unwrap();
    let task = env.admit(&service, "req-s9").await;
    wait_state_long(&mut stream, &task, TransferState::Failed).await;
    let before = env.row(&task);
    assert_ne!(before.remote_task_id.as_deref(), Some("task-of-resume"));

    // The automatic retry (TRF-U05) resumes the upload.
    *remote.task_of_resume.lock().unwrap() = Some("task-of-resume".into());
    wait_state_long(&mut stream, &task, TransferState::Failed).await;
    assert!(remote.resumed() > 0);
    let after = env.row(&task);
    assert_eq!(after.remote_task_id.as_deref(), Some("task-of-resume"));
    assert_eq!(after.remote_file_id, before.remote_file_id);

    service.remove(&env.sid, vec![task], false).await.unwrap();
    cleanup_runs_end(&tasks).await;
    assert_eq!(*ports.queried_tasks.lock().unwrap(), ["task-of-resume"]);
    assert_eq!(
        *ports.deleted_files.lock().unwrap(),
        vec![vec![before.remote_file_id.unwrap()]]
    );
}

/// The sign-in can be seen here before the host has opened the account.
#[tokio::test(start_paused = true)]
async fn lc35_s10_a_retry_refused_for_a_closed_account_is_logged() {
    let (env, remote) = env_with_remote().await;
    let tasks = TaskRegistry::new();
    let first = RecordingPorts::new(vec![Err(DomainError::NetworkFailed)]);
    let (_task_id, file_id) = open_marker(&env, &remote, &tasks, &first).await;

    tasks.close_account(ACCOUNT).await;
    let refused = RecordingPorts::new(Vec::new());
    let lines = Arc::new(Mutex::new(Vec::new()));
    let service = attach_with_cleanup_tasks(
        &env,
        remote.clone(),
        refused.clone(),
        Some(lines.clone()),
        tasks.clone(),
    );
    let _stream = service.subscribe(&env.sid).await.unwrap();
    assert_eq!(
        *lines.lock().unwrap(),
        ["op=transfer.upload_cleanup code=account_closed"]
    );
    assert!(refused.queried_tasks.lock().unwrap().is_empty());
    assert_eq!(open_cleanups(&env), 1);

    tasks.open_account(ACCOUNT);
    let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Running)]);
    start_with(&env, &remote, &tasks, &ports).await;
    assert_eq!(*ports.deleted_files.lock().unwrap(), vec![vec![file_id]]);
    assert_eq!(open_cleanups(&env), 0);
}
