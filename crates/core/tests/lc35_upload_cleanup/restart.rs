//! LC-35 / K1 to K4: a cleanup that is interrupted, and what the next start
//! may still delete.

use super::*;
use mypikpak_domain::transfers::TransferId;

/// The step of the first run at which the app stops, right after the server
/// task was deleted.
#[derive(Clone, Copy, Debug)]
enum StopAt {
    EntryRead,
    PermanentDelete,
}

pub(super) async fn env_with_remote() -> (Env, Arc<RecoveryRemote>) {
    let env = Env::new(trf_common::SIZE).await;
    let remote = RecoveryRemote::new(
        Server::new(),
        env.store.clone(),
        env.clock.clone(),
        plan_parts(),
        false,
    );
    (env, remote)
}

pub(super) fn open_cleanups(env: &Env) -> usize {
    env.store
        .load_upload_remote_cleanups(ACCOUNT)
        .unwrap()
        .len()
}

/// A next start of the app on the same store.
async fn next_start(
    env: &Env,
    remote: &Arc<RecoveryRemote>,
    sid: &str,
    ports: &Arc<RecordingPorts>,
) {
    let service = attach_with_cleanup(env, remote.clone(), ports.clone(), None);
    let _stream = service.subscribe(sid).await.unwrap();
    settle_bg().await;
}

#[tokio::test]
async fn lc35_k1_stop_after_the_task_delete_still_cleans_a_pending_entry() {
    for stop in [StopAt::EntryRead, StopAt::PermanentDelete] {
        for phase in [
            EntryPhase::Pending,
            EntryPhase::Complete,
            EntryPhase::Missing,
            EntryPhase::Unknown,
        ] {
            let case = format!("stop at {stop:?}, next start sees {phase:?}");
            let (env, remote) = env_with_remote().await;
            let tasks = TaskRegistry::new();
            let ports1 = RecordingPorts::new(vec![Ok(CloudTaskState::Running)]);
            let (service, _stream, task, task_id, file_id) =
                paused_upload_with_tasks(&env, &remote, ports1.clone(), "req-k1-stop", &tasks)
                    .await;
            let (entered, _never_released) = arm(match stop {
                StopAt::EntryRead => &ports1.entry_gate,
                StopAt::PermanentDelete => &ports1.delete_gate,
            });
            service.remove(&env.sid, vec![task], false).await.unwrap();
            entered.await.unwrap();
            tasks.shutdown().await;
            assert_eq!(
                *ports1.removed_tasks.lock().unwrap(),
                vec![(task_id.clone(), false)],
                "{case}"
            );
            assert_eq!(open_cleanups(&env), 1, "{case}: the marker stays open");

            let ports2 =
                RecordingPorts::with_phases(vec![Err(DomainError::TaskNotFound)], vec![Ok(phase)]);
            next_start(&env, &remote, &env.sid, &ports2).await;

            assert_eq!(
                *ports2.queried_tasks.lock().unwrap(),
                vec![task_id],
                "{case}"
            );
            assert!(ports2.removed_tasks.lock().unwrap().is_empty(), "{case}");
            assert_eq!(
                *ports2.queried_entries.lock().unwrap(),
                vec![file_id.clone()],
                "{case}: the entry is read directly before a delete"
            );
            let expected = if phase == EntryPhase::Pending {
                vec![vec![file_id]]
            } else {
                Vec::new()
            };
            assert_eq!(*ports2.deleted_files.lock().unwrap(), expected, "{case}");
            assert_eq!(open_cleanups(&env), 0, "{case}: the retry closes it");
        }
    }
}

#[tokio::test]
async fn lc35_k1_lost_answer_of_the_task_delete_still_cleans_the_entry() {
    let (env, remote) = env_with_remote().await;
    let ports1 = RecordingPorts::new(vec![Ok(CloudTaskState::Running)]);
    ports1
        .remove_replies
        .lock()
        .unwrap()
        .push_back(Err(DomainError::NetworkFailed));
    let (service, _stream, task, _task_id, file_id) =
        paused_upload(&env, &remote, ports1.clone(), "req-k1-lost").await;
    service.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;
    assert!(ports1.queried_entries.lock().unwrap().is_empty());
    assert!(ports1.deleted_files.lock().unwrap().is_empty());
    assert_eq!(open_cleanups(&env), 1);

    let ports2 = RecordingPorts::new(vec![Err(DomainError::TaskNotFound)]);
    next_start(&env, &remote, &env.sid, &ports2).await;
    assert_eq!(*ports2.deleted_files.lock().unwrap(), vec![vec![file_id]]);
    assert_eq!(open_cleanups(&env), 0);
}

