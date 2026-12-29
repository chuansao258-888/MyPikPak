use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use mypikpak_domain::{
    error::DomainError,
    playback::{
        HistoryClearScope, HistoryClearToken, MediaCategory, ProgressReason, ServerPlayEvent,
        ServerPlayPage, SessionKey,
    },
};

use super::record::HistoryService;
use super::report_throttle::PlayProgress;

use crate::limits::{
    HISTORY_DELETE_EVENT_BATCH as DELETE_EVENT_BATCH, HISTORY_MAX_LIST_PAGES as MAX_LIST_PAGES,
};

/// Resets the trailing-report flag when the spawned trailing task is cancelled
/// or dropped during its delay, so the next progress tick can schedule again.
struct HistoryTrailingGuard {
    history: Arc<HistoryService>,
    key: SessionKey,
    armed: bool,
}

impl HistoryTrailingGuard {
    fn new(history: Arc<HistoryService>, key: SessionKey) -> Self {
        Self {
            history,
            key,
            armed: true,
        }
    }

    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for HistoryTrailingGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut sessions = crate::shared::sync::lock(&self.history.sessions);
        if let Some(state) = sessions.get_mut(&self.key) {
            state.trailing_scheduled = false;
        }
    }
}

impl HistoryService {
    pub fn has_remote(&self) -> bool {
        self.remote.is_some()
    }

    /// TOP-PR-4: monotonic history-change barrier; delete and clear both advance it so
    /// in-flight first-page reads can detect that their snapshot write is already stale.
    /// AUD-R02: every read-derived cache commit re-checks this barrier inside the
    /// `play_cache` lock; every mutation bumps it and drops the account cache in that
    /// same locked step, so no await can open a window between the two.
    pub fn clear_epoch_value(&self) -> u64 {
        self.clear_epoch.load(std::sync::atomic::Ordering::Acquire)
    }

    fn mark_sessions_stale(&self, account: &str, matches_entry: impl Fn(&str) -> bool) {
        for state in crate::shared::sync::lock(&self.sessions).values_mut() {
            if state.account == account && matches_entry(&state.entry_id) {
                state.stale = true;
            }
        }
    }

