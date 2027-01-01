//! TrashService composition root: registries, fences and shared helpers.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, MutationOutcome},
    error::DomainError,
    session::AccountScope,
    trash::{ConfirmationScope, RestoreOutcome, TrashListQuery, TrashScope},
};

use crate::{
    capability::CapabilityService, drive::DriveService, session::SessionService,
    shared::cursor_chain::CursorChains,
};

use crate::trash::{
    ledger::{Capture, TrashLedgerEntry, TrashOutcome, TrashWriteLedger},
    ports::{TokenSource, TrashRemote},
    views::{DISCOVERY_MAX_ITEMS, DISCOVERY_MAX_PAGES, MAX_TOKENS, TRASH_BATCH_MAX},
};

#[derive(Default)]
pub(in crate::trash) struct ScopeState {
    pub(in crate::trash) session_id: String,
    pub(in crate::trash) epoch: u64,
    pub(in crate::trash) discovered: Option<u64>,
    pub(in crate::trash) discovered_ids: Option<Arc<HashSet<String>>>,
}

impl ScopeState {
    pub(in crate::trash) fn select_session(&mut self, session_id: &str) {
        if self.session_id != session_id {
            *self = Self {
                session_id: session_id.to_owned(),
                epoch: 0,
                discovered: None,
                discovered_ids: None,
            };
        }
    }

    pub(in crate::trash) fn snapshot(&self) -> TrashScope {
        TrashScope {
            discovered_total_count: self.discovered.unwrap_or(0),
            scope_epoch: self.epoch,
        }
    }

    pub(in crate::trash) fn note_discovered(&mut self, count: u64) {
        self.discovered = Some(count);
    }

    /// TRH-B02: an outcome with an unknown delta invalidates the count; the
    /// epoch still rotates so bound confirmation tokens fail.
    pub(in crate::trash) fn bump(&mut self) {
        self.rotate();
        self.discovered = None;
    }

    /// Rotates the epoch and drops the bound membership without losing a
    /// count that is still arithmetically exact.
    pub(in crate::trash) fn rotate(&mut self) {
        self.epoch += 1;
        self.discovered_ids = None;
    }

    pub(in crate::trash) fn apply_delta(&mut self, delta: i64) {
        if let Some(current) = self.discovered {
            self.discovered = Some(current.saturating_add_signed(delta));
        }
    }
}

pub(in crate::trash) struct IssuedToken {
    pub(in crate::trash) scope: ConfirmationScope,
    pub(in crate::trash) discovered_ids: Option<Arc<HashSet<String>>>,
    pub(in crate::trash) epoch: u64,
}

#[derive(Default)]
pub(in crate::trash) struct TokenRegistry {
    pub(in crate::trash) session_id: String,
    pub(in crate::trash) tokens: HashMap<String, IssuedToken>,
    pub(in crate::trash) order: VecDeque<String>,
}

impl TokenRegistry {
    pub(in crate::trash) fn select_session(&mut self, session_id: &str) {
        if self.session_id != session_id {
            self.tokens.clear();
            self.order.clear();
            self.session_id = session_id.to_owned();
        }
    }

    pub(in crate::trash) fn issue(&mut self, token: String, issued: IssuedToken) {
        if let ConfirmationScope::DeleteSelected { target_ids } = &issued.scope {
            self.tokens.retain(|_, existing| match &existing.scope {
                ConfirmationScope::DeleteSelected {
                    target_ids: previous,
                } => previous == target_ids,
                ConfirmationScope::EmptyAll { .. } => true,
            });
            self.order.retain(|token| self.tokens.contains_key(token));
        }
        if self.tokens.len() == MAX_TOKENS
            && let Some(oldest) = self.order.pop_front()
        {
            self.tokens.remove(&oldest);
        }
        self.tokens.insert(token.clone(), issued);
        self.order.push_back(token);
    }

    pub(in crate::trash) fn take(&mut self, token: &str) -> Option<IssuedToken> {
        let issued = self.tokens.remove(token)?;
        self.order.retain(|entry| entry != token);
        Some(issued)
    }
}