#[tokio::test]
async fn lc35_k1_not_found_without_the_mark_deletes_nothing_at_the_next_start() {
    let (env, remote) = env_with_remote().await;
    // The first run never got to the task delete, so somebody else removed the
    // task: its file is not ours to delete.
    let ports1 = RecordingPorts::new(vec![Err(DomainError::NetworkFailed)]);
    let (service, _stream, task, task_id, _file_id) =
        paused_upload(&env, &remote, ports1.clone(), "req-k1-unmarked").await;
    service.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;
    assert_eq!(open_cleanups(&env), 1);

    let ports2 = RecordingPorts::new(vec![Err(DomainError::TaskNotFound)]);
    next_start(&env, &remote, &env.sid, &ports2).await;
    assert_eq!(*ports2.queried_tasks.lock().unwrap(), vec![task_id]);
    assert!(ports2.queried_entries.lock().unwrap().is_empty());
    assert!(ports2.deleted_files.lock().unwrap().is_empty());
    assert_eq!(open_cleanups(&env), 0);
}

#[tokio::test]
async fn lc35_k2_sign_in_error_at_the_next_start_leaves_the_marker() {
    for error in [
        DomainError::AuthExpired,
        DomainError::AuthDenied,
        DomainError::SessionChanged,
        DomainError::StaleSession,
        DomainError::IdentityUnavailable,
    ] {
        let (env, remote) = env_with_remote().await;
        let ports1 = RecordingPorts::new(vec![Err(DomainError::NetworkFailed)]);
        let (service, _stream, task, _task_id, file_id) =
            paused_upload(&env, &remote, ports1, "req-k2-signin").await;
        service.remove(&env.sid, vec![task], false).await.unwrap();
        settle_bg().await;
        assert_eq!(open_cleanups(&env), 1, "{error:?}");

        let ports2 = RecordingPorts::new(vec![Err(error)]);
        next_start(&env, &remote, &env.sid, &ports2).await;
        assert_eq!(ports2.queried_tasks.lock().unwrap().len(), 1, "{error:?}");
        assert_eq!(
            open_cleanups(&env),
            1,
            "{error:?} says nothing about the cleanup"
        );

        let ports3 = RecordingPorts::new(vec![Ok(CloudTaskState::Running)]);
        next_start(&env, &remote, &env.sid, &ports3).await;
        assert_eq!(*ports3.deleted_files.lock().unwrap(), vec![vec![file_id]]);
        assert_eq!(open_cleanups(&env), 0, "{error:?}");
    }
}

/// The provider asks with whatever session is live, so account B can get a 404
/// for a task of account A before the host has cancelled A's tasks.
#[tokio::test]
async fn lc35_k2_answer_of_another_account_leaves_the_marker_in_the_first_run() {
    let (env, remote) = env_with_remote().await;
    let ports = RecordingPorts::new(vec![Err(DomainError::TaskNotFound)]);
    let (service, _stream, task, _task_id, _file_id) =
        paused_upload(&env, &remote, ports.clone(), "req-k2-first").await;
    let (entered, release) = arm(&ports.task_gate);
    service.remove(&env.sid, vec![task], false).await.unwrap();
    entered.await.unwrap();
    env.logout_session(&env.sid).await;
    env.login_account("synthetic-b").await;
    drop(release);
    settle_bg().await;
    assert_eq!(open_cleanups(&env), 1);
    assert!(ports.deleted_files.lock().unwrap().is_empty());
}

#[tokio::test]
async fn lc35_k2_answer_of_another_account_leaves_the_marker_at_the_next_start() {
    let (env, remote) = env_with_remote().await;
    let ports1 = RecordingPorts::new(vec![Err(DomainError::NetworkFailed)]);
    let (service, _stream, task, _task_id, _file_id) =
        paused_upload(&env, &remote, ports1, "req-k2-next").await;
    service.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;

    let ports2 = RecordingPorts::new(vec![Err(DomainError::TaskNotFound)]);
    let (entered, release) = arm(&ports2.task_gate);
    let service2 = attach_with_cleanup(&env, remote.clone(), ports2.clone(), None);
    let _stream2 = service2.subscribe(&env.sid).await.unwrap();
    entered.await.unwrap();
    env.logout_session(&env.sid).await;
    env.login_account("synthetic-b").await;
    drop(release);
    settle_bg().await;
    assert_eq!(open_cleanups(&env), 1);
    assert!(ports2.deleted_files.lock().unwrap().is_empty());
}

