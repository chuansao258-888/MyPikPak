use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_domain::playback::{
    FilmQueue, MediaEntryRef, MediaVariant, PlaybackEvent, PlaybackId, PlaybackPhase,
    PlaybackState, SessionKey, WindowLabel,
};
use tokio::{sync::Mutex as AsyncMutex, sync::mpsc};

use super::PlaybackService;

pub(super) struct SessionCore {
    pub(super) generation: u64,
    pub(super) film: FilmQueue,
    pub(super) state: PlaybackState,
    pub(super) variants: Vec<MediaVariant>,
    pub(super) resume_from_ms: Option<u64>,
    pub(super) subscriber: Option<mpsc::UnboundedSender<PlaybackEvent>>,
}

pub(super) struct SessionRecord {
    pub(super) playback_id: PlaybackId,
    pub(super) window_label: WindowLabel,
    pub(super) account: String,
    /// Login session and epoch captured at open; re-checked after every
    /// controller start (M8-R24).
    pub(super) login_session: String,
    pub(super) login_epoch: u64,
    /// True once a close path has claimed this record (M8-R24).
    pub(super) released: AtomicBool,
    /// True while a started controller for `key()` needs exactly one release.
    /// Owned transitions happen under `command_lock`.
    pub(super) controller_live: AtomicBool,
    /// Serializes commands of this session; held across awaits (M8-R19).
    pub(super) command_lock: AsyncMutex<()>,
    /// Synchronous field guard; never held across an await.
    pub(super) core: Mutex<SessionCore>,
}

impl SessionRecord {
    pub(super) fn key(&self) -> SessionKey {
        let core = self.core.lock().unwrap();
        self.key_with(core.generation)
    }

    pub(super) fn key_with(&self, generation: u64) -> SessionKey {
        SessionKey {
            playback_id: self.playback_id.clone(),
            window_label: self.window_label.clone(),
            generation,
        }
    }

    /// Ownership triple check: playback id, window label and generation (M8-R19/M8-R20).
    pub(super) fn holds(&self, key: &SessionKey) -> bool {
        !self.released.load(Ordering::Acquire) && self.key() == *key
    }

    pub(super) fn is_released(&self) -> bool {
        self.released.load(Ordering::Acquire)
    }

    pub(super) fn current_entry(&self) -> MediaEntryRef {
        let core = self.core.lock().unwrap();
        core.film.items[core.film.index as usize].clone()
    }

    pub(super) fn position_and_duration(&self) -> (u64, u64) {
        let core = self.core.lock().unwrap();
        (core.state.position_ms, core.state.duration_ms)
    }

    pub(super) fn set_state(&self, state: PlaybackState) {
        self.core.lock().unwrap().state = state;
    }

    pub(super) fn set_phase(&self, phase: PlaybackPhase) {
        self.core.lock().unwrap().state.phase = phase;
    }

    pub(super) fn current_phase(&self) -> PlaybackPhase {
        self.core.lock().unwrap().state.phase
    }

    pub(super) fn current_state(&self) -> PlaybackState {
        self.core.lock().unwrap().state.clone()
    }

    pub(super) fn current_variants(&self) -> Vec<MediaVariant> {
        self.core.lock().unwrap().variants.clone()
    }

    pub(super) fn set_position(&self, position_ms: u64) {
        self.core.lock().unwrap().state.position_ms = position_ms;
    }

    pub(super) fn set_generation(&self, generation: u64) {
        self.core.lock().unwrap().generation = generation;
    }

    pub(super) fn current_film(&self) -> FilmQueue {
        self.core.lock().unwrap().film.clone()
    }

    pub(super) fn resume_from_ms(&self) -> Option<u64> {
        self.core.lock().unwrap().resume_from_ms
    }

    /// M8-R19 step commit: same window, next generation, new entry centered.
    pub(super) fn apply_step(
        &self,
        new_key: &SessionKey,
        film: FilmQueue,
        descriptor: &crate::playback::ports::MediaDescriptor,
        resume_from_ms: Option<u64>,
    ) {
        let mut core = self.core.lock().unwrap();
        core.generation = new_key.generation;
        core.film = film;
        core.variants = descriptor.variants.clone();
        core.resume_from_ms = resume_from_ms;
        core.state = PlaybackState {
            phase: PlaybackPhase::Playing,
            position_ms: resume_from_ms.unwrap_or(0),
            duration_ms: descriptor.duration_ms,
            variant_id: descriptor
                .variants
                .first()
                .map(|variant| variant.variant_id.clone()),
        };
    }

