use std::{collections::HashSet, sync::Arc};

use mypikpak_domain::{
    error::DomainError,
    session::AccountScope,
    time::{format_rfc3339_utc_ms, parse_rfc3339_utc_ms},
};

use crate::search::{
    L3_MAX_RETRIES, L3_RETRY_DELAY_MS, L3_THROTTLE_MS, SearchService,
    fold::fold_name,
    ports::{IndexPatch, IndexedEntry, PatchOutcome, SearchIndexSource, SearchIndexStore},
};

const L2_MAX_ENTRIES_PER_ACCOUNT: usize = 10_000;

#[derive(Default)]
pub(in crate::search) struct L3AccountState {
    pub(in crate::search) last_attempt_ms: Option<i64>,
    pub(in crate::search) dirty: bool,
    pub(in crate::search) in_flight: bool,
    pub(in crate::search) trailing_scheduled: bool,
}

impl SearchService {
    /// Applies write-through or browse-diff patches to the active generation
    /// and buffers them into any in-flight build's patch log so activation
    /// never drops concurrent mutations (M7-R3, M7A-IR-18).
    pub fn apply_changes(&self, account: &AccountScope, patches: Vec<IndexPatch>) -> PatchOutcome {
        self.apply_changes_with_sync(account, patches, None)
            .unwrap_or_default()
    }

    pub(crate) fn apply_changes_with_sync(
        &self,
        account: &AccountScope,
        patches: Vec<IndexPatch>,
        new_sync_time: Option<&str>,
    ) -> Result<PatchOutcome, DomainError> {
        let _gate = self.mutation_gate.lock().unwrap();
        self.apply_changes_under_gate(account, patches, new_sync_time)
    }

    pub(in crate::search) fn apply_changes_under_gate(
        &self,
        account: &AccountScope,
        patches: Vec<IndexPatch>,
        new_sync_time: Option<&str>,
    ) -> Result<PatchOutcome, DomainError> {
        if !patches.is_empty() {
            self.invalidate_mutation(account);
        }
        let change = self.drive_change_for_patches(account, &patches);
        let has_active = self
            .store
            .as_ref()
            .and_then(|store| store.status(account).ok())
            .is_some_and(|status| status.active.is_some());
        // Push to the building patch log FIRST under `self.state` lock so
        // activation/late-replay cannot finish between the active write and
        // log registration (M7A-IR-18).
        {
            let mut state = self.state.lock().unwrap();
            if let Some(build) = state
                .building
                .as_ref()
                .filter(|build| &build.account == account)
            {
                build.patch_log.lock().unwrap().extend(patches.clone());
            }
            if !has_active {
                let l2 = state.l2_entries.entry(account.clone()).or_default();
                apply_l2_patches(l2, &patches);
            }
        }
        let outcome = if let Some(store) = self.store.as_ref() {
            store.apply_active_patches(account, &patches, new_sync_time)
        } else {
            Ok(PatchOutcome::default())
        };
        if !patches.is_empty() {
            self.invalidate_mutation(account);
        }
        let outcome = outcome?;
        if outcome.applied {
            self.invalidate_cache_bytes(account);
            if let Some(change) = change {
                self.publish_drive_change(change);
            }
        }
        Ok(outcome)
    }

    /// Triggered when the desktop workspace window gains focus (M7-R4):
    /// requests one L3 `list_changes_since` pass through the shared one-second
    /// throttle. No periodic timer or polling is installed.
    /// The host awaits this on its own async runtime (window events arrive on
    /// the UI thread, which has no Tokio reactor). Uses the session that is
    /// current now; does nothing while signed out.
    pub async fn on_app_focused(self: &Arc<Self>) {
        let Ok(projection) = self.session.restore_or_get_session().await else {
            return;
        };
        if let Some(snapshot) = projection.session {
            self.on_app_focused_for_session(&snapshot.session_id);
        }
    }

    pub fn on_app_focused_for_session(self: &Arc<Self>, expected_session_id: &str) {
        let Ok(account) = self.with_account(expected_session_id, |_, account| Ok(account.clone()))
        else {
            return;
        };
        let Some(store) = self.store.as_ref() else {
            return;
        };
        let Ok(status) = store.status(&account) else {
            return;
        };
        let Some(active) = status.active else {
            return;
        };
        if active.sync_time.is_none() {
            return;
        }
        self.trigger_l3_for_account(&account);
    }