/// A sign-out between two steps ends the run: nothing more is sent, and the
/// marker waits for the next sign-in of the account.
#[tokio::test]
async fn lc35_k2_logout_in_the_middle_leaves_the_marker_and_deletes_nothing() {
    for before_task_delete in [true, false] {
        let case = format!("logout before the task delete: {before_task_delete}");
        let (env, remote) = env_with_remote().await;
        let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Running)]);
        let (service, _stream, task, task_id, file_id) =
            paused_upload(&env, &remote, ports.clone(), "req-k2-logout").await;
        let (entered, release) = arm(if before_task_delete {
            &ports.task_gate
        } else {
            &ports.entry_gate
        });
        service.remove(&env.sid, vec![task], false).await.unwrap();
        entered.await.unwrap();
        env.logout_session(&env.sid).await;
        drop(release);
        settle_bg().await;
        assert_eq!(
            ports.removed_tasks.lock().unwrap().is_empty(),
            before_task_delete,
            "{case}"
        );
        assert!(ports.deleted_files.lock().unwrap().is_empty(), "{case}");
        assert_eq!(open_cleanups(&env), 1, "{case}");

        let sid = env.login_account(ACCOUNT).await;
        let answer = if before_task_delete {
            Ok(CloudTaskState::Running)
        } else {
            Err(DomainError::TaskNotFound)
        };
        let ports2 = RecordingPorts::new(vec![answer]);
        next_start(&env, &remote, &sid, &ports2).await;
        assert_eq!(
            *ports2.queried_tasks.lock().unwrap(),
            vec![task_id],
            "{case}"
        );
        assert_eq!(
            *ports2.deleted_files.lock().unwrap(),
            vec![vec![file_id]],
            "{case}"
        );
        assert_eq!(open_cleanups(&env), 0, "{case}");
    }
}

/// K3: the removed row and its marker are one write; without the marker the
/// row keeps its server ids and the upload stays.
#[tokio::test]
async fn lc35_k3_a_marker_that_cannot_be_written_leaves_the_row_as_it_was() {
    let (env, remote) = env_with_remote().await;
    let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Running)]);
    let (service, _stream, task, task_id, file_id) =
        paused_upload(&env, &remote, ports.clone(), "req-k3").await;
    env.store.fail_cleanup_marks(true);
    let outcome = service
        .remove(&env.sid, vec![task.clone()], false)
        .await
        .unwrap();
    settle_bg().await;
    let row = env.row(&task);
    assert_eq!(
        (row.state, row.remote_task_id, row.remote_file_id),
        (
            TransferState::Paused,
            Some(task_id.clone()),
            Some(file_id.clone())
        ),
        "no row without its marker"
    );
    let refused: Vec<_> = outcome
        .failed_file_deletes
        .iter()
        .map(|item| (&item.transfer_id, item.code.as_str()))
        .collect();
    assert_eq!(refused, vec![(&task, "storage_failed")]);
    assert!(ports.queried_tasks.lock().unwrap().is_empty());
    assert!(ports.deleted_files.lock().unwrap().is_empty());

    env.store.fail_cleanup_marks(false);
    service.remove(&env.sid, vec![task], false).await.unwrap();
    settle_bg().await;
    assert_eq!(*ports.queried_tasks.lock().unwrap(), vec![task_id]);
    assert_eq!(*ports.deleted_files.lock().unwrap(), vec![vec![file_id]]);
}

/// K4: a queued upload that already has a server task and placeholder.
#[tokio::test]
async fn lc35_k4_cancel_of_a_queued_upload_with_references_cleans_both_ids() {
    let (env, remote) = env_with_remote().await;
    let ports = RecordingPorts::new(vec![Ok(CloudTaskState::Queued)]);
    let (service, mut stream, task, task_id, file_id) =
        paused_upload(&env, &remote, ports.clone(), "req-k4-first").await;
    service.set_max_concurrent(1).await.unwrap();
    let (entered, release) = remote.gate_part();
    let busy: TransferId = env.admit(&service, "req-k4-busy").await;
    entered.await.unwrap();
    assert_eq!(env.control(&service, ControlAction::Resume, &task).await, 0);
    let row = env.row(&task);
    assert_eq!(
        (row.state, row.remote_task_id, row.remote_file_id),
        (
            TransferState::Queued,
            Some(task_id.clone()),
            Some(file_id.clone())
        )
    );

    assert_eq!(env.control(&service, ControlAction::Cancel, &task).await, 0);
    wait_removed(&mut stream, &task).await;
    settle_bg().await;
    assert_eq!(*ports.queried_tasks.lock().unwrap(), vec![task_id.clone()]);
    assert_eq!(*ports.removed_tasks.lock().unwrap(), vec![(task_id, false)]);
    assert_eq!(
        *ports.queried_entries.lock().unwrap(),
        vec![file_id.clone()]
    );
    assert_eq!(*ports.deleted_files.lock().unwrap(), vec![vec![file_id]]);
    assert_eq!(open_cleanups(&env), 0);
    assert_eq!(env.control(&service, ControlAction::Cancel, &busy).await, 0);
    drop(release);
}
