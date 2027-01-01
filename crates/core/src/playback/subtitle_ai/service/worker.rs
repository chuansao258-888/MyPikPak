//! The loop that works: one piece of the first run, then it looks again which
//! run is the first. It ends when nothing was to do for the idle time (SAI-R9).

use super::super::{RunState, ports::RunNotice};
use super::{SubtitleAiService, active::ActiveRun};
use crate::{
    limits::{SAI_ENGINE_IDLE_MS, SAI_RELOAD_INTERVAL_MS},
    shared::{
        sync::lock,
        tasks::{PollSpec, run_poller},
    },
};
use mypikpak_domain::error::DomainError;
use std::{sync::Arc, time::Duration};

impl SubtitleAiService {
    /// The lines are shown beside the work, so that the wait between two shows
    /// holds up neither the next piece nor a stop.
    pub(super) async fn work(self: Arc<Self>) {
        let service = &*self;
        let showing = run_poller(PollSpec::new(SAI_RELOAD_INTERVAL_MS), |_| {
            service.show_next()
        });
        tokio::select! {
            () = self.work_on_queue() => {}
            _ = showing => {}
        }
    }

    async fn work_on_queue(self: &Arc<Self>) {
        loop {
            match self.first_run() {
                Some(run) => self.advance(&run).await,
                None => {
                    if self.rest().await {
                        return;
                    }
                }
            }
        }
    }

    fn first_run(&self) -> Option<Arc<ActiveRun>> {
        let state = lock(&self.state);
        let run = state.take_turn()?;
        self.publish(&state);
        Some(run)
    }

    /// Waits for another run. True: none came, the engines and the loop ended.
    async fn rest(&self) -> bool {
        let idle = Duration::from_millis(SAI_ENGINE_IDLE_MS);
        if tokio::time::timeout(idle, self.wake.notified())
            .await
            .is_ok()
        {
            return false;
        }
        self.deps.translator.release().await;
        let mut state = lock(&self.state);
        let is_over = state.is_idle();
        if is_over {
            state.worker = None;
        }
        is_over
    }

    /// 「停止」 drops the step at whatever it waits for, which ends its program.
    async fn advance(self: &Arc<Self>, run: &Arc<ActiveRun>) {
        let result = tokio::select! {
            biased;
            () = run.stopped() => Ok(()),
            result = self.next_step(run) => result,
        };
        let is_stopped = !lock(&self.state).holds(run);
        if is_stopped || result.is_err() {
            self.deps.sound.clear().await;
        }
        if let Err(error) = result {
            self.end_run(run, RunState::Failed(error)).await;
        }
    }

    // reuse-ignore: chooses between another round and the end; read_sound reads the sound of one round
    async fn next_step(self: &Arc<Self>, run: &Arc<ActiveRun>) -> Result<(), DomainError> {
        if run.duration_ms() == 0 {
            let audio_track = run.audio_track();
            let length_ms = self
                .deps
                .sound
                .length_ms(&run.key().account, &run.key().entry, audio_track.as_deref())
                .await?;
            if length_ms == 0 {
                return Err(DomainError::SourceUnreadable);
            }
            self.check_account(run)?;
            run.set_duration_ms(length_ms);
            self.save(run).await?;
            let state = lock(&self.state);
            if state.holds(run) {
                self.publish(&state);
            }
        }
        let position = lock(&self.state).position_of(&run.key().entry);
        match run.next_piece(position) {
            Some((piece, is_first_round)) => self.round(run, piece, is_first_round).await,
            None => self.finish_run(run).await,
        }
    }

    /// Writes the last state of a run and tells it once. The run of an account
    /// that signed out only disappears.
    pub(super) async fn end_run(&self, run: &ActiveRun, last: RunState) {
        if self.check_account(run).is_err() {
            let mut state = lock(&self.state);
            state.remove(run);
            self.publish(&state);
            return;
        }
        // The row comes first, so that 「重试」 finds it. The end stands also when
        // the row could not be written: the next start goes on from the last
        // block, or asks for the upload first.
        let _ = self.save_as(run, last).await;
        {
            let mut state = lock(&self.state);
            if !state.holds(run) {
                return;
            }
            run.set_state(last);
            state.end(run);
            self.publish(&state);
        }
        let notice = if last == RunState::Done {
            RunNotice::Done
        } else {
            RunNotice::Failed
        };
        self.tell(run, notice);
    }

    pub(super) fn tell(&self, run: &ActiveRun, notice: RunNotice) {
        self.deps
            .listener
            .notice(notice, run.run_id(), &run.video_name());
    }
}