    pub(super) fn set_subscriber(&self, sender: mpsc::UnboundedSender<PlaybackEvent>) {
        self.core.lock().unwrap().subscriber = Some(sender);
    }

    pub(super) fn send_event(&self, event: PlaybackEvent) {
        if let Some(sender) = self.subscriber() {
            let _ = sender.send(event);
        }
    }

    pub(super) fn subscriber(&self) -> Option<mpsc::UnboundedSender<PlaybackEvent>> {
        self.core.lock().unwrap().subscriber.clone()
    }
}

/// The login identity a session record belongs to; re-checked after every
/// controller start (M8-R24).
pub(super) struct SessionOwner {
    pub(super) account: String,
    pub(super) login_session: String,
    pub(super) login_epoch: u64,
}

pub(super) struct WindowSlot {
    pub(super) record: Arc<SessionRecord>,
    pub(super) generation: u64,
}

/// Per-window open serialization (M8-R24) with a waiter count so the entry can
/// be dropped once the window is closed and nobody waits (M8A-45).
pub(super) struct OpenGate {
    pub(super) lock: Arc<tokio::sync::Semaphore>,
    pub(super) waiters: usize,
}

pub(super) struct OpenGateGuard<'a> {
    pub(super) service: &'a PlaybackService,
    pub(super) window: String,
    // The owned permit keeps the semaphore alive independently of the map.
    pub(super) _permit: tokio::sync::OwnedSemaphorePermit,
}

impl Drop for OpenGateGuard<'_> {
    fn drop(&mut self) {
        let mut gates = self.service.open_gates.lock().unwrap();
        let prune = if let Some(gate) = gates.get_mut(&self.window) {
            gate.waiters -= 1;
            gate.waiters == 0
        } else {
            false
        };
        if prune
            && !self
                .service
                .windows
                .lock()
                .unwrap()
                .contains_key(&self.window)
        {
            gates.remove(&self.window);
        }
    }
}

