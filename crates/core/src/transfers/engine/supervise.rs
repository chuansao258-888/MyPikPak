//! TRF-D06: worker lifetime supervision.
//!
//! A transfer worker runs in its own task, so a panic inside a provider or the
//! staging layer would otherwise end it silently: the row stays active, the
//! scheduler keeps its slot and remove refuses the still-active task. The
//! supervisor awaits the worker and turns a panic into the failure report that
//! worker would have sent, so every abnormal exit leaves the active states.

use std::future::Future;

use tokio::task::AbortHandle;

use crate::transfers::engine::core::{Engine, WorkerReport};

/// Aborts the worker task when the supervising task is cancelled, so the entry
/// in `Engine::workers` keeps the abort-the-worker semantics the engine relies
/// on, however the row is failed or the service is dropped. Aborting a worker
/// that already finished is a no-op.
struct WorkerAbort(AbortHandle);

impl Drop for WorkerAbort {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Engine {
    /// Spawns `worker` under a supervisor. `failure` is the report the worker
    /// would have sent for a fatal error; it goes out only when the worker
    /// panicked, so the normal completion, stop and cancellation paths keep
    /// their meaning.
    pub(in crate::transfers) fn spawn_supervised(
        &mut self,
        kind: &'static str,
        attempt: u64,
        worker: impl Future<Output = ()> + Send + 'static,
        failure: WorkerReport,
    ) {
        let reports = self.reports.clone();
        let diag = self.diag.clone();
        let spawns = self.spawns.clone();
        let handle = self.spawns.spawn(
            "transfer.supervisor",
            crate::shared::tasks::TaskScope::named(format!("transfer-attempt:{attempt}")),
            async move {
                let worker = spawns.spawn(
                    "transfer.worker",
                    crate::shared::tasks::TaskScope::named(format!("transfer-attempt:{attempt}")),
                    worker,
                );
                let _guard = WorkerAbort(worker.abort_handle());
                if let Err(error) = worker.await
                    && error.is_panic()
                {
                    // Never the entry, path or link: a panic payload can carry any of
                    // them, so only this fixed shape reaches the log.
                    if let Some(sink) = &diag {
                        sink(format!("worker_panic kind={kind} attempt={attempt}"));
                    }
                    let _ = reports.send(failure);
                }
            },
        );
        crate::shared::sync::lock(&self.workers).insert(attempt, handle);
    }
}
