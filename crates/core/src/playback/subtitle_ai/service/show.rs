//! SAI-R7: new lines on their way to the player, at most once per
//! `SAI_RELOAD_INTERVAL_MS`. A show that has to wait stays noted and takes the
//! newest lines when its time comes.

use super::{SubtitleAiService, active::ActiveRun};
use crate::shared::{sync::lock, tasks::PollTick};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

#[derive(Default)]
pub(super) struct Unseen {
    runs: Mutex<Vec<Arc<ActiveRun>>>,
    added: Notify,
}

impl Unseen {
    pub(super) fn add(&self, run: &Arc<ActiveRun>) {
        let mut runs = lock(&self.runs);
        if !runs.iter().any(|noted| Arc::ptr_eq(noted, run)) {
            runs.push(Arc::clone(run));
        }
        self.added.notify_one();
    }

    /// A replaced run, or the one of another account, is never shown again.
    pub(super) fn forget(&self, run: &Arc<ActiveRun>) {
        lock(&self.runs).retain(|noted| !Arc::ptr_eq(noted, run));
    }

    fn take(&self) -> Option<Arc<ActiveRun>> {
        let mut runs = lock(&self.runs);
        (!runs.is_empty()).then(|| runs.remove(0))
    }

    async fn next(&self) -> Arc<ActiveRun> {
        loop {
            if let Some(run) = self.take() {
                return run;
            }
            self.added.notified().await;
        }
    }
}

impl SubtitleAiService {
    /// One tick of the poller that owns the wait between two shows.
    pub(super) async fn show_next(&self) -> PollTick {
        let run = self.unseen.next().await;
        if let Some(text) = run.srt_text() {
            // SAI-R7: the user chose another subtitle, or the player is closed.
            // The run goes on.
            let _ = self.deps.view.show(run.key(), &text).await;
        }
        PollTick::Active
    }
}
