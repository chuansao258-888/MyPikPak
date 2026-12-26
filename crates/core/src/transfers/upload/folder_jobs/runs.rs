use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::mpsc::UnboundedSender;

use super::{check::FolderCheckResult, feeder::PreparedPortion};
use crate::transfers::engine::core::{Engine, EngineCommand};

static NEXT_RUN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::transfers) struct FolderRun {
    number: u64,
    epoch: u64,
    pub job_id: String,
    checking: bool,
}

impl FolderRun {
    pub(super) fn new(job_id: String, epoch: u64, checking: bool) -> Self {
        Self {
            number: NEXT_RUN.fetch_add(1, Ordering::Relaxed),
            epoch,
            job_id,
            checking,
        }
    }
}

pub(in crate::transfers) enum FolderRunResult {
    Portion(Box<PreparedPortion>),
    Check(Box<FolderCheckResult>),
}

pub(super) struct FolderRunGuard {
    tx: UnboundedSender<EngineCommand>,
    run: Option<FolderRun>,
}

impl FolderRunGuard {
    pub(super) fn new(tx: UnboundedSender<EngineCommand>, run: FolderRun) -> Self {
        Self { tx, run: Some(run) }
    }

    pub(super) fn finish(mut self, result: FolderRunResult) {
        self.send(Some(result));
    }

    fn send(&mut self, result: Option<FolderRunResult>) {
        if let Some(run) = self.run.take() {
            let _ = self.tx.send(EngineCommand::FolderRunEnded { run, result });
        }
    }
}

impl Drop for FolderRunGuard {
    fn drop(&mut self) {
        self.send(None);
    }
}

fn release(slot: &mut Option<FolderRun>, run: &FolderRun) -> bool {
    if slot.as_ref() != Some(run) {
        return false;
    }
    *slot = None;
    true
}

impl Engine {
    pub(super) fn invalidate_folder_runs(&mut self, job_id: &str) {
        for slot in [&mut self.feeding_job, &mut self.checking_job] {
            if let Some(run) = slot.clone().filter(|run| run.job_id == job_id) {
                release(slot, &run);
            }
        }
    }

    // reuse-ignore: owns background reader and checker completion; job_feed_state only reads one job
    pub(in crate::transfers) async fn finish_folder_run(
        &mut self,
        run: FolderRun,
        result: Option<FolderRunResult>,
    ) {
        if self.session_stale()
            || self.current.as_ref().map(|current| current.epoch) != Some(run.epoch)
        {
            return;
        }
        let slot = if run.checking {
            &mut self.checking_job
        } else {
            &mut self.feeding_job
        };
        if !release(slot, &run) {
            return;
        }
        self.mark_job_dirty(&run.job_id);
        match result {
            Some(FolderRunResult::Portion(portion)) => {
                self.handle_portion_ready(run.job_id, *portion).await
            }
            Some(FolderRunResult::Check(result)) => {
                self.handle_check_done(run.job_id, *result).await
            }
            None if self
                .job_feed_state(&run.job_id)
                .is_some_and(|(feedable, _)| feedable) =>
            {
                self.stop_job(&run.job_id, "source_unreadable").await;
            }
            None => {}
        }
        self.after_job_file().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lupb2_2_old_run_cannot_release_new_run_in_same_job() {
        for checking in [false, true] {
            let old = FolderRun::new("job".into(), 1, checking);
            let new = FolderRun::new("job".into(), 1, checking);
            let mut slot = Some(new.clone());
            assert!(!release(&mut slot, &old));
            assert_eq!(slot, Some(new.clone()));
            assert!(release(&mut slot, &new));
            assert!(slot.is_none());
        }
    }
}
