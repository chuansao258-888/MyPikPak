use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use mypikpak_domain::{
    error::DomainError,
    playback::{
        FilmQueue, MediaEntryRef, MediaVariant, PlaybackEvent, PlaybackId, PlaybackPhase,
        PlaybackRate, PlaybackState, ServerSubtitleMatch, SessionKey, StreamGrant, WindowLabel,
    },
};

use crate::session::SessionService;
use tokio::{
    sync::Mutex as AsyncMutex,
    sync::{Notify, mpsc},
};

use super::{
    PlaybackService,
    neighbor_prefetch::DriverState,
    ports::{SUBTITLE_GRANT_LIMIT, SubtitleSource, SubtitleStart},
    retire::RetireSlot,
    subtitle_auto::{SubtitleCandidate, SubtitleTextCache},
};

pub(super) fn committed_account(
    session: &SessionService,
    expected_session_id: &str,
) -> Result<(String, u64), DomainError> {
    if expected_session_id.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    session.with_committed_account(expected_session_id, None, |epoch, account| {
        Ok((account.clone(), epoch))
    })
}

pub(super) struct SessionCore {
    pub(super) generation: u64,
    pub(super) film: FilmQueue,
    pub(super) state: PlaybackState,
    pub(super) variants: Vec<MediaVariant>,
    pub(super) cached_grant: Option<StreamGrant>,
    /// PLN-1: the stream grant last handed to the media controller, used once
    /// as the fallback when a `Failed(NetworkFailed)` reconnect cannot fetch a
    /// fresh link.
    pub(super) active_grant: Option<StreamGrant>,
    /// LC-76 e: the place of the failure that used up the one automatic
    /// reconnect. `None` again once playback has really moved on from there: a
    /// frame out of the cache also reports `Playing`.
    pub(super) reconnect_spent_at_ms: Option<u64>,
    pub(super) siblings_loaded: bool,
    pub(super) resume_from_ms: Option<u64>,
    pub(super) last_tick_emit_ms: Option<i64>,
    pub(super) observer_position_ms: Option<i64>,
    pub(super) observer_buffering: bool,
    pub(super) subtitle_grants: VecDeque<SubtitleSource>,
    pub(super) ai_subtitle_grant: Option<String>,
    /// Newest AI lines of this video, filled in the background (SAI-R7).
    pub(super) ai_subtitle_text: Option<String>,
    /// Latest server match list of the current generation, by match id.
    pub(super) server_subtitles: Vec<(String, ServerSubtitleMatch)>,
    pub(super) subscriber: Option<mpsc::UnboundedSender<PlaybackEvent>>,
    pub(super) pending_key: Option<SessionKey>,
    pub(super) pending_events: Vec<PlaybackEvent>,
    pub(super) subtitle_origin: SubtitleOrigin,
    pub(super) subtitle_selection_gen: u64,
    pub(super) subtitle_auto_rank: Option<u8>,
    /// Same-folder and embedded candidates gathered for the menu (VWR-B19).
    pub(super) subtitle_candidates: Vec<SubtitleCandidate>,
    /// Monotonic counter issued before reading folder subtitle candidates so an
    /// older reader never writes over a newer list (LC-144).
    pub(super) subtitle_candidates_gen: u64,
    pub(super) subtitle_candidates_applied: u64,
    /// Non-fatal per-candidate menu notices, e.g. an oversized cloud file.
    pub(super) subtitle_candidate_notices: HashMap<String, String>,
    /// The candidate key the session currently renders (VWR-B19 state).
    pub(super) subtitle_selected_candidate: Option<String>,
    /// Embedded track carried across a prev/next switch (step 2).
    pub(super) switched_subtitle: Option<String>,
}

impl SessionCore {
    /// Uses up the one automatic reconnect of a failure episode (M8-R60).
    pub(super) fn take_automatic_reconnect(&mut self) -> bool {
        let failed_at_ms = self.state.position_ms;
        self.reconnect_spent_at_ms.replace(failed_at_ms).is_none()
    }

