use mypikpak_domain::{
    session::AccountScope,
    transfers::{OperationId, TransferId, TransferState},
};

use super::ports::UploadResult;
use super::runner::validate_receipt;
use crate::transfers::{
    engine::core::{Engine, EngineCommand},
    state::{UPLOAD_AUTO_RECONCILE_DELAY_MS, UPLOAD_AUTO_RETRY_DELAY_MS, transient_upload_code},
    store_call::store_call,
    views::TransferUpdate,
};

impl Engine {
    /// TRF-U05 (f): arm one delayed automatic re-queue (5/15/45 s per retry
    /// ordinal, UPL-PR-4). The row keeps its `Failed` state until the timer
    /// fires; every later action is re-checked when it does.
    pub(super) fn schedule_upload_auto_retry(
        &mut self,
        id: &TransferId,
        attempt: u64,
        retries: u32,
    ) {
        let Some(delay) = UPLOAD_AUTO_RETRY_DELAY_MS.get(retries as usize).copied() else {
            return;
        };
        let Some(epoch) = self.current.as_ref().map(|current| current.epoch) else {
            return;
        };
        if let Some(runtime) = self.tasks.get_mut(id) {
            runtime.auto_retries = retries + 1;
        }
        let tx = self.commands.clone();
        let id = id.clone();
        self.spawns.spawn(
            "transfer.upload-auto-retry",
            crate::shared::tasks::TaskScope::Global,
            async move {
                crate::shared::retry::sleep_ms(delay).await;
                super::diag::record_upload_wait_ms(delay);
                let _ = tx.send(EngineCommand::UploadAutoRetry { id, attempt, epoch });
            },
        );
    }

    /// TRF-U05 (f): the single automatic reconcile of one ambiguous run.
    pub(super) fn schedule_upload_auto_reconcile(&mut self, id: &TransferId, attempt: u64) {
        let Some(epoch) = self.current.as_ref().map(|current| current.epoch) else {
            return;
        };
        if let Some(runtime) = self.tasks.get_mut(id) {
            runtime.auto_reconciled_attempt = attempt;
        }
        let tx = self.commands.clone();
        let id = id.clone();
        self.spawns.spawn(
            "transfer.upload-auto-reconcile",
            crate::shared::tasks::TaskScope::Global,
            async move {
                crate::shared::retry::sleep_ms(UPLOAD_AUTO_RECONCILE_DELAY_MS).await;
                let _ = tx.send(EngineCommand::UploadAutoReconcile { id, attempt, epoch });
            },
        );
    }

    /// TRF-U05 (f): Retry on an ambiguous row reconciles first; the query
    /// runs off the actor and answers through `UploadRetryReconciled`.
    pub(super) fn spawn_upload_reconcile(
        &mut self,
        id: TransferId,
        attempt: u64,
        operation: OperationId,
    ) {
        let Some(account) = self
            .tasks
            .get(&id)
            .and_then(|runtime| runtime.upload.as_ref())
            .map(|upload| upload.account.clone())
        else {
            return;
        };
        self.spawn_upload_query(id, account, attempt, operation, true);
    }