pub struct TrashService {
    pub(in crate::trash) capability: Arc<CapabilityService>,
    pub(in crate::trash) session: Arc<SessionService>,
    pub(in crate::trash) drive: Arc<DriveService>,
    pub(in crate::trash) remote: Option<Arc<dyn TrashRemote>>,
    pub(in crate::trash) cursors: Mutex<CursorChains<TrashListQuery>>,
    pub(in crate::trash) ledger: Mutex<TrashWriteLedger>,
    pub(in crate::trash) scope: Mutex<ScopeState>,
    pub(in crate::trash) tokens: Mutex<TokenRegistry>,
    pub(in crate::trash) token_source: TokenSource,
    pub(in crate::trash) write_gate: tokio::sync::Mutex<()>,
    pub(in crate::trash) change_subscribers:
        Mutex<Vec<crate::trash::changes::TrashChangeSubscriber>>,
}

impl TrashService {
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        drive: Arc<DriveService>,
        remote: Option<Arc<dyn TrashRemote>>,
        token_source: TokenSource,
    ) -> Self {
        Self {
            capability,
            session,
            drive,
            remote,
            cursors: Mutex::default(),
            ledger: Mutex::default(),
            scope: Mutex::default(),
            tokens: Mutex::default(),
            token_source,
            write_gate: tokio::sync::Mutex::default(),
            change_subscribers: Mutex::default(),
        }
    }

    pub(in crate::trash) fn raw_remote(
        &self,
        operation: &str,
    ) -> Result<&dyn TrashRemote, DomainError> {
        self.capability.require_enabled(operation)?;
        self.remote
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)
    }

    pub(in crate::trash) fn select_registries(&self, expected_session_id: &str) {
        crate::shared::sync::lock(&self.cursors).select_session(expected_session_id);
        crate::shared::sync::lock(&self.ledger).select_session(expected_session_id);
        crate::shared::sync::lock(&self.tokens).select_session(expected_session_id);
        crate::shared::sync::lock(&self.scope).select_session(expected_session_id);
    }

    pub(in crate::trash) fn ledger_replay(
        &self,
        expected_session_id: &str,
        request_id: &str,
        digest: &str,
    ) -> Result<(u64, AccountScope, Option<TrashOutcome>), DomainError> {
        crate::shared::write_ledger::replay(
            &self.session,
            expected_session_id,
            &self.ledger,
            request_id,
            digest,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::trash) fn settle(
        &self,
        expected_session_id: &str,
        epoch: u64,
        key: &str,
        digest: String,
        mut outcome: TrashOutcome,
        captures: HashMap<EntryId, Capture>,
        scope_update: impl FnOnce(&mut ScopeState),
    ) -> Result<TrashOutcome, DomainError> {
        let account = self.session.committed_account(expected_session_id)?;
        let changed = match &outcome {
            TrashOutcome::Remove { results, timed_out } => {
                *timed_out
                    || results
                        .iter()
                        .any(|item| item.outcome != MutationOutcome::Failed)
            }
            TrashOutcome::Restore {
                outcome, timed_out, ..
            } => {
                *timed_out
                    || matches!(outcome, Some(RestoreOutcome::Restored(results)) if results.iter().any(|item| item.outcome != MutationOutcome::Failed))
            }
            TrashOutcome::Purge { results } => results
                .iter()
                .any(|item| item.outcome != MutationOutcome::Failed),
            TrashOutcome::Empty => true,
        };
        crate::shared::write_ledger::settle_in_session(
            &self.session,
            expected_session_id,
            epoch,
            &self.ledger,
            |ledger, receipt| {
                match &mut outcome {
                    TrashOutcome::Remove { results, .. }
                    | TrashOutcome::Purge { results }
                    | TrashOutcome::Restore {
                        outcome: Some(RestoreOutcome::Restored(results)),
                        ..
                    } => {
                        for item in results.iter_mut() {
                            // PV-18: fill blank per-item names from the
                            // pre-write captures before settling.
                            if item.name.is_empty()
                                && let Some(capture) = captures.get(&item.entry_id)
                            {
                                item.name = capture.name.clone();
                            }
                            if item.outcome == MutationOutcome::Unknown {
                                item.receipt = Some(receipt.clone());
                            }
                        }
                    }
                    _ => {}
                }
                ledger.record(
                    key,
                    TrashLedgerEntry {
                        digest,
                        receipt,
                        outcome: outcome.clone(),
                        captures,
                    },
                );
                let mut scope = crate::shared::sync::lock(&self.scope);
                scope.select_session(expected_session_id);
                scope_update(&mut scope);
                drop(scope);
                if changed {
                    self.publish_change(account);
                }
                Ok(outcome)
            },
        )
    }
}

