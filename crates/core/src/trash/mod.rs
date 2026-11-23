mod cursors;
mod ledger;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, DriveListQuery, EntryId, FilterCategory, MutationOutcome,
        MutationReceiptId, SortDirection, SortField,
    },
    error::DomainError,
    session::AccountScope,
    trash::{
        ConfirmationScope, ConfirmationTicket, EmptyOutcome, RestoreOutcome, TrashListQuery,
        TrashPage, TrashScope,
    },
};

use crate::{
    capability::CapabilityService,
    drive::{DriveService, ReconcileOutcome},
    session::SessionService,
};
use cursors::TrashCursorChains;
use ledger::{Capture, TrashLedgerEntry, TrashOutcome, TrashWriteLedger};

pub const TRASH_REMOVE_OPERATION: &str = "trash.entry.remove";
pub const TRASH_LIST_OPERATION: &str = "trash.list";
pub const TRASH_RESTORE_OPERATION: &str = "trash.entry.restore";
pub const TRASH_PURGE_OPERATION: &str = "trash.entry.purge";
pub const TRASH_EMPTY_OPERATION: &str = "trash.empty";

pub const TRASH_BATCH_MAX: usize = 128;
const DISCOVERY_MAX_PAGES: usize = 64;
const DISCOVERY_MAX_ITEMS: usize = 100_000;
const MAX_TOKENS: usize = 128;

pub type TrashFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;
pub type TokenSource = Arc<dyn Fn() -> Option<String> + Send + Sync>;

