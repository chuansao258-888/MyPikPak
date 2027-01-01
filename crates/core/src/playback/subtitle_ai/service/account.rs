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
        let Some(worker) = worker else {
            return;
        };
        // The engines are ended after the work that could start them again.
        worker.handle.abort();
        let _ = worker.handle.await;
        self.deps.translator.release().await;
        self.deps.sound.clear().await;
    }
}
