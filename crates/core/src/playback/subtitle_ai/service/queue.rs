//! Which runs there are and which one works. The first run of the queue works,
//! the others wait for its next piece. A finished film leaves the queue for its
//! upload, so that the engines are free for the next one.

use super::super::{RunKey, RunSnapshot, RunState};
use super::{active::ActiveRun, download::Download};
use crate::{limits::SAI_QUEUE_MAX, shared::tasks::TaskHandle};
use mypikpak_domain::{drive::EntryId, playback::PlaybackId};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct State {
    queue: VecDeque<Arc<ActiveRun>>,
    uploads: Vec<Arc<ActiveRun>>,
    ended: VecDeque<RunSnapshot>,
    pub(super) players: HashMap<PlaybackId, Player>,
    pub(super) worker: Option<Worker>,
    pub(super) download: Option<Download>,
}

/// What an open player shows now.
pub(super) struct Player {
    pub(super) entry: EntryId,
    pub(super) position_ms: Option<u64>,
    pub(super) buffering: bool,
}

pub(super) struct Worker {
    pub(super) account: String,
    pub(super) handle: TaskHandle<()>,
}

impl State {
    fn active(&self) -> impl Iterator<Item = &Arc<ActiveRun>> {
        self.queue.iter().chain(&self.uploads)
    }

    pub(super) fn holds(&self, run: &ActiveRun) -> bool {
        self.active()
            .any(|active| std::ptr::eq(Arc::as_ptr(active), run))
    }

    pub(super) fn by_key(&self, key: &RunKey) -> Option<Arc<ActiveRun>> {
        self.active().find(|run| run.key() == key).cloned()
    }

    /// SAI-R7: lines of a live run of this video, any target language.
    pub(super) fn live_srt_of(&self, account: &str, entry: &EntryId) -> Option<String> {
        self.active()
            .filter(|run| run.key().account == account && run.key().entry == *entry)
            .find_map(|run| run.srt_text())
    }

    pub(super) fn by_id(&self, run_id: &str) -> Option<Arc<ActiveRun>> {
        self.active().find(|run| run.run_id() == run_id).cloned()
    }

    pub(super) fn is_full(&self) -> bool {
        self.queue.len() >= SAI_QUEUE_MAX
    }

    pub(super) fn is_idle(&self) -> bool {
        self.queue.is_empty()
    }

    /// The run that works now; a run that it overtook waits.
    pub(super) fn take_turn(&self) -> Option<Arc<ActiveRun>> {
        for waiting in self.queue.iter().skip(1) {
            waiting.set_state(RunState::Waiting);
        }
        self.queue.front().cloned()
    }

    pub(super) fn enqueue(&mut self, run: Arc<ActiveRun>, first: bool) {
        self.ended.retain(|ended| ended.key != *run.key());
        if first {
            self.queue.push_front(run);
        } else {
            self.queue.push_back(run);
        }
    }

    /// SAI-R12: the runs of a video that the user opened go first.
    pub(super) fn bring_to_front(&mut self, entry: &EntryId) {
        let (wanted, others): (VecDeque<_>, VecDeque<_>) = self
            .queue
            .drain(..)
            .partition(|run| run.key().entry == *entry);
        self.queue = wanted;
        self.queue.extend(others);
    }

    pub(super) fn queued_for(&self, entry: &EntryId) -> Vec<Arc<ActiveRun>> {
        self.queue
            .iter()
            .filter(|run| run.key().entry == *entry)
            .cloned()
            .collect()
    }

    pub(super) fn begin_upload(&mut self, run: Arc<ActiveRun>) {
        self.remove(&run);
        self.ended.retain(|ended| ended.key != *run.key());
        self.uploads.push(run);
    }

    pub(super) fn remove(&mut self, run: &ActiveRun) {
        let is_other = |active: &Arc<ActiveRun>| !std::ptr::eq(Arc::as_ptr(active), run);
        self.queue.retain(is_other);
        self.uploads.retain(is_other);
    }

    /// Leaves the run with its last state for the panel.
    pub(super) fn end(&mut self, run: &ActiveRun) {
        self.remove(run);
        self.ended.push_front(run.snapshot());
        self.ended.truncate(SAI_QUEUE_MAX);
    }

    /// Takes out every run of another account.
    pub(super) fn take_foreign(&mut self, account: Option<&str>) -> Vec<Arc<ActiveRun>> {
        let is_own = |key: &RunKey| account == Some(key.account.as_str());
        self.ended.retain(|ended| is_own(&ended.key));
        let foreign: Vec<_> = self
            .active()
            .filter(|run| !is_own(run.key()))
            .cloned()
            .collect();
        for run in &foreign {
            self.remove(run);
        }
        foreign
    }

    /// Where a player is in this video.
    pub(super) fn position_of(&self, entry: &EntryId) -> Option<u64> {
        self.players
            .values()
            .filter(|player| player.entry == *entry)
            .find_map(|player| player.position_ms)
    }

    pub(super) fn snapshot(&self, run_id: &str) -> Option<RunSnapshot> {
        self.by_id(run_id).map(|run| run.snapshot()).or_else(|| {
            self.ended
                .iter()
                .find(|ended| ended.request_id == run_id)
                .cloned()
        })
    }

    pub(super) fn snapshots(&self) -> Vec<RunSnapshot> {
        self.active()
            .map(|run| run.snapshot())
            .chain(self.ended.iter().cloned())
            .collect()
    }
}
