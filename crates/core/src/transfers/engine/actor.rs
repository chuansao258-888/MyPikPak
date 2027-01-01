use tokio::{sync::mpsc, task::JoinHandle};

use crate::transfers::{
    engine::core::{Engine, EngineCommand, WorkerReport},
    runtime::{Runtime, Subscriber},
    state::SUBSCRIPTION_BUFFER,
    views::TransferEvent,
};
use mypikpak_domain::{error::DomainError, transfers::TransferState};

/// The spawned command loop started by `TransferService::with_uploads`.
pub(in crate::transfers) fn spawn_command_loop(
    mut engine: Engine,
    mut command_rx: mpsc::UnboundedReceiver<EngineCommand>,
    mut report_rx: mpsc::UnboundedReceiver<WorkerReport>,
) -> JoinHandle<()> {
    let spawns = engine.spawns.clone();
    spawns.spawn(
        "transfer.engine",
        crate::shared::tasks::TaskScope::Global,
        async move {
        let pace = std::sync::Arc::clone(&engine.pace);
        let mut pace_changes = pace.subscribe();
        loop {
            let settling_old_commit = if engine.session_stale() {
                engine.subscribers.clear();
                if engine.tasks.values().any(Runtime::has_commit_permit) {
                    true
                } else {
                    engine.teardown().await;
                    false
                }
            } else {
                false
            };
            tokio::select! {
                command = command_rx.recv(), if !settling_old_commit => {
                    let Some(command) = command else { break };
                    match command {
                        EngineCommand::Snapshot { expected, reply } => {
                            let result = engine.ensure_session(&expected).await
                                .map(|_| engine.snapshot());
                            let _ = reply.send(result);
                        }
                        EngineCommand::Subscribe { expected, reply } => {
                            let result = engine.ensure_session(&expected).await.map(|_| {
                                let (tx, rx) = mpsc::channel(SUBSCRIPTION_BUFFER);
                                let _ = tx.try_send(TransferEvent::Snapshot(engine.snapshot()));
                                engine.subscribers.push(Subscriber { sender: tx, resync_pending: false });
                                rx
                            });
                            let _ = reply.send(result);
                        }
                        EngineCommand::Register { expected, epoch, tasks, reply } => {
                            let result = engine.register(&expected, epoch, tasks).await;
                            let _ = reply.send(result);
                        }
                        EngineCommand::RegisterUploads { expected, epoch, tasks, reply } => {
                            let _ = reply.send(engine.register_uploads(&expected, epoch, tasks).await);
                        }
                        EngineCommand::ReconcileUpload { expected, id, outcome, reply } => {
                            let _ = reply.send(engine.reconcile_upload(&expected, id, outcome).await);
                        }
                        EngineCommand::Control { expected, action, ids, reply } => {
                            let result = match engine.ensure_session(&expected).await {
                                Ok(()) => engine.handle_control(action, ids).await,
                                Err(error) => Err(error),
                            };
                            let _ = reply.send(result);
                        }
                        EngineCommand::Remove { expected, ids, delete_local, reply } => {
                            let result = match engine.ensure_session(&expected).await {
                                Ok(()) => engine.handle_remove(ids, delete_local).await,
                                Err(error) => Err(error),
                            };
                            let _ = reply.send(result);
                        }
                        EngineCommand::RevealTarget { expected, id, reply } => {
                            let result = engine.ensure_session(&expected).await.and_then(|_| {
                                engine.tasks.get(&id)
                                    .filter(|runtime| runtime.task.state == TransferState::Completed)
                                    .and_then(|runtime| runtime.task.final_file.clone()
                                        .map(|file| (file, runtime.task.display_name.clone())))
                                    .ok_or(DomainError::TransferNotFound)
                            });
                            let _ = reply.send(result);
                        }
                        EngineCommand::SetMaxConcurrent { kind, max, reply } => {
                            let result = if max == 0 {
                                Err(DomainError::InvalidInput)
                            } else {
                                for direction in [crate::transfers::scheduler::TransferKind::Download, crate::transfers::scheduler::TransferKind::Upload] {
                                    if kind.is_none_or(|kind| kind == direction) {
                                        engine.scheduler.set_max_active(direction, max);
                                    }
                                }
                                engine.pump().await;
                                Ok(())
                            };
                            let _ = reply.send(result);
                        }
                        EngineCommand::ObserveTerminal { reply } => {
                            let _ = reply.send(Ok(engine.observe_terminal()));
                        }
                        EngineCommand::UploadAutoRetry { id, attempt, epoch } => {
                            engine.handle_upload_auto_retry(&id, attempt, epoch).await;
                        }
                        EngineCommand::UploadAutoReconcile { id, attempt, epoch } => {
                            engine.handle_upload_auto_reconcile(&id, attempt, epoch).await;
                        }
                        EngineCommand::UploadRetryReconciled { id, attempt, operation, user_retry, outcome } => {
                            engine.handle_upload_reconciled(id, attempt, operation, user_retry, outcome).await;
                        }
                        EngineCommand::SessionObserved => {}
                        EngineCommand::RegisterUploadFolders { expected, epoch, jobs, reply } => {
                            let _ = reply.send(engine.register_folder_jobs(&expected, epoch, jobs).await);
                        }
                        EngineCommand::UploadFolderScanProgress { key, files, bytes, done, error } => {
                            engine.handle_scan_progress(key, files, bytes, done, error).await;
                        }
                        EngineCommand::UploadFolderRetry { id, epoch } => {
                            engine.handle_job_file_retry(&id, epoch).await;
                        }
                        EngineCommand::UploadFolderListDue { account, target, epoch } => {
                            if !engine.session_stale()
                                && engine.current.as_ref().is_some_and(|current| current.epoch == epoch)
                            {
                                engine.notify_target_throttled(&account, target.as_ref(), true);
                            }
                        }
                        EngineCommand::ControlUploadFolders { expected, action, job_ids, reply } => {
                            let result = match engine.ensure_session(&expected).await {
                                Ok(()) => engine.handle_control_folders(action, job_ids).await
                                    .map(|()| engine.folders_view()),
                                Err(error) => Err(error),
                            };
                            let _ = reply.send(result);
                        }
                        EngineCommand::UploadFoldersSnapshot { expected, reply } => {
                            let _ = reply.send(engine.folders_snapshot(&expected).await);
                        }
                        EngineCommand::UploadFolderFiles { expected, job_id, reply } => {
                            let _ = reply.send(engine.folder_files_snapshot(&expected, &job_id).await);
                        }
                        EngineCommand::UploadFolderFailures { expected, job_id, cursor, reply } => {
                            let _ = reply.send(engine.folder_failures(&expected, &job_id, cursor).await);
                        }
                        EngineCommand::FlushUploadFolders { epoch } => {
                            if engine.current.as_ref().is_some_and(|current| current.epoch == epoch)
                            {
                                engine.folders_flush_pending = false;
                                engine.flush_folders();
                            }
                        }
                        EngineCommand::JobFileFailed => engine.after_job_file().await,
                        EngineCommand::HoldRestoredFolders { hold } => {
                            engine.set_hold_restored(hold).await;
                        }
                        EngineCommand::UploadFolderTargetReady { job_id, epoch, result } => {
                            engine.finish_job_recreation(job_id, epoch, result).await;
                        }
                        EngineCommand::FolderRunEnded { run, result } => {
                            engine.finish_folder_run(run, result).await;
                        }
                    }
                    engine.update_local_count();
                }
                report = report_rx.recv() => {
                    if let Some(report) = report {
                        engine.handle_report(report).await;
                    }
                }
                () = pace.moved(&mut pace_changes), if !settling_old_commit => {
                    engine.handle_pace_change().await;
                    engine.update_local_count();
                }
            }
        }
        let mut workers = crate::shared::sync::lock(&engine.workers);
        for handle in workers.values() {
            handle.abort();
        }
        workers.clear();
        },
    )
}