pub(in crate::trash) async fn discover_scope(
    remote: &dyn TrashRemote,
    account: &AccountScope,
) -> Result<u64, DomainError> {
    Ok(trash_id_set(remote, account).await?.len() as u64)
}

pub(in crate::trash) async fn trash_id_set(
    remote: &dyn TrashRemote,
    account: &AccountScope,
) -> Result<HashSet<String>, DomainError> {
    let mut ids = HashSet::new();
    let mut query = TrashListQuery::default();
    let mut seen = HashSet::new();
    for _ in 0..DISCOVERY_MAX_PAGES {
        let page = remote.list_trash(account, &query).await?;
        for item in page.items {
            if !ids.insert(item.id.0) || ids.len() > DISCOVERY_MAX_ITEMS {
                return Err(DomainError::TrashScopeLimit);
            }
        }
        match page.next_cursor {
            Some(cursor) => {
                if !seen.insert(cursor.clone()) {
                    return Err(DomainError::TrashScopeLimit);
                }
                query.cursor = Some(cursor);
            }
            None => return Ok(ids),
        }
    }
    Err(DomainError::TrashScopeLimit)
}

pub(in crate::trash) async fn capture_from_trash(
    remote: &dyn TrashRemote,
    account: &AccountScope,
    ids: &[EntryId],
) -> HashMap<EntryId, Capture> {
    let mut captures = HashMap::new();
    let mut query = TrashListQuery::default();
    let mut seen = HashSet::new();
    for _ in 0..DISCOVERY_MAX_PAGES {
        let Ok(page) = remote.list_trash(account, &query).await else {
            break;
        };
        for item in page.items {
            if ids.contains(&item.id) {
                captures.insert(item.id.clone(), Capture { name: item.name });
            }
        }
        match page.next_cursor {
            Some(cursor) if seen.insert(cursor.clone()) => query.cursor = Some(cursor),
            _ => break,
        }
    }
    captures
}

pub(in crate::trash) fn unknown_items(
    ids: &[EntryId],
    captures: &HashMap<EntryId, Capture>,
) -> Vec<BatchItemResult> {
    ids.iter()
        .map(|id| BatchItemResult {
            entry_id: id.clone(),
            name: captures
                .get(id)
                .map(|capture| capture.name.clone())
                .unwrap_or_default(),
            outcome: MutationOutcome::Unknown,
            final_name: None,
            code: None,
            receipt: None,
        })
        .collect()
}

pub(in crate::trash) fn validate_request_id(request_id: &str) -> Result<(), DomainError> {
    if request_id.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

pub(in crate::trash) fn validate_target(target: &Option<EntryId>) -> Result<(), DomainError> {
    if target.as_ref().is_some_and(|id| id.0.trim().is_empty()) {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

pub(in crate::trash) fn normalize_ids(ids: Vec<EntryId>) -> Result<Vec<EntryId>, DomainError> {
    if ids.iter().any(|id| id.0.trim().is_empty()) {
        return Err(DomainError::InvalidInput);
    }
    let mut seen = HashSet::new();
    let mut deduped = Vec::with_capacity(ids.len());
    for id in ids {
        if seen.insert(id.0.clone()) {
            deduped.push(id);
        }
    }
    if deduped.is_empty() || deduped.len() > TRASH_BATCH_MAX {
        return Err(DomainError::InvalidInput);
    }
    Ok(deduped)
}

pub(in crate::trash) fn batch_digest(
    prefix: &str,
    ids: &[EntryId],
    target: Option<&EntryId>,
) -> String {
    let mut sorted: Vec<&str> = ids.iter().map(|id| id.0.as_str()).collect();
    sorted.sort_unstable();
    format!("{prefix}:{:?}", (sorted, target))
}
