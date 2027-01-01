//! SAI-R9: what ends when somebody signs out or the account changes.

use super::SubtitleAiService;
use crate::shared::sync::lock;

impl SubtitleAiService {
    /// Ends the run, the queue, the engines and the sound files of every other
    /// account. Afterwards nothing of it is read, stored or uploaded any more.
    pub async fn retain_account(&self, account: Option<&str>) {
        let (foreign, worker) = {
            let mut state = lock(&self.state);
            let foreign = state.take_foreign(account);
            for run in &foreign {
                run.stop();
            }
            self.forget_foreign_start(&mut state, account);
            self.publish(&state);
            let worker = state
                .worker
                .take_if(|worker| account != Some(worker.account.as_str()));
            (foreign, worker)
        };
        for run in &foreign {
            self.unseen.forget(run);
        }
        let should_clear = worker.is_some() || !foreign.is_empty() || account.is_none();
        if let Some(worker) = worker {
            // End the work that could start the engines again first.
            worker.handle.abort();
            let _ = worker.handle.await;
        }
        if should_clear {
            self.deps.translator.release().await;
            self.deps.sound.clear().await;
        }
    }

    /// SAI-R13: ends every run and the engines before the parts are deleted.
    pub async fn halt_for_delete(&self) {
        let runs = {
            let mut state = lock(&self.state);
            let runs: Vec<_> = state
                .snapshots()
                .iter()
                .filter_map(|snapshot| state.by_id(&snapshot.request_id))
                .collect();
            for run in &runs {
                run.set_state(super::super::RunState::Stopped);
                run.stop();
                state.end(run);
            }
            self.publish(&state);
            runs
        };
        for run in &runs {
            self.unseen.forget(run);
        }
        self.cancel_download();
        let worker = lock(&self.state).worker.take();
        if let Some(worker) = worker {
            worker.handle.abort();
            let _ = worker.handle.await;
        }
        self.deps.translator.release().await;
        self.deps.sound.clear().await;
    }
}
