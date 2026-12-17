use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, atomic::AtomicU64},
};

use mypikpak_domain::{drive::EntryId, error::DomainError, playback::SessionKey};

use super::clear::TokenRecord;
use super::report_throttle::ReportThrottle;
use crate::playback::ports::{PlayHistoryRemote, PlaybackClock, SubtitleChoiceStore};
use crate::session::SessionService;
use crate::share::TokenSource;

/// HS-03 resume cache: account -> entry -> (play_seconds, play_duration, updated_at_ms).
type AccountPlayCache = HashMap<String, HashMap<String, (u64, u64, i64)>>;

pub(super) struct SessionState {
    pub(super) account: String,
    pub(super) stale: bool,
    pub(super) entry_id: String,
    pub(super) report_throttle: ReportThrottle,
    pub(super) trailing_scheduled: bool,
}

pub struct HistoryService {
    pub(super) remote: Option<Arc<dyn PlayHistoryRemote>>,
    pub(crate) clock: Arc<dyn PlaybackClock>,
    pub(super) token_source: TokenSource,
    pub(super) session: Arc<SessionService>,
    pub(super) sessions: Mutex<HashMap<SessionKey, SessionState>>,
    pub(super) play_cache: Mutex<AccountPlayCache>,
    pub(super) tokens: Mutex<VecDeque<TokenRecord>>,
    /// AUD-R02 / TOP-PR-4: history-change barrier. Mutations bump it and drop the account
    /// cache inside one `play_cache` lock step; read-derived commits re-check it under the
    /// same lock, so a pre-mutation read can never land after the invalidation.
    pub(super) clear_epoch: AtomicU64,
    pub(super) subtitle_choice_store: Option<Arc<dyn SubtitleChoiceStore>>,
    pub(super) tasks: crate::shared::tasks::TaskRegistry,
}

impl HistoryService {
    pub fn new(
        clock: Arc<dyn PlaybackClock>,
        token_source: TokenSource,
        session: Arc<SessionService>,
    ) -> Self {
        Self {
            remote: None,
            clock,
            token_source,
            session,
            sessions: Mutex::new(HashMap::new()),
            play_cache: Mutex::new(HashMap::new()),
            tokens: Mutex::new(VecDeque::new()),
            clear_epoch: AtomicU64::new(0),
            subtitle_choice_store: None,
            tasks: crate::shared::tasks::TaskRegistry::default(),
        }
    }

    /// Shares a host-wide task registry so exit teardown stops this service's
    /// background tasks with the rest of the app.
    pub fn with_tasks(mut self, tasks: crate::shared::tasks::TaskRegistry) -> Self {
        self.tasks = tasks;
        self
    }

    /// §10.9: remembered subtitle choices are purged by the history-clear path.
    pub fn with_subtitle_choice_store(
        mut self,
        store: Option<Arc<dyn SubtitleChoiceStore>>,
    ) -> Self {
        self.subtitle_choice_store = store;
        self
    }

    pub fn with_remote(mut self, remote: Arc<dyn PlayHistoryRemote>) -> Self {
        self.remote = Some(remote);
        self
    }

    pub fn with_remote_opt(mut self, remote: Option<Arc<dyn PlayHistoryRemote>>) -> Self {
        self.remote = remote;
        self
    }

    /// Narrow read accessor over the HS-03 server resume cache. Mirrors the
    /// cached seconds into milliseconds and keeps the server `updated_time`
    /// for "latest resumable" selection.
    pub fn progress_snapshot(
        &self,
        account: &str,
        entry_ids: &[EntryId],
    ) -> HashMap<EntryId, (u64, u64, i64)> {
        let cache = crate::shared::sync::lock(&self.play_cache);
        let Some(entries) = cache.get(account) else {
            return HashMap::new();
        };
        entry_ids
            .iter()
            .filter_map(|id| {
                entries
                    .get(&id.0)
                    .map(|&(position_s, duration_s, updated_at)| {
                        (
                            id.clone(),
                            (
                                position_s.saturating_mul(1_000),
                                duration_s.saturating_mul(1_000),
                                updated_at,
                            ),
                        )
                    })
            })
            .collect()
    }

    /// Resolves the login session to its committed account and epoch so server
    /// requests can reject stale results after an await.
    pub(super) fn fence(&self, expected_session_id: &str) -> Result<(String, u64), DomainError> {
        crate::playback::session::committed_account(&self.session, expected_session_id)
    }

    pub(super) fn refence(&self, expected_session_id: &str, epoch: u64) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))
    }

    /// Registers the playback session used to throttle server progress reports.
    pub fn begin_session(
        &self,
        key: SessionKey,
        account: &str,
        entry_id: &str,
    ) -> Result<(), DomainError> {
        if account.trim().is_empty()
            || key.playback_id.0.trim().is_empty()
            || key.window_label.0.trim().is_empty()
            || entry_id.trim().is_empty()
        {
            return Err(DomainError::InvalidInput);
        }
        crate::shared::sync::lock(&self.sessions).insert(
            key,
            SessionState {
                account: account.to_owned(),
                stale: false,
                entry_id: entry_id.to_owned(),
                report_throttle: ReportThrottle::default(),
                trailing_scheduled: false,
            },
        );
        Ok(())
    }

    pub fn end_session(&self, key: &SessionKey) {
        crate::shared::sync::lock(&self.sessions).remove(key);
    }
}