pub trait TrashRemote: Send + Sync {
    fn move_to_trash<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>>;
    fn list_trash<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a TrashListQuery,
    ) -> TrashFuture<'a, TrashPage>;
    fn restore_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> TrashFuture<'a, RestoreOutcome>;
    fn delete_permanently<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>>;
    fn empty_trash<'a>(&'a self, account: &'a AccountScope) -> TrashFuture<'a, EmptyOutcome>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashListOutcome {
    pub page: TrashPage,
    pub scope: TrashScope,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteOutcome {
    pub results: Vec<BatchItemResult>,
    pub new_scope_epoch: u64,
    pub remaining_total_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptyResult {
    pub deleted_total_count: u64,
    pub new_scope_epoch: u64,
}

#[derive(Default)]
struct ScopeState {
    session_id: String,
    epoch: u64,
    discovered: Option<u64>,
    discovered_ids: Option<Arc<HashSet<String>>>,
}

impl ScopeState {
    fn select_session(&mut self, session_id: &str) {
        if self.session_id != session_id {
            *self = Self {
                session_id: session_id.to_owned(),
                epoch: 0,
                discovered: None,
                discovered_ids: None,
            };
        }
    }

    fn snapshot(&self) -> TrashScope {
        TrashScope {
            discovered_total_count: self.discovered.unwrap_or(0),
            scope_epoch: self.epoch,
        }
    }

    fn note_discovered(&mut self, count: u64) {
        self.discovered = Some(count);
    }

    fn bump(&mut self) {
        self.epoch += 1;
        self.discovered_ids = None;
    }

    fn apply_delta(&mut self, delta: i64) {
        if let Some(current) = self.discovered {
            self.discovered = Some(current.saturating_add_signed(delta));
        }
    }
}

struct IssuedToken {
    scope: ConfirmationScope,
    discovered_ids: Option<Arc<HashSet<String>>>,
    epoch: u64,
}

#[derive(Default)]
struct TokenRegistry {
    session_id: String,
    tokens: HashMap<String, IssuedToken>,
    order: VecDeque<String>,
}

impl TokenRegistry {
    fn select_session(&mut self, session_id: &str) {
        if self.session_id != session_id {
            self.tokens.clear();
            self.order.clear();
            self.session_id = session_id.to_owned();
        }
    }

    fn issue(&mut self, token: String, issued: IssuedToken) {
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

    fn take(&mut self, token: &str) -> Option<IssuedToken> {
        let issued = self.tokens.remove(token)?;
        self.order.retain(|entry| entry != token);
        Some(issued)
    }
}

pub struct TrashService {
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    drive: Arc<DriveService>,
    remote: Option<Arc<dyn TrashRemote>>,
    cursors: Mutex<TrashCursorChains>,
    ledger: Mutex<TrashWriteLedger>,
    scope: Mutex<ScopeState>,
    tokens: Mutex<TokenRegistry>,
    token_source: TokenSource,
    write_gate: tokio::sync::Mutex<()>,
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
        }
    }

    fn raw_remote(&self, operation: &str) -> Result<&dyn TrashRemote, DomainError> {
        self.capability.require_enabled(operation)?;
        self.remote
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)
    }

    fn select_registries(&self, expected_session_id: &str) {
        self.cursors
            .lock()
            .unwrap()
            .select_session(expected_session_id);
        self.ledger
            .lock()
            .unwrap()
            .select_session(expected_session_id);
        self.tokens
            .lock()
            .unwrap()
            .select_session(expected_session_id);
        self.scope
            .lock()
            .unwrap()
            .select_session(expected_session_id);
    }

    fn ledger_replay(
        &self,
        expected_session_id: &str,
        request_id: &str,
        digest: &str,
    ) -> Result<(u64, AccountScope, Option<TrashOutcome>), DomainError> {
        self.session
            .with_committed_account(expected_session_id, None, |epoch, account| {
                let mut ledger = self.ledger.lock().unwrap();
                ledger.select_session(expected_session_id);
                let replay = match ledger.lookup(request_id) {
                    Some(entry) if entry.digest != digest => {
                        return Err(DomainError::RequestConflict);
                    }
                    Some(entry) => Some(entry.outcome.clone()),
                    None => None,
                };
                Ok((epoch, account.clone(), replay))
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn settle(
        &self,
        expected_session_id: &str,
        epoch: u64,
        key: &str,
        digest: String,
        mut outcome: TrashOutcome,
        captures: HashMap<EntryId, Capture>,
        scope_update: impl FnOnce(&mut ScopeState),
    ) -> Result<TrashOutcome, DomainError> {
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                let mut ledger = self.ledger.lock().unwrap();
                ledger.select_session(expected_session_id);
                let receipt = ledger.fresh_receipt();
                match &mut outcome {
                    TrashOutcome::Remove { results, .. }
                    | TrashOutcome::Purge { results }
                    | TrashOutcome::Restore {
                        outcome: Some(RestoreOutcome::Restored(results)),
                        ..
                    } => {
                        for item in results
                            .iter_mut()
                            .filter(|item| item.outcome == MutationOutcome::Unknown)
                        {
                            item.receipt = Some(receipt.clone());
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
                let mut scope = self.scope.lock().unwrap();
                scope.select_session(expected_session_id);
                scope_update(&mut scope);
                Ok(outcome)
            })
    }

    pub async fn list_trash(
        &self,
        expected_session_id: &str,
        mut query: TrashListQuery,
    ) -> Result<TrashListOutcome, DomainError> {
        let remote = self.raw_remote(TRASH_LIST_OPERATION)?;
        if expected_session_id.trim().is_empty()
            || query
                .cursor
                .as_ref()
                .is_some_and(|cursor| cursor.trim().is_empty())
        {
            return Err(DomainError::InvalidInput);
        }
        let cursor = query.cursor.take();
        let (epoch, account, continuation, needs_discovery) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    let mut chains = self.cursors.lock().unwrap();
                    chains.select_session(expected_session_id);
                    self.ledger
                        .lock()
                        .unwrap()
                        .select_session(expected_session_id);
                    self.tokens
                        .lock()
                        .unwrap()
                        .select_session(expected_session_id);
                    let mut scope = self.scope.lock().unwrap();
                    scope.select_session(expected_session_id);
                    let needs_discovery = scope.discovered.is_none();
                    let continuation = cursor
                        .as_deref()
                        .map(|cursor| chains.resolve(&query, cursor))
                        .transpose()?;
                    Ok((epoch, account.clone(), continuation, needs_discovery))
                })?;
        let chain_query = query.clone();
        query.cursor = continuation.as_ref().map(|(_, upstream)| upstream.clone());
        let (page, discovered) = if needs_discovery {
            let discovered = discover_scope(remote, &account).await?;
            let page = remote.list_trash(&account, &query).await;
            (page, Some(discovered))
        } else {
            (remote.list_trash(&account, &query).await, None)
        };
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                let mut chains = self.cursors.lock().unwrap();
                let chain = continuation.map(|(id, _)| id);
                chains.check_live(chain)?;
                let mut scope = self.scope.lock().unwrap();
                if let Some(discovered) = discovered {
                    scope.note_discovered(discovered);
                }
                let mut page = page?;
                page.next_cursor = page
                    .next_cursor
                    .map(|upstream| chains.issue(chain_query, chain, upstream))
                    .transpose()?;
                Ok(TrashListOutcome {
                    page,
                    scope: scope.snapshot(),
                })
            })
    }

    pub async fn move_to_trash(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let _write = self.write_gate.lock().await;
        let remote = self.raw_remote(TRASH_REMOVE_OPERATION)?;
        validate_request_id(request_id)?;
        let ids = normalize_ids(entry_ids)?;
        let digest = batch_digest("remove", &ids, None);
        let (epoch, account, replay) =
            self.ledger_replay(expected_session_id, request_id, &digest)?;
        if let Some(TrashOutcome::Remove {
            results, timed_out, ..
        }) = replay
        {
            return if timed_out {
                Err(DomainError::MutationUnknown)
            } else {
                Ok(results)
            };
        }
        let captures = capture_from_drive(&self.drive, expected_session_id, &ids).await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        let result = remote.move_to_trash(&account, &ids).await;
        let (results, timed_out) = match result {
            Ok(results) => (results, false),
            Err(DomainError::MutationUnknown) => (unknown_items(&ids, &captures), true),
            Err(other) => {
                self.session
                    .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
                return Err(other);
            }
        };
        let succeeded = results
            .iter()
            .filter(|item| item.outcome == MutationOutcome::Succeeded)
            .count() as i64;
        let uncertain = results
            .iter()
            .any(|item| item.outcome == MutationOutcome::Unknown);
        let outcome = self.settle(
            expected_session_id,
            epoch,
            request_id,
            digest,
            TrashOutcome::Remove { results, timed_out },
            captures,
            move |scope| {
                if timed_out {
                    scope.bump();
                } else {
                    scope.apply_delta(succeeded);
                    if succeeded > 0 || uncertain {
                        scope.bump();
                    }
                }
            },
        )?;
        match outcome {
            TrashOutcome::Remove {
                timed_out: true, ..
            } => Err(DomainError::MutationUnknown),
            TrashOutcome::Remove { results, .. } => Ok(results),
            _ => unreachable!("remove settlement returns its own outcome"),
        }
    }

    pub async fn restore_entries(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
    ) -> Result<RestoreOutcome, DomainError> {
        let _write = self.write_gate.lock().await;
        let remote = self.raw_remote(TRASH_RESTORE_OPERATION)?;
        validate_request_id(request_id)?;
        let ids = normalize_ids(entry_ids)?;
        validate_target(&target)?;
        let digest = batch_digest("restore", &ids, target.as_ref());
        let (epoch, account, replay) =
            self.ledger_replay(expected_session_id, request_id, &digest)?;
        if let Some(TrashOutcome::Restore {
            outcome: Some(outcome),
            timed_out: false,
            ..
        }) = replay
        {
            return Ok(outcome);
        }
        if matches!(
            replay,
            Some(TrashOutcome::Restore {
                timed_out: true,
                ..
            })
        ) {
            return Err(DomainError::MutationUnknown);
        }
        let captures = capture_from_trash(remote, &account, &ids).await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        let result = remote
            .restore_entries(&account, &ids, target.as_ref())
            .await;
        match result {
            Ok(outcome) => {
                let restored = match &outcome {
                    RestoreOutcome::Restored(results) => Some(results),
                    RestoreOutcome::OriginalParentMissing { .. } => None,
                };
                let succeeded = restored
                    .map(|results| {
                        results
                            .iter()
                            .filter(|item| item.outcome == MutationOutcome::Succeeded)
                            .count() as i64
                    })
                    .unwrap_or(0);
                let uncertain = restored.is_some_and(|results| {
                    results
                        .iter()
                        .any(|item| item.outcome == MutationOutcome::Unknown)
                });
                let settled = self.settle(
                    expected_session_id,
                    epoch,
                    request_id,
                    digest,
                    TrashOutcome::Restore {
                        target: target.clone(),
                        outcome: Some(outcome.clone()),
                        timed_out: false,
                    },
                    captures,
                    move |scope| {
                        scope.apply_delta(-succeeded);
                        if succeeded > 0 || uncertain {
                            scope.bump();
                        }
                    },
                )?;
                match settled {
                    TrashOutcome::Restore {
                        outcome: Some(outcome),
                        ..
                    } => Ok(outcome),
                    _ => unreachable!("restore settlement returns its own outcome"),
                }
            }
            Err(DomainError::MutationUnknown) => {
                let results = unknown_items(&ids, &captures);
                self.settle(
                    expected_session_id,
                    epoch,
                    request_id,
                    digest,
                    TrashOutcome::Restore {
                        target: target.clone(),
                        outcome: Some(RestoreOutcome::Restored(results)),
                        timed_out: true,
                    },
                    captures,
                    ScopeState::bump,
                )?;
                Err(DomainError::MutationUnknown)
            }
            Err(other) => {
                self.session
                    .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
                Err(other)
            }
        }
    }

    pub async fn issue_confirmation(
        &self,
        expected_session_id: &str,
        scope_binding: ConfirmationScope,
    ) -> Result<ConfirmationTicket, DomainError> {
        let _write = self.write_gate.lock().await;
        let binding = match scope_binding {
            ConfirmationScope::DeleteSelected { target_ids } => {
                self.raw_remote(TRASH_PURGE_OPERATION)?;
                let mut target_ids = normalize_ids(target_ids)?;
                target_ids.sort_by(|left, right| left.0.cmp(&right.0));
                ConfirmationScope::DeleteSelected { target_ids }
            }
            ConfirmationScope::EmptyAll { .. } => {
                self.raw_remote(TRASH_EMPTY_OPERATION)?;
                ConfirmationScope::EmptyAll {
                    discovered_total_count: 0,
                    scope_epoch: 0,
                }
            }
        };
        let needs_discovery = matches!(binding, ConfirmationScope::EmptyAll { .. });
        let (epoch, account) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    self.select_registries(expected_session_id);
                    Ok((epoch, account.clone()))
                })?;
        let discovered = if needs_discovery {
            let remote = self.raw_remote(TRASH_LIST_OPERATION)?;
            Some(trash_id_set(remote, &account).await)
        } else {
            None
        };
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                let mut scope = self.scope.lock().unwrap();
                let binding = if let Some(discovered) = discovered {
                    let ids = discovered?;
                    let count = ids.len() as u64;
                    if scope.discovered_ids.as_deref() != Some(&ids) {
                        if scope.discovered_ids.is_some()
                            || scope.discovered.is_some_and(|previous| previous != count)
                        {
                            scope.bump();
                        }
                        scope.discovered_ids = Some(Arc::new(ids));
                    }
                    scope.note_discovered(count);
                    ConfirmationScope::EmptyAll {
                        discovered_total_count: count,
                        scope_epoch: scope.epoch,
                    }
                } else {
                    binding
                };
                let token = (self.token_source)().ok_or(DomainError::StorageFailed)?;
                self.tokens.lock().unwrap().issue(
                    token.clone(),
                    IssuedToken {
                        scope: binding.clone(),
                        epoch: scope.epoch,
                        discovered_ids: needs_discovery
                            .then(|| scope.discovered_ids.clone())
                            .flatten(),
                    },
                );
                Ok(ConfirmationTicket {
                    token,
                    scope_binding: binding,
                })
            })
    }

    pub async fn delete_permanently(
        &self,
        expected_session_id: &str,
        confirmation_token: &str,
    ) -> Result<DeleteOutcome, DomainError> {
        let _write = self.write_gate.lock().await;
        let remote = self.raw_remote(TRASH_PURGE_OPERATION)?;
        if confirmation_token.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account, ids) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    self.select_registries(expected_session_id);
                    let scope_epoch = self.scope.lock().unwrap().epoch;
                    let issued = self
                        .tokens
                        .lock()
                        .unwrap()
                        .take(confirmation_token)
                        .ok_or(DomainError::ConfirmationInvalidated)?;
                    if issued.epoch != scope_epoch {
                        return Err(DomainError::ConfirmationInvalidated);
                    }
                    let ConfirmationScope::DeleteSelected { target_ids } = issued.scope else {
                        return Err(DomainError::ConfirmationInvalidated);
                    };
                    Ok((epoch, account.clone(), target_ids))
                })?;
        let captures = capture_from_trash(remote, &account, &ids).await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        let result = remote.delete_permanently(&account, &ids).await;
        match result {
            Ok(results) => {
                let succeeded = results
                    .iter()
                    .filter(|item| item.outcome == MutationOutcome::Succeeded)
                    .count() as i64;
                let uncertain = results
                    .iter()
                    .any(|item| item.outcome == MutationOutcome::Unknown);
                let settled = self.settle(
                    expected_session_id,
                    epoch,
                    confirmation_token,
                    format!("purge|{confirmation_token}"),
                    TrashOutcome::Purge { results },
                    captures,
                    move |scope| {
                        scope.apply_delta(-succeeded);
                        if succeeded > 0 || uncertain {
                            scope.bump();
                        }
                    },
                )?;
                let TrashOutcome::Purge { results } = settled else {
                    unreachable!("purge settlement returns its own outcome");
                };
                let snapshot = self.scope.lock().unwrap().snapshot();
                Ok(DeleteOutcome {
                    results,
                    new_scope_epoch: snapshot.scope_epoch,
                    remaining_total_count: snapshot.discovered_total_count,
                })
            }
            Err(DomainError::MutationUnknown) => {
                let results = unknown_items(&ids, &captures);
                self.settle(
                    expected_session_id,
                    epoch,
                    confirmation_token,
                    format!("purge|{confirmation_token}"),
                    TrashOutcome::Purge {
                        results: results.clone(),
                    },
                    captures,
                    ScopeState::bump,
                )?;
                Err(DomainError::MutationUnknown)
            }
            Err(other) => {
                self.session
                    .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
                Err(other)
            }
        }
    }

    pub async fn empty_trash(
        &self,
        expected_session_id: &str,
        confirmation_token: &str,
    ) -> Result<EmptyResult, DomainError> {
        let _write = self.write_gate.lock().await;
        let remote_list = self.raw_remote(TRASH_LIST_OPERATION)?;
        let remote_empty = self.raw_remote(TRASH_EMPTY_OPERATION)?;
        if confirmation_token.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account, bound_ids) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    self.select_registries(expected_session_id);
                    let scope_epoch = self.scope.lock().unwrap().epoch;
                    let issued = self
                        .tokens
                        .lock()
                        .unwrap()
                        .take(confirmation_token)
                        .ok_or(DomainError::ConfirmationInvalidated)?;
                    let ConfirmationScope::EmptyAll {
                        scope_epoch: bound_epoch,
                        ..
                    } = issued.scope
                    else {
                        return Err(DomainError::ConfirmationInvalidated);
                    };
                    if bound_epoch != scope_epoch {
                        return Err(DomainError::ConfirmationInvalidated);
                    }
                    Ok((
                        epoch,
                        account.clone(),
                        issued
                            .discovered_ids
                            .ok_or(DomainError::ConfirmationInvalidated)?,
                    ))
                })?;
        let discovered = trash_id_set(remote_list, &account).await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                let discovered = discovered?;
                if &discovered != bound_ids.as_ref() {
                    let mut scope = self.scope.lock().unwrap();
                    scope.bump();
                    scope.note_discovered(discovered.len() as u64);
                    return Err(DomainError::ConfirmationInvalidated);
                }
                Ok(())
            })?;
        let result = remote_empty.empty_trash(&account).await;
        match result {
            Ok(outcome) => {
                let count = outcome.deleted_total_count;
                self.settle(
                    expected_session_id,
                    epoch,
                    confirmation_token,
                    format!("empty|{confirmation_token}"),
                    TrashOutcome::Empty,
                    HashMap::new(),
                    move |scope| {
                        scope.note_discovered(0);
                        if count > 0 {
                            scope.bump();
                        }
                    },
                )?;
                let snapshot = self.scope.lock().unwrap().snapshot();
                Ok(EmptyResult {
                    deleted_total_count: outcome.deleted_total_count,
                    new_scope_epoch: snapshot.scope_epoch,
                })
            }
            Err(DomainError::MutationUnknown) => {
                self.settle(
                    expected_session_id,
                    epoch,
                    confirmation_token,
                    format!("empty|{confirmation_token}"),
                    TrashOutcome::Empty,
                    HashMap::new(),
                    ScopeState::bump,
                )?;
                Err(DomainError::MutationUnknown)
            }
            Err(other) => {
                self.session
                    .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                        if other == DomainError::ConfirmationInvalidated {
                            let mut scope = self.scope.lock().unwrap();
                            scope.bump();
                            scope.discovered = None;
                        }
                        Ok(())
                    })?;
                Err(other)
            }
        }
    }

    pub async fn reconcile(
        &self,
        expected_session_id: &str,
        receipt: &MutationReceiptId,
    ) -> Result<ReconcileOutcome, DomainError> {
        let _write = self.write_gate.lock().await;
        let (session_part, number) = receipt
            .0
            .rsplit_once(':')
            .ok_or(DomainError::InvalidInput)?;
        number
            .parse::<u64>()
            .map_err(|_| DomainError::InvalidInput)?;
        if session_part != expected_session_id || session_part.is_empty() {
            return Err(DomainError::OperationNotFound);
        }
        let (epoch, account, outcome, captures) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    let mut ledger = self.ledger.lock().unwrap();
                    ledger.select_session(expected_session_id);
                    let (outcome, captures) = ledger
                        .reconcile_entry(receipt)
                        .ok_or(DomainError::OperationNotFound)?;
                    Ok((epoch, account.clone(), outcome, captures))
                })?;
        let remote_list = self.raw_remote(TRASH_LIST_OPERATION)?;
        let observed = async {
            let trash_ids = trash_id_set(remote_list, &account).await?;
            let result = reobserve(
                &self.drive,
                expected_session_id,
                &trash_ids,
                &outcome,
                &captures,
            )
            .await?;
            Ok((result, trash_ids))
        }
        .await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                let (reobserved, trash_ids) = observed?;
                let mut ledger = self.ledger.lock().unwrap();
                ledger.select_session(expected_session_id);
                if let Some(entry) = ledger.reconcile_entry_mut(receipt) {
                    let updated = match &reobserved {
                        ReconcileOutcome::Resolved { results }
                        | ReconcileOutcome::Unresolved { results } => results,
                    };
                    match &mut entry.outcome {
                        TrashOutcome::Remove { results, .. }
                        | TrashOutcome::Purge { results, .. }
                        | TrashOutcome::Restore {
                            outcome: Some(RestoreOutcome::Restored(results)),
                            ..
                        } => *results = updated.clone(),
                        _ => {}
                    }
                }
                let mut scope = self.scope.lock().unwrap();
                scope.select_session(expected_session_id);
                let count = trash_ids.len() as u64;
                if scope.discovered.is_some_and(|previous| previous != count)
                    || scope
                        .discovered_ids
                        .as_deref()
                        .is_some_and(|previous| previous != &trash_ids)
                {
                    scope.bump();
                }
                scope.note_discovered(count);
                scope.discovered_ids = Some(Arc::new(trash_ids));
                Ok(reobserved)
            })
    }

    pub fn pending_receipt(
        &self,
        expected_session_id: &str,
        key: &str,
    ) -> Result<MutationReceiptId, DomainError> {
        if key.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        self.session
            .with_committed_account(expected_session_id, None, |_, _| {
                let mut ledger = self.ledger.lock().unwrap();
                ledger.select_session(expected_session_id);
                ledger
                    .receipt_for(key)
                    .cloned()
                    .ok_or(DomainError::OperationNotFound)
            })
    }
}

