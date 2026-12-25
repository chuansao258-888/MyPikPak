//! APH-R7: the counters of a photo run and its bounded event stream.

use super::{ActorPhotoChange, ActorPhotoProgress, ActorPhotoRunState, job::PhotoRun};
use mypikpak_domain::limits::ACTOR_PHOTO_EVENT_INTERVAL_MS;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

pub(super) struct Emitter {
    events: UnboundedSender<ActorPhotoProgress>,
    session_id: String,
    job_id: String,
    /// The total of the start until the run has read its actors.
    pub total: u64,
    pub javdb_closed: bool,
    done: u64,
    found: u64,
    pending: Vec<ActorPhotoChange>,
    dirty: bool,
    last_emit: Option<tokio::time::Instant>,
}

impl Emitter {
    pub fn new(run: &PhotoRun) -> Self {
        Self {
            events: run.events.clone(),
            session_id: run.session_id.clone(),
            job_id: run.job_id.clone(),
            total: run.total,
            javdb_closed: false,
            done: 0,
            found: 0,
            pending: Vec::new(),
            dirty: false,
            last_emit: None,
        }
    }

    // reuse-ignore: actor photo progress counter update; unrelated to bounded ring record
    pub fn record(&mut self, change: Option<ActorPhotoChange>) {
        self.done += 1;
        if let Some(change) = change {
            self.found += 1;
            self.pending.push(change);
        }
        self.dirty = true;
    }

    // reuse-ignore: actor photo progress event emit; unrelated to the throttled HTTP send
    fn send(&mut self, state: ActorPhotoRunState, at: tokio::time::Instant) {
        let changed = std::mem::take(&mut self.pending);
        let _ = self.events.send(ActorPhotoProgress {
            session_id: self.session_id.clone(),
            job_id: self.job_id.clone(),
            done: self.done,
            total: self.total,
            found: self.found,
            remaining: self.total.saturating_sub(self.found),
            javdb_closed: self.javdb_closed,
            state,
            changed,
        });
        self.last_emit = Some(at);
        self.dirty = false;
    }

    pub fn maybe_running(&mut self) {
        if !self.dirty {
            return;
        }
        let now = crate::shared::clock::monotonic_now();
        if let Some(last) = self.last_emit
            && now.duration_since(last) < Duration::from_millis(ACTOR_PHOTO_EVENT_INTERVAL_MS)
        {
            return;
        }
        self.send(ActorPhotoRunState::Running, now);
    }

    // reuse-ignore: actor photo run final event (APH-R7); unrelated to cloud preview finish
    pub async fn finish(&mut self, state: ActorPhotoRunState) {
        if let Some(last) = self.last_emit {
            let interval = Duration::from_millis(ACTOR_PHOTO_EVENT_INTERVAL_MS);
            let elapsed = crate::shared::clock::monotonic_now().duration_since(last);
            if elapsed < interval {
                crate::shared::retry::sleep_for(interval - elapsed).await;
            }
        }
        self.send(state, crate::shared::clock::monotonic_now());
    }
}
