//! `SubtitleAiService`: at most one running run and a short queue, the state as
//! a watch value, and the `PlaybackObserver` of the player. It carries SAI-R4 to
//! SAI-R7, SAI-R9 and SAI-R12, and `retain_account`, which the one clean-up
//! place calls on sign-out and on a change of the account.

mod account;
mod active;
mod download;
mod lines;
mod observer;
mod queue;
mod round;
mod show;
mod start;
mod upload;
mod worker;

#[cfg(test)]
mod tests;

pub use start::{StartOutcome, StartRequest};

use super::{
    RunSnapshot, RunState,
    ports::{
        Computer, PartStore, RunListener, RunStore, SoundSource, SpeechEngine, SubtitleUpload,
        SubtitleView, TranslateEngine,
    },
};
use crate::{
    limits::SAI_RUN_KEEP_MS,
    playback::PlaybackClock,
    session::SessionService,
    shared::{store_call::store_call, sync::lock, tasks::TaskRegistry},
};
use active::ActiveRun;
use mypikpak_domain::error::DomainError;
use queue::State;
use show::Unseen;
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, watch};

pub struct SubtitleAiDeps {
    pub session: Arc<SessionService>,
    pub sound: Arc<dyn SoundSource>,
    pub speech: Arc<dyn SpeechEngine>,
    pub translator: Arc<dyn TranslateEngine>,
    pub parts: Arc<dyn PartStore>,
    pub runs: Arc<dyn RunStore>,
    pub upload: Arc<dyn SubtitleUpload>,
    pub view: Arc<dyn SubtitleView>,
    pub listener: Arc<dyn RunListener>,
    pub computer: Arc<dyn Computer>,
    pub clock: Arc<dyn PlaybackClock>,
    pub tasks: TaskRegistry,
}

pub struct SubtitleAiService {
    deps: SubtitleAiDeps,
    /// Never held over an await. Order: this lock, then the one of a run.
    state: Mutex<State>,
    snapshots: watch::Sender<Vec<RunSnapshot>>,
    /// SAI-R9: a player waits for its data.
    buffering: watch::Sender<bool>,
    /// A run came into the queue.
    wake: Notify,
    unseen: Unseen,
}

impl SubtitleAiService {
    /// The task registry shutdown budget.
    pub const SHUTDOWN_DEADLINE_MS: u64 = crate::limits::SHUTDOWN_DEADLINE_MS;

    pub fn new(deps: SubtitleAiDeps) -> Self {
        Self {
            deps,
            state: Mutex::default(),
            snapshots: watch::Sender::new(Vec::new()),
            buffering: watch::Sender::new(false),
            wake: Notify::new(),
            unseen: Unseen::default(),
        }
    }

    /// At the start of the app, before the first run: what an earlier one left
    /// behind, and runs that nobody used for 30 days.
    pub async fn start_up(&self) -> Result<(), DomainError> {
        self.deps.sound.clear().await;
        let runs = Arc::clone(&self.deps.runs);
        let oldest = self.deps.clock.now_ms().saturating_sub(SAI_RUN_KEEP_MS);
        store_call(move || runs.delete_runs_before(oldest)).await
    }

    /// Every run of this account that the app has worked on since its start.
    pub fn watch(&self) -> watch::Receiver<Vec<RunSnapshot>> {
        self.snapshots.subscribe()
    }

    /// Current component readiness snapshot (empty before the first look finishes).
    pub fn parts_watch(&self) -> watch::Receiver<Vec<super::PartStatus>> {
        self.deps.parts.watch()
    }

    /// Work that must keep a hidden app alive, including a download before its first progress update.
    pub fn busy(&self) -> bool {
        let state = lock(&self.state);
        !state.is_idle()
            || state
                .download
                .as_ref()
                .is_some_and(|download| !download.is_finished())
            || self
                .snapshots
                .borrow()
                .iter()
                .any(|run| run.state == RunState::Uploading)
    }

    pub fn snapshot(&self, run_id: &str) -> Option<RunSnapshot> {
        lock(&self.state).snapshot(run_id)
    }

    /// A run that works or waits, else the one of this video that ended last.
    pub fn run_of_entry(&self, entry: &mypikpak_domain::playback::EntryId) -> Option<RunSnapshot> {
        choose_run_of_entry(&self.snapshots.borrow(), entry)
    }

    /// SAI-R12: whether this player session is still open to the run service.
    // reuse-ignore: SAI-R12 assembly test reads whether the service recorded the player
    pub fn player_is_open(&self, playback_id: &mypikpak_domain::playback::PlaybackId) -> bool {
        lock(&self.state).players.contains_key(playback_id)
    }

    fn publish(&self, state: &State) {
        self.snapshots.send_replace(state.snapshots());
    }

    /// Changes nothing once the run was stopped, replaced or ended.
    fn set_state(&self, run: &ActiveRun, to: RunState) {
        let state = lock(&self.state);
        if state.holds(run) {
            run.set_state(to);
            self.publish(&state);
        }
    }

    /// The account of the run is still the one that is signed in.
    fn check_account(&self, run: &ActiveRun) -> Result<(), DomainError> {
        let account = self.deps.session.committed_account(run.login_session())?;
        if account == run.key().account {
            Ok(())
        } else {
            Err(DomainError::SessionChanged)
        }
    }

    async fn save(&self, run: &ActiveRun) -> Result<(), DomainError> {
        self.save_as(run, run.state_at_rest()).await
    }

    /// Compares the account again when the write is over.
    async fn save_as(&self, run: &ActiveRun, state: RunState) -> Result<(), DomainError> {
        let stored = run.to_store(state, self.deps.clock.now_ms());
        let runs = Arc::clone(&self.deps.runs);
        self.deps
            .session
            .with_committed_write(run.login_session(), None, move |account| {
                if *account != stored.key.account {
                    return Err(DomainError::SessionChanged);
                }
                runs.save_run(&stored)
            })
            .await
    }
}

/// A run that works or waits comes before one that has ended. `runs` lists a
/// live run first and, among ended runs, the one that ended last first.
pub fn choose_run_of_entry(
    runs: &[RunSnapshot],
    entry: &mypikpak_domain::playback::EntryId,
) -> Option<RunSnapshot> {
    let of_entry = || runs.iter().filter(|run| run.key.entry == *entry);
    of_entry()
        .find(|run| run_under_way(run.state))
        .or_else(|| of_entry().next())
        .cloned()
}

fn run_under_way(state: RunState) -> bool {
    matches!(
        state,
        RunState::Waiting | RunState::Listening | RunState::Translating | RunState::Uploading
    )
}