    /// Forced scene sync uses the official ten-minute look-back and never
    /// advances the persisted watermark.
    pub fn force_l3_for_account(self: &Arc<Self>, account: &AccountScope) {
        let (Some(source), Some(store)) = (self.source.clone(), self.store.clone()) else {
            return;
        };
        let account = account.clone();
        let service = Arc::clone(self);
        tokio::spawn(async move {
            let Some((session_id, epoch)) = service.current_session_for(&account).await else {
                return;
            };
            let look_back = format_rfc3339_utc_ms(service.now_ms().saturating_sub(10 * 60 * 1_000));
            let _ = service
                .l3_sync_once(
                    &source,
                    &store,
                    (&session_id, epoch, &account),
                    &look_back,
                    false,
                )
                .await;
        });
    }

    pub fn force_l3_for_session(
        self: &Arc<Self>,
        expected_session_id: &str,
    ) -> Result<(), DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        self.force_l3_for_account(&account);
        Ok(())
    }

    /// Marks the account pending-dirty after a write operation and triggers L3
    /// incremental sync (subject to the 1 s throttle).
    pub fn mark_dirty_and_trigger_l3(self: &Arc<Self>, account: &AccountScope) {
        {
            let _gate = self.mutation_gate.lock().unwrap();
            self.invalidate_mutation(account);
        }
        {
            let mut state = self.state.lock().unwrap();
            let entry = state.l3.entry(account.clone()).or_default();
            entry.dirty = true;
        }
        self.trigger_l3_for_account(account);
    }

    /// Triggers L3 incremental sync for `account` if an active generation with
    /// a `sync_time` watermark exists, respecting the 1 s throttle and single
    /// in-flight + at-most-one trailing run per account (M7A-IR-13).
    pub fn trigger_l3_for_account(self: &Arc<Self>, account: &AccountScope) {
        let Some(source) = self.source.as_ref().cloned() else {
            return;
        };
        let Some(store) = self.store.as_ref().cloned() else {
            return;
        };
        let Ok(status) = store.status(account) else {
            return;
        };
        let Some(active) = status.active else {
            return;
        };
        if active.sync_time.is_none() {
            return;
        }

        let now = self.monotonic_ms();
        let mut trailing_delay_ms: Option<u32> = None;
        {
            let mut state = self.state.lock().unwrap();
            let l3 = state.l3.entry(account.clone()).or_default();
            if l3.in_flight {
                l3.dirty = true;
                return;
            }
            if let Some(last) = l3.last_attempt_ms {
                let elapsed = now.saturating_sub(last);
                if elapsed < L3_THROTTLE_MS {
                    l3.dirty = true;
                    if l3.trailing_scheduled {
                        return;
                    }
                    l3.trailing_scheduled = true;
                    trailing_delay_ms = Some((L3_THROTTLE_MS - elapsed) as u32);
                }
            }
            if trailing_delay_ms.is_none() {
                l3.dirty = false;
                l3.in_flight = true;
                l3.last_attempt_ms = Some(now);
            }
        }

        if let Some(delay_ms) = trailing_delay_ms {
            self.spawn_trailing_l3(source, store, account.clone(), delay_ms);
        } else {
            self.spawn_immediate_l3(source, store, account.clone());
        }
    }

    fn spawn_immediate_l3(
        self: &Arc<Self>,
        source: Arc<dyn SearchIndexSource>,
        store: Arc<dyn SearchIndexStore>,
        account: AccountScope,
    ) {
        let service = Arc::clone(self);
        tokio::spawn(async move {
            let mut should_follow_up = false;
            if let Some((session_id, epoch)) = service.current_session_for(&account).await
                && let Some(sync_time) = store
                    .status(&account)
                    .ok()
                    .and_then(|record| record.active)
                    .and_then(|active| active.sync_time)
            {
                should_follow_up = service
                    .run_l3_with_retries(&source, &store, &session_id, epoch, &account, &sync_time)
                    .await;
            }
            service.finish_l3_run(source, store, account, should_follow_up);
        });
    }

    fn spawn_trailing_l3(
        self: &Arc<Self>,
        source: Arc<dyn SearchIndexSource>,
        store: Arc<dyn SearchIndexStore>,
        account: AccountScope,
        delay_ms: u32,
    ) {
        let service = Arc::clone(self);
        tokio::spawn(async move {
            if delay_ms > 0 {
                service.clock.sleep(delay_ms).await;
            }
            let Some((session_id, epoch)) = service.current_session_for(&account).await else {
                let mut state = service.state.lock().unwrap();
                if let Some(l3) = state.l3.get_mut(&account) {
                    l3.trailing_scheduled = false;
                }
                return;
            };
            {
                let mut state = service.state.lock().unwrap();
                let l3 = state.l3.entry(account.clone()).or_default();
                l3.trailing_scheduled = false;
                if l3.in_flight {
                    l3.dirty = true;
                    return;
                }
                l3.dirty = false;
                l3.in_flight = true;
                l3.last_attempt_ms = Some(service.monotonic_ms());
            }
            let mut should_follow_up = false;
            if let Some(sync_time) = store
                .status(&account)
                .ok()
                .and_then(|record| record.active)
                .and_then(|active| active.sync_time)
            {
                should_follow_up = service
                    .run_l3_with_retries(&source, &store, &session_id, epoch, &account, &sync_time)
                    .await;
            }
            service.finish_l3_run(source, store, account, should_follow_up);
        });
    }

    fn finish_l3_run(
        self: &Arc<Self>,
        source: Arc<dyn SearchIndexSource>,
        store: Arc<dyn SearchIndexStore>,
        account: AccountScope,
        succeeded: bool,
    ) {
        let trailing_delay_ms = {
            let mut state = self.state.lock().unwrap();
            let Some(l3) = state.l3.get_mut(&account) else {
                return;
            };
            l3.in_flight = false;
            if succeeded && l3.dirty && !l3.trailing_scheduled {
                l3.trailing_scheduled = true;
                let elapsed = l3.last_attempt_ms.map_or(L3_THROTTLE_MS, |last| {
                    self.monotonic_ms().saturating_sub(last)
                });
                Some(L3_THROTTLE_MS.saturating_sub(elapsed).max(0) as u32)
            } else {
                None
            }
        };
        if let Some(delay_ms) = trailing_delay_ms {
            self.spawn_trailing_l3(source, store, account, delay_ms);
        }
    }

    pub(super) async fn current_session_for(
        &self,
        account: &AccountScope,
    ) -> Option<(String, u64)> {
        let event = {
            let mut sub = self.session.observe_commits();
            sub.recv().await?
        };
        let snapshot = event.projection.session?;
        if &snapshot.account_scope != account {
            return None;
        }
        self.session
            .with_committed_account(&snapshot.session_id, None, |epoch, live| {
                (live == account)
                    .then_some((snapshot.session_id.clone(), epoch))
                    .ok_or(DomainError::SessionChanged)
            })
            .ok()
    }

    pub(super) fn is_session_live(
        &self,
        session_id: &str,
        epoch: u64,
        account: &AccountScope,
    ) -> bool {
        self.session
            .with_committed_account(session_id, Some(epoch), |_, live| {
                (live == account)
                    .then_some(())
                    .ok_or(DomainError::SessionChanged)
            })
            .is_ok()
    }

    async fn run_l3_with_retries(
        &self,
        source: &Arc<dyn SearchIndexSource>,
        store: &Arc<dyn SearchIndexStore>,
        session_id: &str,
        epoch: u64,
        account: &AccountScope,
        initial_sync_time: &str,
    ) -> bool {
        let mut attempt: u8 = 0;
        loop {
            if !self.is_session_live(session_id, epoch, account) {
                return false;
            }
            let current_sync_time = store
                .status(account)
                .ok()
                .and_then(|record| record.active)
                .and_then(|active| active.sync_time)
                .unwrap_or_else(|| initial_sync_time.to_owned());

            match self
                .l3_sync_once(
                    source,
                    store,
                    (session_id, epoch, account),
                    &current_sync_time,
                    true,
                )
                .await
            {
                Ok(()) => return true,
                Err(error) => {
                    if matches!(
                        error,
                        DomainError::UnsupportedCapability
                            | DomainError::AuthDenied
                            | DomainError::AuthExpired
                            | DomainError::SessionChanged
                            | DomainError::PermissionDenied
                    ) {
                        return false;
                    }
                    if attempt >= L3_MAX_RETRIES {
                        return false;
                    }
                    attempt += 1;
                    self.clock.sleep(L3_RETRY_DELAY_MS).await;
                    if !self.is_session_live(session_id, epoch, account) {
                        return false;
                    }
                    let mut state = self.state.lock().unwrap();
                    if let Some(l3) = state.l3.get_mut(account) {
                        l3.last_attempt_ms = Some(self.monotonic_ms());
                    }
                }
            }
        }
    }

    async fn l3_sync_once(
        &self,
        source: &Arc<dyn SearchIndexSource>,
        _store: &Arc<dyn SearchIndexStore>,
        session: (&str, u64, &AccountScope),
        sync_time: &str,
        advance_watermark: bool,
    ) -> Result<(), DomainError> {
        let (session_id, epoch, account) = session;
        let started_ms = self.monotonic_ms();
        let mut page_token: Option<String> = None;
        let mut seen: HashSet<Option<String>> = HashSet::new();
        let mut patches: Vec<IndexPatch> = Vec::new();
        let mut events: usize = 0;
        // Use the FIRST page's sync_time so changes made between pages are not
        // skipped by the next watermark (M7A-IR-14).
        let mut first_sync_time: Option<String> = None;

        loop {
            if !self.is_session_live(session_id, epoch, account) {
                return Err(DomainError::SessionChanged);
            }
            if !seen.insert(page_token.clone()) {
                return Err(DomainError::DriveInvalidResponse);
            }
            let page = source
                .list_changes_since(account, sync_time, page_token.as_deref())
                .await?;
            if first_sync_time.is_none() {
                first_sync_time = page.sync_time;
            }
            events += page.items.len();
            for item in page.items {
                if item.trashed {
                    patches.push(IndexPatch::Delete(item.entry.id.0));
                } else {
                    patches.push(IndexPatch::Upsert(IndexedEntry {
                        width: item.entry.width,
                        height: item.entry.height,
                        entry_id: item.entry.id.0,
                        parent_id: item.parent_id.map(|id| id.0),
                        display_name: item.entry.name.clone(),
                        folded_name: fold_name(&item.entry.name),
                        entry_kind: item.entry.kind,
                        category: item.entry.category,
                        size_bytes: item.entry.size_bytes,
                        content_hash: item.entry.content_hash.clone(),
                        modified_at_ms: parse_rfc3339_utc_ms(item.entry.modified_at.as_deref()),
                        created_at_ms: parse_rfc3339_utc_ms(item.created_at.as_deref()),
                        starred: item.entry.starred,
                        shared: Some(item.shared),
                        uploaded: Some(item.uploaded),
                    }));
                }
            }
            let Some(next) = page.next_token else {
                break;
            };
            if seen.contains(&Some(next.clone())) {
                return Err(DomainError::DriveInvalidResponse);
            }
            page_token = Some(next);
        }

        if !self.is_session_live(session_id, epoch, account) {
            return Err(DomainError::SessionChanged);
        }
        let patches_len = patches.len();
        let outcome = self.apply_changes_with_sync(
            account,
            patches,
            advance_watermark
                .then_some(first_sync_time.as_deref())
                .flatten(),
        )?;
        // BRW-B19b: one debug line per L3 run, no names/ids.
        self.diag_line(format!(
            "l3 events={events} patches={patches_len} applied={} elapsed_ms={}",
            outcome.applied,
            self.monotonic_ms().saturating_sub(started_ms),
        ));
        Ok(())
    }
}