async fn reobserve(
    drive: &DriveService,
    expected_session_id: &str,
    trash_ids: &HashSet<String>,
    outcome: &TrashOutcome,
    captures: &HashMap<EntryId, Capture>,
) -> Result<ReconcileOutcome, DomainError> {
    match outcome {
        TrashOutcome::Remove { results, .. } => {
            let mut updated = results.clone();
            for item in &mut updated {
                if item.outcome != MutationOutcome::Unknown {
                    continue;
                }
                if trash_ids.contains(item.entry_id.0.as_str()) {
                    item.outcome = MutationOutcome::Succeeded;
                } else if drive
                    .get_entry(expected_session_id, &item.entry_id)
                    .await
                    .is_ok()
                {
                    item.outcome = MutationOutcome::Failed;
                }
            }
            Ok(finish_batch(updated))
        }
        TrashOutcome::Restore {
            target,
            outcome: Some(RestoreOutcome::Restored(results)),
            ..
        } => {
            let mut updated = results.clone();
            for item in &mut updated {
                if item.outcome != MutationOutcome::Unknown {
                    continue;
                }
                if trash_ids.contains(item.entry_id.0.as_str()) {
                    item.outcome = MutationOutcome::Failed;
                    continue;
                }
                if let Ok(detail) = drive.get_entry(expected_session_id, &item.entry_id).await {
                    item.outcome = MutationOutcome::Succeeded;
                    if let Some(capture) = captures.get(&item.entry_id)
                        && detail.entry.name != capture.name
                    {
                        item.final_name = Some(detail.entry.name);
                    }
                    continue;
                }
                if let Some(target_id) = target {
                    let entries = walk_target(drive, expected_session_id, Some(target_id)).await?;
                    if let Some(found) = entries.iter().find(|entry| entry.id == item.entry_id) {
                        item.outcome = MutationOutcome::Succeeded;
                        item.final_name = (found.name != item.name).then(|| found.name.clone());
                    }
                }
            }
            Ok(finish_batch(updated))
        }
        TrashOutcome::Restore { .. } => Ok(ReconcileOutcome::Resolved {
            results: Vec::new(),
        }),
        TrashOutcome::Purge { results, .. } => {
            let mut updated = results.clone();
            for item in &mut updated {
                if item.outcome != MutationOutcome::Unknown {
                    continue;
                }
                if trash_ids.contains(item.entry_id.0.as_str()) {
                    item.outcome = MutationOutcome::Failed;
                } else if matches!(
                    drive.get_entry(expected_session_id, &item.entry_id).await,
                    Err(DomainError::DriveNotFound)
                ) {
                    item.outcome = MutationOutcome::Succeeded;
                }
            }
            Ok(finish_batch(updated))
        }
        TrashOutcome::Empty => {
            if trash_ids.is_empty() {
                Ok(ReconcileOutcome::Resolved {
                    results: Vec::new(),
                })
            } else {
                Ok(ReconcileOutcome::Unresolved {
                    results: Vec::new(),
                })
            }
        }
    }
}

