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

const MAX_LIST_PAGES: usize = 1_000;

impl HistoryService {
    pub fn has_remote(&self) -> bool {
        self.remote.is_some()
    }

    pub async fn list_server_page(
        &self,
        expected_session_id: &str,
        page_token: Option<&str>,
    ) -> Result<ServerPlayPage, DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        let remote = self
            .remote
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let page = remote.list_play(page_token).await?;
        self.refence(expected_session_id, epoch)?;
        if page_token.is_none() {
            self.remember_page(&account, &page.events);
        }
        Ok(page)
    }

    async fn all_server_events(
        &self,
        expected_session_id: &str,
    ) -> Result<(String, u64, Vec<ServerPlayEvent>), DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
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
                self.remember_page(&account, &page.events);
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
                self.remember_page(&account, &page.events);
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
        let mut tokens = self.tokens.lock().unwrap();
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
            let mut tokens = self.tokens.lock().unwrap();
            let index = tokens
                .iter()
                .position(|record| record.token == *token)
                .ok_or(DomainError::ConfirmationInvalidated)?;
            let record = tokens.remove(index).expect("position just found");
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
        self.play_cache.lock().unwrap().remove(&account);
        if let Some(store) = self.subtitle_choice_store.as_ref() {
            let store = Arc::clone(store);
            let account = account.clone();
            let clear_scope = scope.clone();
            let _ = tokio::task::spawn_blocking(move || store.clear(&account, &clear_scope)).await;
        }
        for state in self.sessions.lock().unwrap().values_mut() {
            if state.account == account && matches!(&scope, HistoryClearScope::All)
                || state.account == account
                    && matches!(&scope, HistoryClearScope::Entry(id) if id.0 == state.entry_id)
            {
                state.stale = true;
            }
        }
        let new_epoch = self
            .clear_epoch
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            + 1;
        Ok((deleted, new_epoch))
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
        self.play_cache.lock().unwrap().remove(&account);
        Ok(())
    }

    pub async fn resume_position_ms(
        &self,
        expected_session_id: &str,
        entry_id: &str,
    ) -> Option<u64> {
        let (account, epoch) = self.fence(expected_session_id).ok()?;
        let (cached, first_page_loaded) = {
            let cache = self.play_cache.lock().unwrap();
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
            let page = tokio::time::timeout(Duration::from_millis(1_500), remote.list_play(None))
                .await
                .ok()?
                .ok()?;
            self.refence(expected_session_id, epoch).ok()?;
            self.remember_page(&account, &page.events);
            self.play_cache
                .lock()
                .unwrap()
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
            let mut sessions = self.sessions.lock().unwrap();
            let Some(state) = sessions.get_mut(key) else {
                return;
            };
            if state.stale {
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
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                history.flush_pending_server_progress(&key).await;
            });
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
            let updated_at = self.now_ms();
            self.play_cache
                .lock()
                .unwrap()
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
            let mut sessions = self.sessions.lock().unwrap();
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
            let updated_at = self.now_ms();
            self.play_cache
                .lock()
                .unwrap()
                .entry(account)
                .or_default()
                .insert(file_id, (report.position_s, report.duration_s, updated_at));
        }
    }

    fn remember_page(&self, account: &str, events: &[ServerPlayEvent]) {
        let mut progress = HashMap::new();
        for event in events {
            if let Some(entry) = &event.entry
                && !event.unavailable
            {
                let updated_at =
                    mypikpak_domain::time::parse_rfc3339_utc_ms(Some(&event.updated_time))
                        .unwrap_or(i64::MIN);
                progress.insert(
                    entry.entry_id.0.clone(),
                    (event.play_seconds, event.play_duration, updated_at),
                );
            }
        }
        self.play_cache
            .lock()
            .unwrap()
            .insert(account.to_owned(), progress);
    }
}