    pub async fn list_server_page(
        &self,
        expected_session_id: &str,
        page_token: Option<&str>,
    ) -> Result<ServerPlayPage, DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        let clear_epoch = self.clear_epoch_value();
        let remote = self
            .remote
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let page = remote.list_play(page_token).await?;
        self.refence(expected_session_id, epoch)?;
        if page_token.is_none() {
            self.remember_page(&account, &page.events, clear_epoch);
        }
        Ok(page)
    }

    async fn all_server_events(
        &self,
        expected_session_id: &str,
    ) -> Result<(String, u64, Vec<ServerPlayEvent>), DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        let clear_epoch = self.clear_epoch_value();
        let remote = self
            .remote
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let mut token = None;
        let mut all = Vec::new();
        let mut seen = HashSet::new();
        let mut pages = 0;
        loop {
            self.refence(expected_session_id, epoch)?;
            if pages >= MAX_LIST_PAGES {
                return Err(DomainError::DrivePaginationLimit);
            }
            pages += 1;
            let page = remote.list_play(token.as_deref()).await?;
            self.refence(expected_session_id, epoch)?;
            if token.is_none() {
                self.remember_page(&account, &page.events, clear_epoch);
            }
            all.extend(page.events);
            token = page.next_page_token;
            if let Some(next) = token.as_ref()
                && !seen.insert(next.clone())
            {
                return Err(DomainError::DriveInvalidResponse);
            }
            if token.is_none() {
                break;
            }
        }
        self.refence(expected_session_id, epoch)?;
        Ok((account, epoch, all))
    }

    pub async fn issue_server_clear_token(
        &self,
        expected_session_id: &str,
        scope: HistoryClearScope,
    ) -> Result<(HistoryClearToken, u64), DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        let clear_epoch = self.clear_epoch_value();
        let remote = self
            .remote
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let mut token = None;
        let mut count = 0;
        let mut seen = HashSet::new();
        let mut pages = 0;
        loop {
            self.refence(expected_session_id, epoch)?;
            if pages >= MAX_LIST_PAGES {
                return Err(DomainError::DrivePaginationLimit);
            }
            pages += 1;
            let page = remote.list_play(token.as_deref()).await?;
            self.refence(expected_session_id, epoch)?;
            if token.is_none() {
                self.remember_page(&account, &page.events, clear_epoch);
            }
            count += page
                .events
                .iter()
                .filter(|event| match &scope {
                    HistoryClearScope::All => true,
                    HistoryClearScope::Entry(id) => event.file_id == id.0,
                })
                .count() as u64;
            token = page.next_page_token;
            if let Some(next) = token.as_ref()
                && !seen.insert(next.clone())
            {
                return Err(DomainError::DriveInvalidResponse);
            }
            if token.is_none() {
                break;
            }
        }
        let raw = (self.token_source)().ok_or(DomainError::StorageFailed)?;
        self.refence(expected_session_id, epoch)?;
        let token = HistoryClearToken::new(raw);
        let mut tokens = crate::shared::sync::lock(&self.tokens);
        if tokens.len() >= super::clear::CLEAR_TOKEN_LIMIT {
            tokens.pop_front();
        }
        tokens.push_back(super::clear::TokenRecord {
            token: token.clone(),
            session_id: expected_session_id.to_owned(),
            account,
            scope,
        });
        Ok((token, count))
    }

    pub async fn clear_server(
        &self,
        expected_session_id: &str,
        scope: HistoryClearScope,
        token: &HistoryClearToken,
    ) -> Result<(u64, u64), DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        let matched = {
            let mut tokens = crate::shared::sync::lock(&self.tokens);
            let index = tokens
                .iter()
                .position(|record| record.token == *token)
                .ok_or(DomainError::ConfirmationInvalidated)?;
            let record = tokens
                .remove(index)
                .ok_or(DomainError::ConfirmationInvalidated)?;
            record.session_id == expected_session_id
                && record.account == account
                && record.scope == scope
        };
        if !matched {
            return Err(DomainError::ConfirmationInvalidated);
        }
        let remote = self
            .remote
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let (deleted, _) = match &scope {
            HistoryClearScope::All => {
                let (_, _, events) = self.all_server_events(expected_session_id).await?;
                remote.clear_play().await?;
                (events.len() as u64, ())
            }
            HistoryClearScope::Entry(id) => {
                let (_, _, events) = self.all_server_events(expected_session_id).await?;
                let ids = events
                    .iter()
                    .filter(|event| event.file_id == id.0)
                    .map(|event| event.event_id.clone())
                    .collect::<Vec<_>>();
                if !ids.is_empty() {
                    remote.delete_play(&ids).await?;
                }
                (ids.len() as u64, ())
            }
        };
        self.refence(expected_session_id, epoch)?;
        // AUD-R02: the barrier bump and the account cache drop happen as one step inside
        // the play_cache lock, so a page read that captured the old epoch can never land
        // its commit after this point.
        let new_epoch = {
            let mut cache = crate::shared::sync::lock(&self.play_cache);
            let new_epoch = self
                .clear_epoch
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
                + 1;
            cache.remove(&account);
            new_epoch
        };
        self.mark_sessions_stale(&account, |entry_id| match &scope {
            HistoryClearScope::All => true,
            HistoryClearScope::Entry(id) => id.0 == entry_id,
        });
        if let Some(store) = self.subtitle_choice_store.as_ref() {
            let store = Arc::clone(store);
            let account = account.clone();
            let clear_scope = scope.clone();
            let _ = crate::tasks::spawn_blocking(move || store.clear(&account, &clear_scope)).await;
        }
        Ok((deleted, new_epoch))
    }

    /// TOP-PR-3 (one file = one row, but the server may hold several TYPE_PLAY events per
    /// file): one `all_server_events` scan for the whole selection, then every event of the
    /// selected files is deleted in batches, so a file cannot reappear from an older event.
    pub async fn delete_server_entries(
        &self,
        expected_session_id: &str,
        entry_ids: &[String],
    ) -> Result<(u64, u64), DomainError> {
        if entry_ids.is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (account, epoch) = self.fence(expected_session_id)?;
        let remote = self
            .remote
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let (_, _, events) = self.all_server_events(expected_session_id).await?;
        let wanted = entry_ids.iter().map(String::as_str).collect::<HashSet<_>>();
        let ids = events
            .iter()
            .filter(|event| wanted.contains(event.file_id.as_str()))
            .map(|event| event.event_id.clone())
            .collect::<Vec<_>>();
        let mut outcome = Ok(());
        for batch in ids.chunks(DELETE_EVENT_BATCH) {
            outcome = remote.delete_play(batch).await;
            if outcome.is_ok() {
                outcome = self.refence(expected_session_id, epoch).map(|_| ());
            }
            if outcome.is_err() {
                break;
            }
        }
        // TOP-PR-5: batches already committed stay deleted, so the cache, live sessions and
        // the snapshot barrier move on before any error is returned. AUD-R02: the barrier
        // bump and the cache drop are one locked step, never split by an await.
        let new_epoch = {
            let mut cache = crate::shared::sync::lock(&self.play_cache);
            let new_epoch = self
                .clear_epoch
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
                + 1;
            cache.remove(&account);
            new_epoch
        };
        self.mark_sessions_stale(&account, |entry_id| wanted.contains(entry_id));
        outcome?;
        Ok((ids.len() as u64, new_epoch))
    }

    pub async fn delete_server_events(
        &self,
        expected_session_id: &str,
        ids: &[String],
    ) -> Result<(), DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        let remote = self
            .remote
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        remote.delete_play(ids).await?;
        self.refence(expected_session_id, epoch)?;
        // AUD-R02: same locked bump-and-drop as the other mutations, so an in-flight page
        // read cannot commit over the just-deleted events.
        {
            let mut cache = crate::shared::sync::lock(&self.play_cache);
            self.clear_epoch
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            cache.remove(&account);
        }
        Ok(())
    }

    pub async fn resume_position_ms(
        &self,
        expected_session_id: &str,
        entry_id: &str,
    ) -> Option<u64> {
        if mypikpak_domain::drive::EntryId(entry_id.to_owned()).is_shared() {
            return None;
        }
        let (account, epoch) = self.fence(expected_session_id).ok()?;
        let (cached, first_page_loaded) = {
            let cache = crate::shared::sync::lock(&self.play_cache);
            let account_cache = cache.get(&account);
            (
                account_cache.and_then(|events| events.get(entry_id).copied()),
                account_cache.is_some(),
            )
        };
        let progress = if let Some(progress) = cached {
            Some(progress)
        } else if first_page_loaded {
            None
        } else {
            let remote = self.remote.as_ref()?;
            let clear_epoch = self.clear_epoch_value();
            let page = tokio::time::timeout(
                Duration::from_millis(crate::limits::HISTORY_RESUME_TIMEOUT_MS),
                remote.list_play(None),
            )
            .await
            .ok()?
            .ok()?;
            self.refence(expected_session_id, epoch).ok()?;
            // AUD-R02: the resume-miss read is fenced like every other read, so a page
            // that resolves after a clear/delete cannot restore a stale resume point.
            self.remember_page(&account, &page.events, clear_epoch);
            crate::shared::sync::lock(&self.play_cache)
                .get(&account)
                .and_then(|events| events.get(entry_id).copied())
        }?;
        let (position, duration, _updated_at) = progress;
        if duration == 0
            || position == 0
            || position.saturating_mul(100) >= duration.saturating_mul(99)
        {
            return None;
        }
        Some(position.saturating_mul(1_000))
    }

    pub async fn report_server_progress(
        self: &std::sync::Arc<Self>,
        key: &SessionKey,
        category: MediaCategory,
        position_ms: u64,
        duration_ms: u64,
        reason: ProgressReason,
    ) {
        if category != MediaCategory::Video || position_ms == 0 || duration_ms == 0 {
            return;
        }
        let (pending, schedule_delay_ms) = {
            let mut sessions = crate::shared::sync::lock(&self.sessions);
            let Some(state) = sessions.get_mut(key) else {
                return;
            };
            if state.stale || mypikpak_domain::drive::EntryId(state.entry_id.clone()).is_shared() {
                return;
            }
            let now = self.clock.now_ms().max(0) as u64;
            let sample = PlayProgress {
                position_ms,
                duration_ms,
            };
            let report = if reason == ProgressReason::Tick {
                state.report_throttle.tick(now, category, sample)
            } else {
                state.trailing_scheduled = false;
                state.report_throttle.flush(now, category, sample)
            };
            let pending =
                report.map(|report| (state.account.clone(), state.entry_id.clone(), report));
            let delay =
                (report.is_none() && reason == ProgressReason::Tick && !state.trailing_scheduled)
                    .then(|| state.report_throttle.remaining_ms(now))
                    .flatten();
            if delay.is_some() {
                state.trailing_scheduled = true;
            }
            (pending, delay)
        };
        if let Some(delay_ms) = schedule_delay_ms {
            let history = std::sync::Arc::clone(self);
            let key = key.clone();
            let guard = HistoryTrailingGuard::new(std::sync::Arc::clone(self), key.clone());
            self.tasks.spawn(
                "playback.history-trailing",
                crate::shared::tasks::TaskScope::Global,
                async move {
                    let guard = guard;
                    crate::shared::retry::sleep_ms(delay_ms).await;
                    history.flush_pending_server_progress(&key).await;
                    guard.disarm();
                },
            );
        }
        let Some((account, file_id, report)) = pending else {
            return;
        };
        let Some(remote) = self.remote.as_ref() else {
            return;
        };
        if remote
            .report_play(&file_id, report.duration_s, report.position_s)
            .await
            .is_ok()
        {
            let updated_at = self.clock.now_ms();
            crate::shared::sync::lock(&self.play_cache)
                .entry(account)
                .or_default()
                .insert(
                    file_id.to_owned(),
                    (report.position_s, report.duration_s, updated_at),
                );
        }
    }

    async fn flush_pending_server_progress(&self, key: &SessionKey) {
        let pending = {
            let mut sessions = crate::shared::sync::lock(&self.sessions);
            let Some(state) = sessions.get_mut(key) else {
                return;
            };
            state.trailing_scheduled = false;
            if state.stale {
                return;
            }
            let now = self.clock.now_ms().max(0) as u64;
            state
                .report_throttle
                .due(now)
                .map(|report| (state.account.clone(), state.entry_id.clone(), report))
        };
        let Some((account, file_id, report)) = pending else {
            return;
        };
        let Some(remote) = self.remote.as_ref() else {
            return;
        };
        if remote
            .report_play(&file_id, report.duration_s, report.position_s)
            .await
            .is_ok()
        {
            let updated_at = self.clock.now_ms();
            crate::shared::sync::lock(&self.play_cache)
                .entry(account)
                .or_default()
                .insert(file_id, (report.position_s, report.duration_s, updated_at));
        }
    }

    /// AUD-R09: one row per file, keeping the newest valid `updated_time`; equal times keep
    /// the earlier row, unparseable times rank lowest, and unavailable or entry-less events
    /// are never cached. AUD-R02: the commit is fenced — `expected_epoch` is captured before
    /// the read and re-checked inside the play_cache lock, so a page that resolves after a
    /// clear/delete (which bumps the barrier and drops the cache in that same locked step)
    /// can never restore stale resume data.
    fn remember_page(&self, account: &str, events: &[ServerPlayEvent], expected_epoch: u64) {
        let mut progress = HashMap::new();
        for event in events {
            if let Some(entry) = &event.entry
                && !event.unavailable
            {
                let updated_at =
                    mypikpak_domain::time::parse_rfc3339_utc_ms(Some(&event.updated_time))
                        .unwrap_or(i64::MIN);
                progress
                    .entry(entry.entry_id.0.clone())
                    .and_modify(|kept: &mut (u64, u64, i64)| {
                        if updated_at > kept.2 {
                            *kept = (event.play_seconds, event.play_duration, updated_at);
                        }
                    })
                    .or_insert((event.play_seconds, event.play_duration, updated_at));
            }
        }
        let mut cache = crate::shared::sync::lock(&self.play_cache);
        if self.clear_epoch.load(std::sync::atomic::Ordering::Acquire) != expected_epoch {
            return;
        }
        cache.insert(account.to_owned(), progress);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::CapabilityService;
    use crate::playback::ports::PlaybackClock;
    use crate::session::{SessionService, test_support::StubCredentialStore};
    use crate::share::TokenSource;
    use crate::shared::tasks::test_support::cancel_pending_task;

    struct FixedClock(i64);

    impl PlaybackClock for FixedClock {
        fn now_ms(&self) -> i64 {
            self.0
        }
    }

    #[tokio::test]
    async fn history_trailing_flag_reset_on_cancel() {
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../../specs/providers/pikpak/catalog.json"),
                &[],
            )
            .expect("catalog"),
        );
        let session = Arc::new(SessionService::new(
            "history-trailing-test".into(),
            capability,
            None,
            Arc::new(StubCredentialStore::default()),
        ));
        let clock: Arc<dyn PlaybackClock> = Arc::new(FixedClock(1_000));
        let token_source: TokenSource = Arc::new(|| Some("token".into()));
        let history = Arc::new(HistoryService::new(clock, token_source, session));
        let key = SessionKey {
            playback_id: mypikpak_domain::playback::PlaybackId("p".into()),
            window_label: mypikpak_domain::playback::WindowLabel("viewer-1".into()),
            generation: 0,
        };
        history
            .begin_session(key.clone(), "acc-trailing", "entry-1")
            .expect("session begins");
        {
            let mut sessions = crate::shared::sync::lock(&history.sessions);
            sessions
                .get_mut(&key)
                .expect("session state")
                .trailing_scheduled = true;
        }
        let guard = HistoryTrailingGuard::new(Arc::clone(&history), key.clone());
        cancel_pending_task("history-trailing", guard).await;
        let sessions = crate::shared::sync::lock(&history.sessions);
        assert!(
            !sessions
                .get(&key)
                .expect("session state")
                .trailing_scheduled,
            "cancelled history trailing task resets trailing_scheduled"
        );
    }

    #[tokio::test]
    async fn lc116_nothing_of_a_share_reaches_the_history() {
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../../specs/providers/pikpak/catalog.json"),
                &[],
            )
            .expect("catalog"),
        );
        let session = Arc::new(SessionService::new(
            "shared-history-test".into(),
            capability,
            None,
            Arc::new(StubCredentialStore::default()),
        ));
        let clock: Arc<dyn PlaybackClock> = Arc::new(FixedClock(1_000));
        let token_source: TokenSource = Arc::new(|| Some("token".into()));
        let history = Arc::new(HistoryService::new(clock, token_source, session));
        let shared = mypikpak_domain::share::SharedRef::new("h1", "file-1")
            .expect("shared ref")
            .entry_id();
        let key = SessionKey {
            playback_id: mypikpak_domain::playback::PlaybackId("p-shared".into()),
            window_label: mypikpak_domain::playback::WindowLabel("viewer-1".into()),
            generation: 0,
        };
        history
            .begin_session(key.clone(), "acct", &shared.0)
            .expect("begin_session ignores shared entries");
        assert!(crate::shared::sync::lock(&history.sessions).is_empty());
        history
            .report_server_progress(
                &key,
                MediaCategory::Video,
                15_000,
                60_000,
                ProgressReason::Pause,
            )
            .await;
        assert!(crate::shared::sync::lock(&history.play_cache).is_empty());
        assert_eq!(
            history.resume_position_ms("any-session", &shared.0).await,
            None
        );
    }
}
