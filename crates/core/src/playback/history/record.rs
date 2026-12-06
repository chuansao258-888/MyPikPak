use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, atomic::AtomicU64},
};

use mypikpak_domain::{
    error::DomainError,
    playback::{
        HistoryEntry, HistoryStatus, HistoryWriteVerdict, MediaCategory, MediaEntryRef,
        ProgressReason, SessionKey,
    },
};

use super::clear::TokenRecord;
use super::report_throttle::ReportThrottle;
use crate::playback::ports::{PlayHistoryRemote, PlayHistoryStore, PlaybackClock};
use crate::session::SessionService;
use crate::share::TokenSource;

pub const PROGRESS_FLUSH_MS: i64 = 5_000;
pub const POSITION_CHANGE_MIN_MS: u64 = 1_000;
pub const NEAR_END_MS: u64 = 10_000;

type AccountPlayCache = HashMap<String, HashMap<String, (u64, u64)>>;

pub(super) struct SessionState {
    pub(super) account: String,
    pub(super) epoch: u64,
    pub(super) stale: bool,
    pub(super) entry_id: String,
    last_position: Option<u64>,
    last_flush_ms: Option<i64>,
    pub(super) report_throttle: ReportThrottle,
    pub(super) trailing_scheduled: bool,
}

pub struct HistoryService {
    pub(super) store: Arc<dyn PlayHistoryStore>,
    pub(super) remote: Option<Arc<dyn PlayHistoryRemote>>,
    pub(super) clock: Arc<dyn PlaybackClock>,
    pub(super) token_source: TokenSource,
    pub(super) session: Arc<SessionService>,
    pub(super) sessions: Mutex<HashMap<SessionKey, SessionState>>,
    pub(super) play_cache: Mutex<AccountPlayCache>,
    pub(super) tokens: Mutex<VecDeque<TokenRecord>>,
    pub(super) clear_epoch: AtomicU64,
}

impl HistoryService {
    pub fn new(
        store: Arc<dyn PlayHistoryStore>,
        clock: Arc<dyn PlaybackClock>,
        token_source: TokenSource,
        session: Arc<SessionService>,
    ) -> Self {
        Self {
            store,
            remote: None,
            clock,
            token_source,
            session,
            sessions: Mutex::new(HashMap::new()),
            play_cache: Mutex::new(HashMap::new()),
            tokens: Mutex::new(VecDeque::new()),
            clear_epoch: AtomicU64::new(0),
        }
    }

    pub fn with_remote(mut self, remote: Arc<dyn PlayHistoryRemote>) -> Self {
        self.remote = Some(remote);
        self
    }

    pub fn with_remote_opt(mut self, remote: Option<Arc<dyn PlayHistoryRemote>>) -> Self {
        self.remote = remote;
        self
    }

    pub(crate) fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    /// Resolves the login session to its committed account; the epoch lets the
    /// caller re-fence after the store round trip (M8-R21).
    pub(super) fn fence(&self, expected_session_id: &str) -> Result<(String, u64), DomainError> {
        if expected_session_id.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        self.session
            .with_committed_account(expected_session_id, None, |epoch, account| {
                Ok((account.clone(), epoch))
            })
    }

