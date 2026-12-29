//! ShareService composition root: session fences, replay ledger and shared validators.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, MutationOutcome, MutationReceiptId},
    error::DomainError,
    session::AccountScope,
    share::ShareExpiration,
    time::CalendarDate,
};

use crate::{capability::CapabilityService, drive::DriveService, session::SessionService};

use crate::drive::ReconcileOutcome;

use crate::share::{
    ports::{ShareClock, ShareRemote},
    state::{Digest, Observation, Settlement, ShareState},
    views::{SHARE_BATCH_MAX, SHARE_SAVE_MAX, TokenSource},
};

pub struct ShareService {
    pub(in crate::share) capability: Arc<CapabilityService>,
    pub(in crate::share) session: Arc<SessionService>,
    pub(in crate::share) drive: Arc<DriveService>,
    pub(in crate::share) remote: Option<Arc<dyn ShareRemote>>,
    pub(in crate::share) clock: Arc<dyn ShareClock>,
    pub(in crate::share) state: Mutex<ShareState>,
    pub(in crate::share) token_source: TokenSource,
    pub(in crate::share) write_gate: tokio::sync::Mutex<()>,
}

impl ShareService {
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        drive: Arc<DriveService>,
        remote: Option<Arc<dyn ShareRemote>>,
        token_source: TokenSource,
        clock: Arc<dyn ShareClock>,
    ) -> Self {
        Self {
            capability,
            session,
            drive,
            remote,
            clock,
            state: Mutex::default(),
            token_source,
            write_gate: tokio::sync::Mutex::default(),
        }
    }

    pub(in crate::share) fn remote(
        &self,
        operation: &str,
    ) -> Result<&dyn ShareRemote, DomainError> {
        self.capability.require_enabled(operation)?;
        self.remote
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)
    }

    pub(in crate::share) fn scoped<T>(
        &self,
        session: &str,
        epoch: Option<u64>,
        action: impl FnOnce(u64, &AccountScope, &mut ShareState) -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        self.session
            .with_committed_account(session, epoch, |epoch, account| {
                let mut state = crate::shared::sync::lock(&self.state);
                state.select(session);
                action(epoch, account, &mut state)
            })
    }

    pub fn clear_ended_session(&self) {
        let session = crate::shared::sync::lock(&self.state).session.clone();
        if self
            .session
            .with_committed_account(&session, None, |_, _| Ok(()))
            .is_err()
        {
            let mut state = crate::shared::sync::lock(&self.state);
            if state.session == session {
                state.select("");
            }
        }
    }

    pub fn with_current_session<T>(
        &self,
        session: &str,
        action: impl FnOnce() -> T,
    ) -> Result<T, DomainError> {
        self.scoped(session, None, |_, _, _| Ok(action()))
    }

    pub fn copy_creation_once(
        &self,
        session: &str,
        request: &str,
        copy: impl FnOnce() -> bool,
    ) -> Result<bool, DomainError> {
        self.scoped(session, None, |_, _, state| {
            state.copy_creation_once(request, copy)
        })
    }

    pub(in crate::share) fn account(
        &self,
        session: &str,
    ) -> Result<(u64, AccountScope), DomainError> {
        self.scoped(session, None, |epoch, account, _| {
            Ok((epoch, account.clone()))
        })
    }

    pub(in crate::share) fn replay(
        &self,
        session: &str,
        request: &str,
        digest: &Digest,
    ) -> Result<(u64, AccountScope, Option<Settlement>), DomainError> {
        validate_text(request)?;
        self.scoped(session, None, |epoch, account, state| {
            let previous = match state.lookup(request) {
                Some(entry) if entry.digest != *digest => return Err(DomainError::RequestConflict),
                Some(entry) => Some(entry.result.clone()?),
                None => None,
            };
            Ok((epoch, account.clone(), previous))
        })
    }

    pub(in crate::share) fn reserve(
        &self,
        session: &str,
        epoch: u64,
        request: &str,
        digest: Digest,
        observation: Observation,
    ) -> Result<MutationReceiptId, DomainError> {
        self.scoped(session, Some(epoch), |_, _, state| {
            Ok(state.reserve(request, digest, observation))
        })
    }

    pub(in crate::share) fn settle(
        &self,
        session: &str,
        epoch: u64,
        request: &str,
        result: Result<Settlement, DomainError>,
    ) -> Result<Settlement, DomainError> {
        self.scoped(session, Some(epoch), |_, _, state| {
            state.settle(request, result.clone());
            result
        })
    }

    pub fn pending_receipt(
        &self,
        session: &str,
        request: &str,
    ) -> Result<MutationReceiptId, DomainError> {
        self.scoped(session, None, |_, _, state| {
            state
                .lookup(request)
                .map(|entry| entry.receipt.clone())
                .ok_or(DomainError::OperationNotFound)
        })
    }
}
pub(in crate::share) fn validate_text(value: &str) -> Result<(), DomainError> {
    if value.trim().is_empty() || value.len() > 4096 || value.chars().any(char::is_control) {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

pub(in crate::share) fn normalize_code(value: &str) -> Result<String, DomainError> {
    crate::clipboard::normalize_share_code(value).ok_or(DomainError::InvalidInput)
}

pub(in crate::share) fn validate_passcode(passcode: Option<&str>) -> Result<(), DomainError> {
    if let Some(value) = passcode {
        validate_text(value)?;
    }
    Ok(())
}

pub(in crate::share) fn validate_expiration(
    expiration: &ShareExpiration,
    today: CalendarDate,
) -> Result<(), DomainError> {
    expiration
        .valid_on(today)
        .then_some(())
        .ok_or(DomainError::InvalidInput)
}

pub(in crate::share) fn normalize_ids(ids: Vec<String>) -> Result<Vec<String>, DomainError> {
    let mut seen = HashSet::new();
    let mut normalized = Vec::new();
    for id in ids {
        validate_text(&id)?;
        if seen.insert(id.clone()) {
            normalized.push(id);
        }
    }
    if normalized.is_empty() || normalized.len() > SHARE_BATCH_MAX {
        return Err(DomainError::InvalidInput);
    }
    Ok(normalized)
}

pub(in crate::share) fn normalize_save_ids(
    ids: Vec<String>,
    item_names: Option<Vec<String>>,
) -> Result<(Vec<String>, Vec<Option<String>>), DomainError> {
    let names = match item_names {
        Some(names) => {
            if names.len() != ids.len() {
                return Err(DomainError::InvalidInput);
            }
            Some(names)
        }
        None => None,
    };
    let mut seen = HashSet::new();
    let mut normalized_ids = Vec::new();
    let mut normalized_names = Vec::new();
    for (index, id) in ids.into_iter().enumerate() {
        validate_text(&id)?;
        if seen.insert(id.clone()) {
            normalized_ids.push(id);
            normalized_names.push(
                // A name only helps to find the new entry; an odd one never refuses the save.
                names
                    .as_ref()
                    .map(|list| list[index].clone())
                    .filter(|name| validate_text(name).is_ok()),
            );
        }
    }
    if normalized_ids.is_empty() || normalized_ids.len() > SHARE_SAVE_MAX {
        return Err(DomainError::InvalidInput);
    }
    Ok((normalized_ids, normalized_names))
}

pub(in crate::share) fn sorted(values: &[String]) -> Vec<String> {
    let mut values = values.to_vec();
    values.sort_unstable();
    values
}

pub(in crate::share) fn batch_item(
    entry_id: EntryId,
    name: String,
    outcome: MutationOutcome,
) -> BatchItemResult {
    BatchItemResult {
        entry_id,
        name,
        outcome,
        final_name: None,
        code: None,
        receipt: None,
    }
}

pub(in crate::share) fn reconcile_results(results: Vec<BatchItemResult>) -> ReconcileOutcome {
    if results
        .iter()
        .any(|item| item.outcome == MutationOutcome::Unknown)
    {
        ReconcileOutcome::Unresolved { results }
    } else {
        ReconcileOutcome::Resolved { results }
    }
}