    pub(super) fn note_played_to(&mut self, position_ms: u64) {
        if self.reconnect_spent_at_ms.is_some_and(|failed_at_ms| {
            position_ms >= failed_at_ms.saturating_add(crate::limits::PLAYBACK_RECOVERED_AFTER_MS)
        }) {
            self.reconnect_spent_at_ms = None;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SubtitleOrigin {
    Auto,
    User,
    Remembered,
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
    pub(super) picker_active: AtomicBool,
    /// Notified when background sibling loading completes for this session.
    pub(super) siblings_notify: Arc<Notify>,
    /// Serializes commands of this session; held across awaits (M8-R19).
    pub(super) command_lock: AsyncMutex<()>,
    /// Synchronous field guard; never held across an await.
    pub(super) core: Mutex<SessionCore>,
    pub(super) prefetch: Mutex<DriverState>,
    pub(super) retire: Mutex<Option<RetireSlot>>,
    pub(super) subtitle_auto_task: Mutex<Option<(u64, tokio::task::AbortHandle)>>,
    pub(super) subtitle_text_cache: Mutex<SubtitleTextCache>,
    pub(super) subtitle_text_fetched: Mutex<HashSet<String>>,
    pub(super) subtitle_fetch_lock: AsyncMutex<()>,
}

impl SessionRecord {
    pub(super) fn key(&self) -> SessionKey {
        let core = crate::shared::sync::lock(&self.core);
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

    /// Runs `f` with the current key and entry when this record is unreleased
    /// and owned by `account`.
    pub(super) fn with_open_entry<T>(
        &self,
        account: &str,
        f: impl FnOnce(SessionKey, &MediaEntryRef) -> Option<T>,
    ) -> Option<T> {
        if self.is_released() || self.account != account {
            return None;
        }
        let core = crate::shared::sync::lock(&self.core);
        let entry = core.film.items.get(core.film.index as usize)?;
        f(self.key_with(core.generation), entry)
    }

    pub(super) fn current_entry(&self) -> MediaEntryRef {
        let core = crate::shared::sync::lock(&self.core);
        core.film.items[core.film.index as usize].clone()
    }

    pub(super) fn position_and_duration(&self) -> (u64, u64) {
        let core = crate::shared::sync::lock(&self.core);
        (core.state.position_ms, core.state.duration_ms)
    }

    pub(super) fn set_phase(&self, phase: PlaybackPhase) {
        crate::shared::sync::lock(&self.core).state.phase = phase;
    }

    pub(super) fn set_pending_key(&self, key: SessionKey) {
        crate::shared::sync::lock(&self.core).pending_key = Some(key);
    }

    pub(super) fn take_pending_events(&self) -> Vec<PlaybackEvent> {
        let mut core = crate::shared::sync::lock(&self.core);
        core.pending_key = None;
        std::mem::take(&mut core.pending_events)
    }

    pub(super) fn apply_reconnect_locked(core: &mut SessionCore, generation: u64) {
        core.generation = generation;
        let ai = core.ai_subtitle_grant.clone();
        core.subtitle_grants
            .retain(|grant| Some(&grant.grant_id) == ai.as_ref());
        core.server_subtitles.clear();
        core.last_tick_emit_ms = None;
        core.state.phase = PlaybackPhase::Playing;
    }

    pub(super) fn active_grant(&self) -> Option<StreamGrant> {
        crate::shared::sync::lock(&self.core).active_grant.clone()
    }

    pub(super) fn set_active_grant(&self, grant: StreamGrant) {
        crate::shared::sync::lock(&self.core).active_grant = Some(grant);
    }

    pub(super) fn restore_phase_if_buffering(&self, phase: PlaybackPhase) -> bool {
        let mut core = crate::shared::sync::lock(&self.core);
        if core.state.phase == PlaybackPhase::Buffering {
            core.state.phase = phase;
            true
        } else {
            false
        }
    }

    pub(super) fn current_phase(&self) -> PlaybackPhase {
        crate::shared::sync::lock(&self.core).state.phase
    }

    pub(super) fn current_state(&self) -> PlaybackState {
        crate::shared::sync::lock(&self.core).state.clone()
    }

    pub(super) fn current_variants(&self) -> Vec<MediaVariant> {
        crate::shared::sync::lock(&self.core).variants.clone()
    }

    /// A move of the user, not playback: it never gives the automatic
    /// reconnect back.
    pub(super) fn set_position(&self, position_ms: u64) {
        let mut core = crate::shared::sync::lock(&self.core);
        core.state.position_ms = position_ms;
        if core.reconnect_spent_at_ms.is_some() {
            core.reconnect_spent_at_ms = Some(position_ms);
        }
    }

    pub(super) fn set_rate(&self, rate: PlaybackRate) {
        crate::shared::sync::lock(&self.core).state.rate = rate;
    }

    pub(super) fn set_volume(&self, volume: u8, muted: bool) {
        let mut core = crate::shared::sync::lock(&self.core);
        core.state.volume = volume;
        core.state.muted = muted;
    }

    pub(super) fn set_variant(&self, variant_id: String) {
        crate::shared::sync::lock(&self.core).state.variant_id = Some(variant_id);
    }

    pub(super) fn set_audio_track(&self, track_id: Option<String>) {
        crate::shared::sync::lock(&self.core).state.audio_track = track_id;
    }

    pub(super) fn set_subtitle_track(&self, track_id: Option<String>) {
        crate::shared::sync::lock(&self.core).state.subtitle_track = track_id;
    }

    pub(super) fn register_subtitle_grant(&self, source: SubtitleSource) {
        let mut core = crate::shared::sync::lock(&self.core);
        core.subtitle_grants
            .retain(|grant| grant.grant_id != source.grant_id);
        if core.subtitle_grants.len() >= SUBTITLE_GRANT_LIMIT {
            let ai = core.ai_subtitle_grant.clone();
            if let Some(index) = core
                .subtitle_grants
                .iter()
                .position(|grant| Some(&grant.grant_id) != ai.as_ref())
            {
                core.subtitle_grants.remove(index);
            }
        }
        core.subtitle_grants.push_back(source);
    }

    pub(super) fn has_subtitle_grant(&self, grant_id: &str) -> bool {
        crate::shared::sync::lock(&self.core)
            .subtitle_grants
            .iter()
            .any(|g| g.grant_id == grant_id)
    }

    pub(super) fn subtitle_grant_count(&self) -> usize {
        crate::shared::sync::lock(&self.core).subtitle_grants.len()
    }

    pub(super) fn current_subtitle_start(&self) -> Option<SubtitleStart> {
        let core = crate::shared::sync::lock(&self.core);
        let id = core.state.subtitle_track.as_ref()?;
        if let Some(grant) = core.subtitle_grants.iter().find(|g| g.grant_id == *id) {
            Some(SubtitleStart::Local(grant.clone()))
        } else {
            Some(SubtitleStart::Embedded(id.clone()))
        }
    }

    pub(super) fn clear_subtitle_grants(&self) {
        let mut core = crate::shared::sync::lock(&self.core);
        core.subtitle_grants.clear();
        core.ai_subtitle_grant = None;
        core.ai_subtitle_text = None;
        core.server_subtitles.clear();
    }

    pub(super) fn set_server_subtitles(&self, matches: Vec<(String, ServerSubtitleMatch)>) {
        crate::shared::sync::lock(&self.core).server_subtitles = matches;
    }

    pub(super) fn server_subtitle(&self, match_id: &str) -> Option<ServerSubtitleMatch> {
        crate::shared::sync::lock(&self.core)
            .server_subtitles
            .iter()
            .find(|(id, _)| id == match_id)
            .map(|(_, found)| found.clone())
    }

    pub(super) fn current_film(&self) -> FilmQueue {
        crate::shared::sync::lock(&self.core).film.clone()
    }

    pub(super) fn cached_grant(&self) -> Option<StreamGrant> {
        crate::shared::sync::lock(&self.core).cached_grant.clone()
    }

    pub(super) fn clear_cached_grant(&self) {
        crate::shared::sync::lock(&self.core).cached_grant = None;
    }

    pub(super) fn mark_siblings_loaded(&self) {
        crate::shared::sync::lock(&self.core).siblings_loaded = true;
        self.siblings_notify.notify_waiters();
    }

    pub(super) fn is_siblings_loaded(&self) -> bool {
        crate::shared::sync::lock(&self.core).siblings_loaded
    }

    pub(super) fn resume_from_ms(&self) -> Option<u64> {
        crate::shared::sync::lock(&self.core).resume_from_ms
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_step_locked(
        core: &mut SessionCore,
        new_key: &SessionKey,
        film: FilmQueue,
        descriptor: &crate::playback::ports::MediaDescriptor,
        variant_id: Option<String>,
        cached_grant: Option<StreamGrant>,
        active_grant: Option<StreamGrant>,
        resume_from_ms: Option<u64>,
    ) {
        let rate = core.state.rate;
        let volume = core.state.volume;
        let muted = core.state.muted;
        core.switched_subtitle = core
            .subtitle_selected_candidate
            .as_ref()
            .filter(|selected| selected.starts_with("cloud:"))
            .cloned()
            .or_else(|| {
                let selected = core.state.subtitle_track.as_deref()?;
                super::subtitle_auto::embedded_candidates(&core.state.tracks)
                    .iter()
                    .find(|candidate| candidate.key == selected)
                    .and_then(super::subtitle_auto::embedded_remember_key)
                    .map(|key| format!("embedded:{key}"))
            });
        core.generation = new_key.generation;
        core.subtitle_selection_gen = core.subtitle_selection_gen.wrapping_add(1);
        core.subtitle_origin = SubtitleOrigin::Auto;
        core.subtitle_auto_rank = None;
        core.subtitle_candidates.clear();
        core.subtitle_candidates_applied = core.subtitle_candidates_gen;
        core.subtitle_selected_candidate = None;
        core.film = film;
        core.variants = descriptor.variants.clone();
        core.cached_grant = cached_grant;
        core.active_grant = active_grant;
        core.reconnect_spent_at_ms = None;
        core.resume_from_ms = resume_from_ms;
        core.last_tick_emit_ms = None;
        core.observer_position_ms = None;
        core.observer_buffering = false;
        core.subtitle_grants.clear();
        core.ai_subtitle_grant = None;
        core.ai_subtitle_text = None;
        core.server_subtitles.clear();
        core.state = PlaybackState {
            phase: PlaybackPhase::Playing,
            position_ms: resume_from_ms.unwrap_or(0),
            duration_ms: descriptor.duration_ms,
            variant_id,
            rate,
            volume,
            muted,
            audio_track: None,
            subtitle_track: None,
            tracks: Vec::new(),
        };
    }

    pub(super) fn set_subscriber(&self, sender: mpsc::UnboundedSender<PlaybackEvent>) {
        crate::shared::sync::lock(&self.core).subscriber = Some(sender);
    }

    pub(super) fn send_event(&self, event: PlaybackEvent) {
        if let Some(sender) = self.subscriber() {
            let _ = sender.send(event);
        }
    }

    pub(super) fn subscriber(&self) -> Option<mpsc::UnboundedSender<PlaybackEvent>> {
        crate::shared::sync::lock(&self.core).subscriber.clone()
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
}

impl PlaybackService {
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
            let mut windows = crate::shared::sync::lock(&self.windows);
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
        crate::shared::sync::lock(&self.windows).contains_key(window)
    }

    /// Account that owns the window's live playback session, if any.
    pub fn window_account(&self, window: &str) -> Option<String> {
        let record = self.slot(window)?;
        (!record.is_released()).then(|| record.account.clone())
    }

    /// M8-R98b-2: the entry the window's live session is opening/playing.
    /// The host puts it on the reveal announcement so the workspace can
    /// clear the clicked row's spinner; `None` once no (or a released)
    /// session owns the window.
    pub fn window_entry_id(&self, window: &str) -> Option<String> {
        let record = self.slot(window)?;
        if record.is_released() {
            return None;
        }
        let core = crate::shared::sync::lock(&record.core);
        core.film
            .items
            .get(core.film.index as usize)
            .map(|item| item.entry_id.0.clone())
    }

    /// SAI-R7: find the open, unreleased session currently playing `(account, entry)`.
    /// Returns its current `SessionKey` and owning login session id.
    pub fn open_session_for(
        &self,
        account: &str,
        entry: &mypikpak_domain::playback::EntryId,
    ) -> Option<(SessionKey, String)> {
        let windows = crate::shared::sync::lock(&self.windows);
        windows.values().find_map(|slot| {
            let record = &slot.record;
            record.with_open_entry(account, |key, current| {
                (current.entry_id == *entry).then(|| (key, record.login_session.clone()))
            })
        })
    }

    pub(super) fn slot(&self, window: &str) -> Option<Arc<SessionRecord>> {
        crate::shared::sync::lock(&self.windows)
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
        if record.claim_release() {
            self.finish_claimed_release(record).await;
        }
    }

    async fn finish_claimed_release(&self, record: &Arc<SessionRecord>) {
        let _command = record.command_lock.lock().await;
        self.release_controller_locked(record).await;
        let key = record.key();
        let entry = record.current_entry();
        drop(_command);
        self.observer.closed(&key, &entry);
    }

    /// Caller holds `record.command_lock` and has set `released`.
    pub(super) async fn release_controller_locked(&self, record: &Arc<SessionRecord>) {
        record.abort_subtitle_auto();
        record.wait_for_retirement().await;
        let key = record.key();
        let entry = record.current_entry();
        let (position_ms, duration_ms) = record.position_and_duration();
        if self.history.has_remote() {
            self.history
                .report_server_progress(
                    &key,
                    entry.category,
                    position_ms,
                    duration_ms,
                    mypikpak_domain::playback::ProgressReason::Close,
                )
                .await;
        }
        self.history.end_session(&key);
        record.clear_subtitle_grants();
        record.clear_cached_grant();
        record.siblings_notify.notify_waiters();
        if record.controller_live.swap(false, Ordering::AcqRel) {
            let _ = self.controller.release_once(&key).await;
        }
    }

    /// Viewer window closed: deterministic close without the caller's key.
    pub async fn close_window(&self, window: &str) {
        let record = crate::shared::sync::lock(&self.windows)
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
            let mut windows = crate::shared::sync::lock(&self.windows);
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
        let claimed: Vec<_> = victims
            .into_iter()
            .filter(|record| record.claim_release())
            .collect();
        crate::shared::sync::lock(&self.descriptor_cache).clear_account(account);
        for record in claimed {
            self.finish_claimed_release(&record).await;
        }
        self.prune_open_gates();
    }

    /// Closes every active viewer session not owned by `active_login_session`
    /// and returns the closed viewer window labels (M8-R40).
    pub async fn retain_login_session(&self, active_login_session: Option<&str>) -> Vec<String> {
        let victims = {
            let mut windows = crate::shared::sync::lock(&self.windows);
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
        let claimed: Vec<_> = victims
            .into_iter()
            .filter(|(_, record)| record.claim_release())
            .collect();
        crate::shared::sync::lock(&self.descriptor_cache).clear();
        let mut closed_labels = Vec::with_capacity(claimed.len());
        for (label, record) in claimed {
            closed_labels.push(label);
            self.finish_claimed_release(&record).await;
        }
        self.prune_open_gates();
        closed_labels
    }

    pub fn active_window_count(&self) -> usize {
        crate::shared::sync::lock(&self.windows).len()
    }
}

pub(super) enum DomainErrorKind {
    /// A close path claimed the record mid-await.
    Closed,
    /// The login session changed mid-await.
    Changed,
}

impl DomainErrorKind {
    pub(super) fn into_error(self) -> mypikpak_domain::error::DomainError {
        match self {
            Self::Closed => mypikpak_domain::error::DomainError::StaleSession,
            Self::Changed => mypikpak_domain::error::DomainError::SessionChanged,
        }
    }
}