impl PlaybackService {
    /// Serializes opens of one window; the guard prunes the entry when the
    /// last opener leaves a closed window (M8A-45).
    pub(super) async fn enter_open_gate(&self, window: &str) -> OpenGateGuard<'_> {
        let lock = {
            let mut gates = self.open_gates.lock().unwrap();
            let gate = gates.entry(window.to_owned()).or_insert_with(|| OpenGate {
                lock: Arc::new(tokio::sync::Semaphore::new(1)),
                waiters: 0,
            });
            gate.waiters += 1;
            Arc::clone(&gate.lock)
        };
        let _permit = lock.acquire_owned().await.expect("open gate never closed");
        OpenGateGuard {
            service: self,
            window: window.to_owned(),
            _permit,
        }
    }

    pub fn open_gate_count(&self) -> usize {
        self.open_gates.lock().unwrap().len()
    }

    pub(super) fn prune_open_gate(&self, window: &str) {
        let mut gates = self.open_gates.lock().unwrap();
        if gates.get(window).is_some_and(|gate| gate.waiters == 0) {
            gates.remove(window);
        }
    }

    /// Undo a failed open (M8A-43). `restore` is only true for a plain failure
    /// (no close claim, login unchanged) while the displaced record is still
    /// unreleased; otherwise the displaced session is claimed and released so
    /// no zombie session of the old account survives.
    pub(super) async fn rollback_open(
        &self,
        window: &str,
        ours: &Arc<SessionRecord>,
        replaced: Option<WindowSlot>,
        restore: bool,
    ) {
        let mut handoff = None;
        {
            let mut windows = self.windows.lock().unwrap();
            if windows
                .get(window)
                .is_some_and(|slot| Arc::ptr_eq(&slot.record, ours))
            {
                windows.remove(window);
            }
            if let Some(slot) = replaced {
                let keep = restore && !slot.record.released.load(Ordering::Acquire);
                if keep {
                    windows.insert(window.to_owned(), slot);
                } else {
                    handoff = Some(slot.record);
                }
            }
        }
        if let Some(record) = handoff {
            self.claim_and_release(&record).await;
        }
    }

    /// True while the window holds a session; close paths remove the slot
    /// synchronously before awaiting, letting tests observe the claim.
    pub fn has_window(&self, window: &str) -> bool {
        self.windows.lock().unwrap().contains_key(window)
    }

    pub(super) fn slot(&self, window: &str) -> Option<Arc<SessionRecord>> {
        self.windows
            .lock()
            .unwrap()
            .get(window)
            .map(|slot| Arc::clone(&slot.record))
    }

    /// True when the caller's login session still controls the account that
    /// owns this playback session (M8A-16/M8A-17).
    pub(super) fn owns(record: &SessionRecord, account: &str) -> bool {
        record.account == account
    }

    /// Fence that must still hold after every controller start (M8-R24): the
    /// record was not claimed by a close path and the login session is the one
    /// captured at open.
    pub(super) fn still_owned(&self, record: &SessionRecord) -> Result<(), DomainErrorKind> {
        if record.is_released() {
            return Err(DomainErrorKind::Closed);
        }
        self.session
            .with_committed_account(
                &record.login_session,
                Some(record.login_epoch),
                |_, account| {
                    (account == &record.account)
                        .then_some(())
                        .ok_or(mypikpak_domain::error::DomainError::SessionChanged)
                },
            )
            .map_err(|_| DomainErrorKind::Changed)
    }

    /// M8-R24 close protocol: claim `released` outside the command lock so an
    /// in-flight starter observes it, then serialize the actual controller
    /// release against the starter's critical section. The side holding
    /// `controller_live` at that point releases exactly once.
    pub(super) async fn claim_and_release(&self, record: &Arc<SessionRecord>) {
        if record.released.swap(true, Ordering::AcqRel) {
            return;
        }
        let _command = record.command_lock.lock().await;
        self.release_controller_locked(record).await;
    }

    /// Caller holds `record.command_lock` and has set `released`.
    pub(super) async fn release_controller_locked(&self, record: &Arc<SessionRecord>) {
        let key = record.key();
        let entry = record.current_entry();
        let (position_ms, duration_ms) = record.position_and_duration();
        let _ = self.history.record_progress(
            &key,
            &entry,
            position_ms,
            duration_ms,
            mypikpak_domain::playback::ProgressReason::Close,
        );
        self.history.end_session(&key);
        if record.controller_live.swap(false, Ordering::AcqRel) {
            let _ = self.controller.release_once(&key).await;
        }
    }

    /// Viewer window closed: deterministic close without the caller's key.
    pub async fn close_window(&self, window: &str) {
        let record = self
            .windows
            .lock()
            .unwrap()
            .remove(window)
            .map(|slot| slot.record);
        if let Some(record) = record {
            self.claim_and_release(&record).await;
        }
        self.prune_open_gate(window);
    }

    /// Composition-root hook for account switch and logout (M8A-14): every
    /// session of the account is closed exactly once, deterministically.
    pub async fn close_account(&self, account: &str) {
        let victims = {
            let mut windows = self.windows.lock().unwrap();
            let labels: Vec<String> = windows
                .iter()
                .filter(|(_, slot)| slot.record.account == account)
                .map(|(label, _)| label.clone())
                .collect();
            labels
                .into_iter()
                .filter_map(|label| windows.remove(&label))
                .map(|slot| slot.record)
                .collect::<Vec<_>>()
        };
        for record in victims {
            self.claim_and_release(&record).await;
        }
        self.prune_open_gates();
    }

    /// Closes every active viewer session not owned by `active_login_session`
    /// and returns the closed viewer window labels (M8-R40).
    pub async fn retain_login_session(&self, active_login_session: Option<&str>) -> Vec<String> {
        let victims = {
            let mut windows = self.windows.lock().unwrap();
            let labels: Vec<String> = windows
                .iter()
                .filter(|(_, slot)| {
                    Some(slot.record.login_session.as_str()) != active_login_session
                })
                .map(|(label, _)| label.clone())
                .collect();
            labels
                .into_iter()
                .filter_map(|label| windows.remove(&label).map(|slot| (label, slot.record)))
                .collect::<Vec<_>>()
        };
        let mut closed_labels = Vec::with_capacity(victims.len());
        for (label, record) in victims {
            closed_labels.push(label);
            self.claim_and_release(&record).await;
        }
        self.prune_open_gates();
        closed_labels
    }

    pub fn active_window_count(&self) -> usize {
        self.windows.lock().unwrap().len()
    }

    fn prune_open_gates(&self) {
        let mut gates = self.open_gates.lock().unwrap();
        let windows = self.windows.lock().unwrap();
        gates.retain(|window, gate| gate.waiters > 0 || windows.contains_key(window));
    }
}

pub(super) enum DomainErrorKind {
    /// A close path claimed the record mid-await.
    Closed,
    /// The login session changed mid-await.
    Changed,
}
