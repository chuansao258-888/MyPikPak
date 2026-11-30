//! Confirmation tokens plus permanent delete and empty-all flows.

use std::{collections::HashMap, sync::Arc};

use mypikpak_domain::{
    drive::MutationOutcome,
    error::DomainError,
    trash::{ConfirmationScope, ConfirmationTicket},
};

use crate::trash::{
    ledger::TrashOutcome,
    views::{
        DeleteOutcome, EmptyResult, TRASH_EMPTY_OPERATION, TRASH_LIST_OPERATION,
        TRASH_PURGE_OPERATION,
    },
};

use crate::trash::service::{
    IssuedToken, ScopeState, TrashService, capture_from_trash, normalize_ids, trash_id_set,
    unknown_items,
};

impl TrashService {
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
                        if uncertain {
                            scope.bump();
                        } else {
                            scope.apply_delta(-succeeded);
                            if succeeded > 0 {
                                scope.rotate();
                            }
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
                // PV-13: an unknown provider count falls back to the bound
                // scope count verified just before the empty; a non-empty
                // empty always bumps the scope epoch.
                let count = outcome
                    .deleted_total_count
                    .unwrap_or(bound_ids.len() as u64);
                self.settle(
                    expected_session_id,
                    epoch,
                    confirmation_token,
                    format!("empty|{confirmation_token}"),
                    TrashOutcome::Empty,
                    HashMap::new(),
                    move |scope| {
                        if count > 0 {
                            scope.bump();
                        }
                        scope.note_discovered(0);
                    },
                )?;
                let snapshot = self.scope.lock().unwrap().snapshot();
                Ok(EmptyResult {
                    deleted_total_count: count,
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
                            self.scope.lock().unwrap().bump();
                        }
                        Ok(())
                    })?;
                Err(other)
            }
        }
    }
}