pub(in crate::search) fn apply_l2_patches(
    l2: &mut std::collections::HashMap<String, IndexedEntry>,
    patches: &[IndexPatch],
) {
    for patch in patches {
        match patch {
            IndexPatch::Upsert(entry) => {
                if l2.contains_key(&entry.entry_id) || l2.len() < L2_MAX_ENTRIES_PER_ACCOUNT {
                    l2.insert(entry.entry_id.clone(), entry.clone());
                }
            }
            IndexPatch::Delete(entry_id) => {
                l2.remove(entry_id);
            }
            IndexPatch::Rename {
                entry_id,
                display_name,
                folded_name,
                modified_at_ms,
            } => {
                if let Some(entry) = l2.get_mut(entry_id) {
                    entry.display_name = display_name.clone();
                    entry.folded_name = folded_name.clone();
                    if let Some(ts) = modified_at_ms {
                        entry.modified_at_ms = Some(*ts);
                    }
                }
            }
            IndexPatch::SetStarred { entry_id, starred } => {
                if let Some(entry) = l2.get_mut(entry_id) {
                    entry.starred = *starred;
                }
            }
            IndexPatch::SetCreatedAt {
                entry_id,
                created_at_ms,
            } => {
                if let Some(entry) = l2.get_mut(entry_id) {
                    entry.created_at_ms = Some(*created_at_ms);
                }
            }
            IndexPatch::Move {
                entry_id,
                parent_id,
                display_name,
                folded_name,
            } => {
                if let Some(entry) = l2.get_mut(entry_id) {
                    entry.parent_id = parent_id.clone();
                    if let Some(name) = display_name {
                        entry.display_name = name.clone();
                    }
                    if let Some(folded) = folded_name {
                        entry.folded_name = folded.clone();
                    }
                }
            }
            IndexPatch::ReconcileParent { parent_id, entries } => {
                let keep: HashSet<&str> = entries.iter().map(|e| e.entry_id.as_str()).collect();
                l2.retain(|_, existing| {
                    existing.parent_id != *parent_id || keep.contains(existing.entry_id.as_str())
                });
                for entry in entries {
                    if l2.contains_key(&entry.entry_id) || l2.len() < L2_MAX_ENTRIES_PER_ACCOUNT {
                        l2.insert(entry.entry_id.clone(), entry.clone());
                    }
                }
            }
        }
    }
    if l2.len() > L2_MAX_ENTRIES_PER_ACCOUNT {
        let excess = l2.len() - L2_MAX_ENTRIES_PER_ACCOUNT;
        let evict: Vec<String> = l2.keys().take(excess).cloned().collect();
        for entry_id in evict {
            l2.remove(&entry_id);
        }
    }
}