    fn spawn_upload_query(
        &self,
        id: TransferId,
        account: AccountScope,
        attempt: u64,
        operation: OperationId,
        user_retry: bool,
    ) {
        let Some(remote) = self.upload.as_ref().map(|assembly| assembly.remote.clone()) else {
            return;
        };
        let tx = self.commands.clone();
        self.spawns.spawn(
            "transfer.upload-query",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let outcome = remote
                    .get_upload_result(&account, &operation)
                    .await
                    .unwrap_or(UploadResult::Unknown);
                let _ = tx.send(EngineCommand::UploadRetryReconciled {
                    id,
                    attempt,
                    operation,
                    user_retry,
                    outcome,
                });
            },
        );
    }

    /// UPL-PR-4: the armed command only applies while the row is the very
    /// `Failed` run it was scheduled for; Remove, Pause, a new run or a
    /// session change drops it.
    fn auto_retry_still_applies(&self, id: &TransferId, attempt: u64, epoch: u64) -> bool {
        let current_epoch = self.current.as_ref().map(|current| current.epoch);
        current_epoch == Some(epoch)
            && self.tasks.get(id).is_some_and(|runtime| {
                runtime.task.state == TransferState::Failed
                    && runtime.upload.as_ref().is_some_and(|upload| {
                        upload.attempt == attempt && transient_upload_code(upload.error.as_deref())
                    })
            })
    }

    pub(in crate::transfers) async fn handle_upload_auto_retry(
        &mut self,
        id: &TransferId,
        attempt: u64,
        epoch: u64,
    ) {
        if !self.auto_retry_still_applies(id, attempt, epoch) {
            return;
        }
        // The same transition a manual Retry performs (breakpoints kept,
        // TRF-U04) but without resetting the chain counter, so the total
        // automatic budget stays at 3.
        self.requeue_failed_row(id, false).await;
    }

    pub(in crate::transfers) async fn handle_upload_auto_reconcile(
        &mut self,
        id: &TransferId,
        attempt: u64,
        epoch: u64,
    ) {
        let current_epoch = self.current.as_ref().map(|current| current.epoch);
        let applies = current_epoch == Some(epoch)
            && self.tasks.get(id).is_some_and(|runtime| {
                runtime.task.state == TransferState::Failed
                    && runtime.upload.as_ref().is_some_and(|upload| {
                        upload.attempt == attempt
                            && upload.error.as_deref() == Some("outcome_unknown")
                    })
            });
        if !applies {
            return;
        }
        let Some(upload) = self
            .tasks
            .get(id)
            .and_then(|runtime| runtime.upload.clone())
        else {
            return;
        };
        // The one reconcile budget for this run is consumed here, before the
        // query; a `Failed(network_failed)` re-queue may arm it again later.
        self.spawn_upload_query(id.clone(), upload.account, attempt, upload.operation, false);
    }

    pub(in crate::transfers) async fn handle_upload_reconciled(
        &mut self,
        id: TransferId,
        attempt: u64,
        operation: OperationId,
        user_retry: bool,
        outcome: UploadResult,
    ) {
        let Some(runtime) = self.tasks.get(&id) else {
            return;
        };
        let applies = runtime.task.state == TransferState::Failed
            && runtime.upload.as_ref().is_some_and(|upload| {
                upload.attempt == attempt
                    && upload.operation == operation
                    && upload.error.as_deref() == Some("outcome_unknown")
            });
        if !applies {
            return;
        }
        let outcome = match outcome {
            // PV-26: proven absent means the attempt never completed; it is
            // re-runnable, never a confirmed upload.
            UploadResult::Absent => UploadResult::Failed { retryable: true },
            UploadResult::Confirmed(receipt) => match validate_receipt(receipt) {
                Ok(receipt) => UploadResult::Confirmed(receipt),
                Err(_) => UploadResult::Unknown,
            },
            other => other,
        };
        if self
            .apply_upload_reconcile(&id, Some((attempt, operation, outcome)))
            .await
            .is_err()
        {
            return;
        }
        if !user_retry || !self.tasks.contains_key(&id) {
            return;
        }
        // TRF-U06: a user Retry re-queues whatever the reconcile did not confirm.
        let still_failed = self.tasks.get(&id).is_some_and(|runtime| {
            runtime.task.state == TransferState::Failed
                && matches!(
                    runtime
                        .upload
                        .as_ref()
                        .and_then(|upload| upload.error.as_deref()),
                    Some("outcome_unknown") | Some("network_failed")
                )
        });
        if still_failed {
            self.requeue_failed_row(&id, true).await;
        }
    }

    /// The `Queued` transition of a Retry without re-entering the
    /// reconcile-first branch (TRF-U04: valid breakpoints are kept).
    /// `reset_budget` restarts the automatic chain for user-driven re-queues.
    async fn requeue_failed_row(&mut self, id: &TransferId, reset_budget: bool) {
        let Some(mut next) = self
            .tasks
            .get(id)
            .and_then(|runtime| runtime.upload.clone())
        else {
            return;
        };
        if next.state != TransferState::Failed {
            return;
        }
        next.state = TransferState::Queued;
        next.error = None;
        let resumable = self
            .tasks
            .get(id)
            .and_then(|runtime| runtime.upload_checkpoint.as_ref())
            .is_some()
            || self.load_multipart_checkpoint(id).await.is_some();
        let reset_checkpoint = !resumable;
        if reset_checkpoint {
            next.bytes = 0;
        }
        if let Err(error) = self.save_upload(next).await {
            self.fail_runtime(id, error).await;
            self.pump().await;
            return;
        }
        super::diag::record_upload_retry();
        let Some(runtime) = self.tasks.get_mut(id) else {
            return;
        };
        if reset_checkpoint {
            runtime.upload_checkpoint = None;
            let _ = store_call(&self.store, {
                let id = id.clone();
                move |store| store.clear_upload_multipart_checkpoint(&id)
            })
            .await;
        }
        if reset_budget {
            runtime.auto_retries = 0;
            runtime.auto_reconciled_attempt = 0;
        }
        let view = runtime.view();
        self.emit(TransferUpdate::Task(view));
        self.scheduler.enqueue_kind(
            id.clone(),
            crate::transfers::scheduler::TransferKind::Upload,
        );
        self.pump().await;
    }
}