    pub(super) fn refence(&self, expected_session_id: &str, epoch: u64) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))
    }

    /// Captures the history epoch for a freshly opened playback session (M8-R17).
    pub fn begin_session(
        &self,
        key: SessionKey,
        account: &str,
        entry_id: &str,
    ) -> Result<u64, DomainError> {
        if account.trim().is_empty()
            || key.playback_id.0.trim().is_empty()
            || key.window_label.0.trim().is_empty()
            || entry_id.trim().is_empty()
        {
            return Err(DomainError::InvalidInput);
        }
        let epoch = if self.remote.is_some() {
            0
        } else {
            self.store
                .epoch(account)
                .map_err(|_| DomainError::StorageFailed)?
        };
        self.sessions.lock().unwrap().insert(
            key,
            SessionState {
                account: account.to_owned(),
                epoch,
                stale: false,
                entry_id: entry_id.to_owned(),
                last_position: None,
                last_flush_ms: None,
                report_throttle: ReportThrottle::default(),
                trailing_scheduled: false,
            },
        );
        Ok(epoch)
    }

    pub fn end_session(&self, key: &SessionKey) {
        self.sessions.lock().unwrap().remove(key);
    }

    /// M8-R27: a successful open writes one row per entry, images included
    /// (position 0, duration 0, resumable); videos/audio keep the position the
    /// open resumed from. A video without a known duration has no representable
    /// resumable row under the 0005 CHECK, so only its write is skipped.
    pub fn record_open(
        &self,
        key: &SessionKey,
        entry: &MediaEntryRef,
        position_ms: u64,
        duration_ms: u64,
    ) -> Result<HistoryWriteVerdict, DomainError> {
        let now = self.clock.now_ms();
        let mut sessions = self.sessions.lock().unwrap();
        let Some(state) = sessions.get_mut(key) else {
            return Ok(HistoryWriteVerdict::StaleSession);
        };
        if state.stale {
            return Ok(HistoryWriteVerdict::StaleSession);
        }
        if entry.category == MediaCategory::Text {
            return Ok(HistoryWriteVerdict::Recorded);
        }
        let is_image = entry.category == MediaCategory::Image;
        if !is_image && duration_ms == 0 {
            return Ok(HistoryWriteVerdict::Recorded);
        }
        let stored = HistoryEntry {
            entry_id: entry.entry_id.clone(),
            entry_name: entry.entry_name.clone(),
            category: entry.category,
            position_ms: if is_image { 0 } else { position_ms },
            duration_ms: if is_image { 0 } else { duration_ms },
            status: HistoryStatus::Resumable,
            updated_at: now,
        };
        self.store
            .upsert(&state.account, &stored, state.epoch)
            .map_err(|_| DomainError::StorageFailed)
    }

    pub fn record_progress(
        &self,
        key: &SessionKey,
        entry: &MediaEntryRef,
        position_ms: u64,
        duration_ms: u64,
        reason: ProgressReason,
    ) -> Result<HistoryWriteVerdict, DomainError> {
        let now = self.clock.now_ms();
        let mut sessions = self.sessions.lock().unwrap();
        let Some(state) = sessions.get_mut(key) else {
            return Ok(HistoryWriteVerdict::StaleSession);
        };
        if state.stale {
            return Ok(HistoryWriteVerdict::StaleSession);
        }
        // M8-R22 as covered by M8-R27: images never record progress, and a
        // zero duration (unknown length) can never become a resumable row.
        if duration_ms == 0 || matches!(entry.category, MediaCategory::Image | MediaCategory::Text)
        {
            return Ok(HistoryWriteVerdict::StaleSession);
        }
        let changed = state
            .last_position
            .map(|last| position_ms.abs_diff(last) >= POSITION_CHANGE_MIN_MS)
            .unwrap_or(true);
        let immediate = !matches!(reason, ProgressReason::Tick);
        let due = state
            .last_flush_ms
            .map(|last| now.saturating_sub(last) >= PROGRESS_FLUSH_MS)
            .unwrap_or(true);
        if !immediate && (!due || !changed) {
            return Ok(HistoryWriteVerdict::Recorded);
        }
        // M8-R11: within one flush distance from the end counts as watched; store from zero.
        let stored_position = if duration_ms.saturating_sub(position_ms) <= NEAR_END_MS {
            0
        } else {
            position_ms
        };
        let stored = HistoryEntry {
            entry_id: entry.entry_id.clone(),
            entry_name: entry.entry_name.clone(),
            category: entry.category,
            position_ms: stored_position,
            duration_ms,
            status: HistoryStatus::Resumable,
            updated_at: now,
        };
        let verdict = self
            .store
            .upsert(&state.account, &stored, state.epoch)
            .map_err(|_| DomainError::StorageFailed)?;
        match verdict {
            HistoryWriteVerdict::Recorded => {
                state.last_position = Some(position_ms);
                state.last_flush_ms = Some(now);
            }
            HistoryWriteVerdict::StaleEpoch => state.stale = true,
            HistoryWriteVerdict::StaleSession => {}
        }
        Ok(verdict)
    }
}