fn finish_batch(mut updated: Vec<BatchItemResult>) -> ReconcileOutcome {
    for item in &mut updated {
        if item.outcome != MutationOutcome::Unknown {
            item.receipt = None;
        }
    }
    let any_unknown = updated
        .iter()
        .any(|item| item.outcome == MutationOutcome::Unknown);
    if any_unknown {
        ReconcileOutcome::Unresolved { results: updated }
    } else {
        ReconcileOutcome::Resolved { results: updated }
    }
}

async fn discover_scope(
    remote: &dyn TrashRemote,
    account: &AccountScope,
) -> Result<u64, DomainError> {
    Ok(trash_id_set(remote, account).await?.len() as u64)
}

async fn trash_id_set(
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

async fn capture_from_drive(
    drive: &DriveService,
    expected_session_id: &str,
    ids: &[EntryId],
) -> HashMap<EntryId, Capture> {
    let mut captures = HashMap::new();
    for id in ids {
        if let Ok(detail) = drive.get_entry(expected_session_id, id).await {
            captures.insert(
                id.clone(),
                Capture {
                    name: detail.entry.name,
                },
            );
        }
    }
    captures
}

async fn capture_from_trash(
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

async fn walk_target(
    drive: &DriveService,
    expected_session_id: &str,
    target: Option<&EntryId>,
) -> Result<Vec<DriveEntry>, DomainError> {
    let mut query = DriveListQuery {
        parent_id: target.cloned(),
        cursor: None,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        folders_first: true,
    };
    let mut all = Vec::new();
    let mut seen = HashSet::new();
    loop {
        let page = drive
            .list_directory(expected_session_id, query.clone())
            .await?;
        all.extend(page.items);
        match page.next_cursor {
            Some(cursor) if all.len() < DISCOVERY_MAX_ITEMS && seen.insert(cursor.clone()) => {
                query.cursor = Some(cursor);
            }
            _ => return Ok(all),
        }
    }
}

fn unknown_items(ids: &[EntryId], captures: &HashMap<EntryId, Capture>) -> Vec<BatchItemResult> {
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

fn validate_request_id(request_id: &str) -> Result<(), DomainError> {
    if request_id.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

fn validate_target(target: &Option<EntryId>) -> Result<(), DomainError> {
    if target.as_ref().is_some_and(|id| id.0.trim().is_empty()) {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

fn normalize_ids(ids: Vec<EntryId>) -> Result<Vec<EntryId>, DomainError> {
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

fn batch_digest(prefix: &str, ids: &[EntryId], target: Option<&EntryId>) -> String {
    let mut sorted: Vec<&str> = ids.iter().map(|id| id.0.as_str()).collect();
    sorted.sort_unstable();
    format!("{prefix}:{:?}", (sorted, target))
}
