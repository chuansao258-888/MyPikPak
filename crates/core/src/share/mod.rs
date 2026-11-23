mod ports;
mod state;

use std::{
    collections::{HashSet, hash_map::RandomState},
    hash::BuildHasher,
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, DriveListQuery, EntryId, MutationOutcome, MutationReceiptId,
    },
    error::DomainError,
    session::AccountScope,
    share::{
        ConfirmationTicket, CreatedShare, ResolveOutcome, ShareDetail, ShareExpiration, ShareId,
        ShareListPage, ShareListQuery, ShareRecord, ShareStatus,
    },
};

use crate::{
    capability::CapabilityService,
    drive::{DriveService, ReconcileOutcome},
    session::SessionService,
};
pub use ports::{ShareFuture, ShareRemote};
pub use state::SavedShare;
use state::{Digest, Observation, Settlement, ShareState};

pub const SHARE_CREATE_OPERATION: &str = "share.create";
pub const SHARE_LIST_OPERATION: &str = "share.list";
pub const SHARE_GET_OPERATION: &str = "share.get";
pub const SHARE_UPDATE_OPERATION: &str = "share.update";
pub const SHARE_REVOKE_OPERATION: &str = "share.revoke";
pub const SHARE_RESOLVE_OPERATION: &str = "share.resolve";
pub const SHARE_SAVE_OPERATION: &str = "share.save";
pub const SHARE_OPERATIONS: [&str; 7] = [
    SHARE_CREATE_OPERATION,
    SHARE_LIST_OPERATION,
    SHARE_GET_OPERATION,
    SHARE_UPDATE_OPERATION,
    SHARE_REVOKE_OPERATION,
    SHARE_RESOLVE_OPERATION,
    SHARE_SAVE_OPERATION,
];
pub const SHARE_BATCH_MAX: usize = 128;
const OBSERVATION_MAX_PAGES: usize = 4097;

pub type TokenSource = Arc<dyn Fn() -> Option<String> + Send + Sync>;

pub struct ShareService {
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    drive: Arc<DriveService>,
    remote: Option<Arc<dyn ShareRemote>>,
    state: Mutex<ShareState>,
    token_source: TokenSource,
    write_gate: tokio::sync::Mutex<()>,
    digest_key: RandomState,
}

impl ShareService {
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        drive: Arc<DriveService>,
        remote: Option<Arc<dyn ShareRemote>>,
        token_source: TokenSource,
    ) -> Self {
        Self {
            capability,
            session,
            drive,
            remote,
            state: Mutex::default(),
            token_source,
            write_gate: tokio::sync::Mutex::default(),
            digest_key: RandomState::new(),
        }
    }

    fn remote(&self, operation: &str) -> Result<&dyn ShareRemote, DomainError> {
        self.capability.require_enabled(operation)?;
        self.remote
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)
    }

    fn scoped<T>(
        &self,
        session: &str,
        epoch: Option<u64>,
        action: impl FnOnce(u64, &AccountScope, &mut ShareState) -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        self.session
            .with_committed_account(session, epoch, |epoch, account| {
                let mut state = self.state.lock().unwrap();
                state.select(session);
                action(epoch, account, &mut state)
            })
    }

    pub fn clear_ended_session(&self) {
        let session = self.state.lock().unwrap().session.clone();
        if self
            .session
            .with_committed_account(&session, None, |_, _| Ok(()))
            .is_err()
        {
            let mut state = self.state.lock().unwrap();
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

    fn account(&self, session: &str) -> Result<(u64, AccountScope), DomainError> {
        self.scoped(session, None, |epoch, account, _| {
            Ok((epoch, account.clone()))
        })
    }

    fn replay(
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

    fn reserve(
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

    fn settle(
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

    pub async fn create(
        &self,
        session: &str,
        request: &str,
        ids: Vec<String>,
        expiration: ShareExpiration,
        password: bool,
    ) -> Result<CreatedShare, DomainError> {
        let remote = self.remote(SHARE_CREATE_OPERATION)?;
        let ids = normalize_ids(ids)?;
        validate_expiration(&expiration)?;
        let digest = Digest::Create(sorted(&ids), expiration.clone(), password);
        let ids: Vec<_> = ids.into_iter().map(EntryId).collect();
        let _write = self.write_gate.lock().await;
        let (epoch, account, previous) = self.replay(session, request, &digest)?;
        if let Some(Settlement::Created(created)) = previous {
            return Ok(created);
        }

        let mut names = Vec::with_capacity(ids.len());
        for id in &ids {
            match self.drive.get_entry(session, id).await {
                Ok(detail) => names.push(detail.entry.name),
                Err(DomainError::UnsupportedCapability) => break,
                Err(error) => return Err(error),
            }
        }
        let name = (names.len() == ids.len()).then(|| {
            names.sort_unstable();
            names.join("、")
        });
        let before = if let Ok(list) = self.remote(SHARE_LIST_OPERATION) {
            self.observe_shares(session, epoch, &account, list)
                .await?
                .map(|items| items.into_iter().map(|record| record.id).collect())
        } else {
            None
        };
        self.reserve(
            session,
            epoch,
            request,
            digest,
            Observation::Share {
                id: None,
                name,
                expiration: expiration.display_label(),
                before,
            },
        )?;
        let result = remote
            .create(&account, &ids, &expiration, password)
            .await
            .map(Settlement::Created);
        match self.settle(session, epoch, request, result)? {
            Settlement::Created(created) => Ok(created),
            _ => unreachable!("creation settles a created share"),
        }
    }

    pub async fn list(
        &self,
        session: &str,
        mut query: ShareListQuery,
    ) -> Result<ShareListPage, DomainError> {
        let remote = self.remote(SHARE_LIST_OPERATION)?;
        let reference = query.cursor.take();
        let (epoch, account, continuation) =
            self.scoped(session, None, |epoch, account, state| {
                let continuation = reference
                    .as_deref()
                    .map(|value| state.cursor(&query, value))
                    .transpose()?;
                Ok((epoch, account.clone(), continuation))
            })?;
        let scope = query.clone();
        let chain = continuation.map(|(id, upstream)| {
            query.cursor = Some(upstream);
            id
        });
        let result = remote.list(&account, &query).await;
        self.scoped(session, Some(epoch), |_, _, state| {
            if let Some(id) = chain {
                state.check_chain(id)?;
            }
            let mut page = result?;
            page.next_cursor = page
                .next_cursor
                .map(|upstream| state.next(scope, chain, upstream))
                .transpose()?;
            Ok(page)
        })
    }

    pub async fn get(&self, session: &str, id: ShareId) -> Result<ShareDetail, DomainError> {
        let remote = self.remote(SHARE_GET_OPERATION)?;
        validate_text(&id.0)?;
        let (epoch, account) = self.account(session)?;
        let result = remote.get(&account, &id).await;
        self.scoped(session, Some(epoch), |_, _, _| result)
    }

    pub async fn update(
        &self,
        session: &str,
        request: &str,
        id: ShareId,
        expiration: ShareExpiration,
    ) -> Result<ShareRecord, DomainError> {
        let remote = self.remote(SHARE_UPDATE_OPERATION)?;
        validate_text(&id.0)?;
        validate_expiration(&expiration)?;
        let digest = Digest::Update(id.clone(), expiration.clone());
        let _write = self.write_gate.lock().await;
        let (epoch, account, previous) = self.replay(session, request, &digest)?;
        if let Some(Settlement::Updated(record)) = previous {
            return Ok(record);
        }
        self.reserve(
            session,
            epoch,
            request,
            digest,
            Observation::Share {
                id: Some(id.clone()),
                name: None,
                expiration: expiration.display_label(),
                before: None,
            },
        )?;
        let result = remote
            .update(&account, &id, &expiration)
            .await
            .map(|detail| Settlement::Updated(detail.record));
        match self.settle(session, epoch, request, result)? {
            Settlement::Updated(record) => Ok(record),
            _ => unreachable!("update settles a share record"),
        }
    }

    pub fn issue_revoke_confirmation(
        &self,
        session: &str,
        ids: Vec<String>,
    ) -> Result<ConfirmationTicket, DomainError> {
        let share_ids: Vec<_> = sorted(&normalize_ids(ids)?)
            .into_iter()
            .map(ShareId)
            .collect();
        self.scoped(session, None, |_, _, state| {
            let token = (self.token_source)().ok_or(DomainError::StorageFailed)?;
            state.issue(token.clone(), share_ids.clone())?;
            Ok(ConfirmationTicket { token, share_ids })
        })
    }

    pub async fn revoke(
        &self,
        session: &str,
        token: &str,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let _write = self.write_gate.lock().await;
        let (epoch, account, ids) = self
            .scoped(session, None, |epoch, account, state| {
                Ok((epoch, account.clone(), state.consume(token)?))
            })
            .map_err(|_| DomainError::ConfirmationInvalidated)?;
        let remote = self.remote(SHARE_REVOKE_OPERATION)?;
        let result = remote.revoke(&account, &ids).await;
        self.scoped(session, Some(epoch), |_, _, state| {
            let items = match result {
                Ok(items) => items,
                Err(DomainError::MutationUnknown) => ids
                    .into_iter()
                    .map(|id| batch_item(EntryId(id.0), String::new(), MutationOutcome::Unknown))
                    .collect(),
                Err(error) => return Err(error),
            };
            Ok(state.record_revoke(items))
        })
    }

    pub async fn resolve(
        &self,
        session: &str,
        code: &str,
        passcode: Option<&str>,
    ) -> Result<ResolveOutcome, DomainError> {
        let remote = self.remote(SHARE_RESOLVE_OPERATION)?;
        let code = normalize_code(code)?;
        validate_passcode(passcode)?;
        let (epoch, account) = self.account(session)?;
        let result = remote.resolve(&account, code, passcode).await;
        self.scoped(session, Some(epoch), |_, _, _| result)
    }

    pub async fn save(
        &self,
        session: &str,
        request: &str,
        code: &str,
        passcode: Option<&str>,
        ids: Vec<String>,
        target: Option<EntryId>,
    ) -> Result<SavedShare, DomainError> {
        let remote = self.remote(SHARE_SAVE_OPERATION)?;
        let code = normalize_code(code)?;
        validate_passcode(passcode)?;
        let ids = normalize_ids(ids)?;
        if let Some(id) = &target {
            validate_text(&id.0)?;
        }
        let digest = Digest::Save(
            sorted(&ids),
            target.clone(),
            self.digest_key.hash_one((code, passcode)),
        );
        let _write = self.write_gate.lock().await;
        let (epoch, account, previous) = self.replay(session, request, &digest)?;
        if let Some(Settlement::Saved(saved)) = previous {
            return Ok(saved);
        }

        let snapshot = if let Ok(resolver) = self.remote(SHARE_RESOLVE_OPERATION) {
            let resolved = resolver.resolve(&account, code, passcode).await;
            self.scoped(session, Some(epoch), |_, _, _| match resolved? {
                ResolveOutcome::Ok(snapshot) => Ok(Some(snapshot)),
                ResolveOutcome::PasscodeRequired => Err(DomainError::PasscodeRequired),
                ResolveOutcome::Unavailable { .. } => Err(DomainError::ShareNotFound),
            })?
        } else {
            None
        };
        let mut items = Vec::with_capacity(ids.len());
        for id in &ids {
            let name = match &snapshot {
                Some(snapshot) => snapshot
                    .items
                    .iter()
                    .find(|item| &item.id == id)
                    .ok_or(DomainError::InvalidInput)?
                    .name
                    .clone(),
                None => String::new(),
            };
            items.push(batch_item(
                EntryId(id.clone()),
                name,
                MutationOutcome::Unknown,
            ));
        }
        let target_label = if let Some(id) = &target {
            match self.drive.get_entry(session, id).await {
                Ok(detail) if detail.entry.kind == mypikpak_domain::drive::EntryKind::Folder => {
                    detail
                        .location_path
                        .into_iter()
                        .map(|ancestor| ancestor.name)
                        .chain([detail.entry.name])
                        .collect::<Vec<_>>()
                        .join(" / ")
                }
                Ok(_) => return Err(DomainError::InvalidInput),
                Err(DomainError::UnsupportedCapability) => "所选文件夹".into(),
                Err(error) => return Err(error),
            }
        } else {
            "我的云盘".into()
        };
        let before = self
            .observe_target(session, epoch, target.clone())
            .await?
            .map(|entries| entries.into_iter().map(|entry| entry.id).collect());
        let receipt = self.reserve(
            session,
            epoch,
            request,
            digest,
            Observation::Save {
                target: target.clone(),
                before,
                items,
            },
        )?;
        let result = remote
            .save(&account, code, passcode, &ids, target.as_ref())
            .await
            .map(|mut results| {
                for item in &mut results {
                    if item.outcome == MutationOutcome::Unknown {
                        item.receipt = Some(receipt.clone());
                    }
                }
                Settlement::Saved(SavedShare {
                    results,
                    target_label,
                })
            });
        match self.settle(session, epoch, request, result)? {
            Settlement::Saved(saved) => Ok(saved),
            _ => unreachable!("save settles item results"),
        }
    }

    pub async fn reconcile(
        &self,
        session: &str,
        receipt: MutationReceiptId,
    ) -> Result<ReconcileOutcome, DomainError> {
        let _write = self.write_gate.lock().await;
        let (epoch, account, entry) = self
            .scoped(session, None, |epoch, account, state| {
                let entry = state
                    .receipt(&receipt)
                    .cloned()
                    .ok_or(DomainError::OperationNotFound)?;
                Ok((epoch, account.clone(), entry))
            })
            .map_err(|error| {
                if error == DomainError::SessionChanged {
                    DomainError::OperationNotFound
                } else {
                    error
                }
            })?;
        let outcome = match (entry.result, entry.observation) {
            (
                Err(DomainError::MutationUnknown),
                Observation::Share {
                    id,
                    name,
                    expiration,
                    before,
                },
            ) => {
                let records = self
                    .observe_shares(session, epoch, &account, self.remote(SHARE_LIST_OPERATION)?)
                    .await?;
                let mut item = batch_item(
                    EntryId(id.as_ref().map(|id| id.0.clone()).unwrap_or_default()),
                    name.clone().unwrap_or_default(),
                    MutationOutcome::Unknown,
                );
                if let Some(records) = records
                    && (id.is_some() || (name.is_some() && before.is_some()))
                {
                    let candidates: Vec<_> = records
                        .into_iter()
                        .filter(|record| {
                            let matches_identity = if let Some(id) = &id {
                                *id == record.id
                            } else {
                                Some(&record.name) == name.as_ref()
                                    && !before.as_ref().unwrap().contains(&record.id)
                            };
                            matches_identity
                                && record.status == ShareStatus::Active
                                && record.expiration_display_label.as_ref() == Some(&expiration)
                        })
                        .collect();
                    match candidates.as_slice() {
                        [record] => {
                            item = batch_item(
                                EntryId(record.id.0.clone()),
                                record.name.clone(),
                                MutationOutcome::Succeeded,
                            )
                        }
                        [] => item.outcome = MutationOutcome::Failed,
                        _ => {}
                    }
                }
                if item.outcome == MutationOutcome::Unknown {
                    item.receipt = Some(receipt);
                }
                reconcile_results(vec![item])
            }
            (
                result,
                Observation::Save {
                    target,
                    before,
                    mut items,
                },
            ) => {
                match result {
                    Ok(Settlement::Saved(saved)) => items = saved.results,
                    Err(DomainError::MutationUnknown) => {}
                    _ => return Err(DomainError::OperationNotFound),
                }
                if !items
                    .iter()
                    .any(|item| item.outcome == MutationOutcome::Unknown)
                {
                    return Err(DomainError::OperationNotFound);
                }
                let observed = self.observe_target(session, epoch, target).await?;
                let original = items.clone();
                for item in &mut items {
                    if item.outcome != MutationOutcome::Unknown {
                        continue;
                    }
                    if let (Some(observed), Some(before)) = (&observed, &before)
                        && !item.name.is_empty()
                    {
                        let matches = observed
                            .iter()
                            .filter(|entry| !before.contains(&entry.id) && entry.name == item.name)
                            .count();
                        let same_name = original
                            .iter()
                            .filter(|other| other.name == item.name)
                            .count();
                        item.outcome = match (matches, same_name) {
                            (0, _) => MutationOutcome::Failed,
                            (1, 1) => MutationOutcome::Succeeded,
                            _ => MutationOutcome::Unknown,
                        };
                    }
                    item.receipt =
                        (item.outcome == MutationOutcome::Unknown).then(|| receipt.clone());
                }
                reconcile_results(items)
            }
            (Err(DomainError::MutationUnknown), Observation::Revoke(mut items)) => {
                let records = self
                    .observe_shares(session, epoch, &account, self.remote(SHARE_LIST_OPERATION)?)
                    .await?;
                for item in &mut items {
                    if item.outcome != MutationOutcome::Unknown {
                        continue;
                    }
                    if let Some(record) = records.as_ref().and_then(|records| {
                        records.iter().find(|record| record.id.0 == item.entry_id.0)
                    }) {
                        item.name = record.name.clone();
                        item.outcome = match record.status {
                            ShareStatus::Revoked => MutationOutcome::Succeeded,
                            ShareStatus::Active => MutationOutcome::Failed,
                            ShareStatus::Expired => MutationOutcome::Unknown,
                        };
                    }
                    item.receipt =
                        (item.outcome == MutationOutcome::Unknown).then(|| receipt.clone());
                }
                reconcile_results(items)
            }
            _ => return Err(DomainError::OperationNotFound),
        };
        self.scoped(session, Some(epoch), |_, _, _| Ok(outcome))
    }

    async fn observe_shares(
        &self,
        session: &str,
        epoch: u64,
        account: &AccountScope,
        remote: &dyn ShareRemote,
    ) -> Result<Option<Vec<ShareRecord>>, DomainError> {
        let mut query = ShareListQuery {
            cursor: None,
            filter: Default::default(),
            sort: Default::default(),
        };
        let mut seen = HashSet::new();
        let mut records = Vec::new();
        let mut ids = HashSet::new();
        for _ in 0..OBSERVATION_MAX_PAGES {
            self.scoped(session, Some(epoch), |_, _, _| Ok(()))?;
            let page = remote.list(account, &query).await;
            self.scoped(session, Some(epoch), |_, _, _| Ok(()))?;
            let Ok(page) = page else {
                return Ok(None);
            };
            for record in page.items {
                if !ids.insert(record.id.clone()) {
                    return Ok(None);
                }
                records.push(record);
            }
            match page.next_cursor {
                Some(cursor)
                    if !cursor.trim().is_empty()
                        && cursor.len() <= 4096
                        && seen.insert(cursor.clone()) =>
                {
                    query.cursor = Some(cursor)
                }
                None => return Ok(Some(records)),
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    async fn observe_target(
        &self,
        session: &str,
        epoch: u64,
        target: Option<EntryId>,
    ) -> Result<Option<Vec<DriveEntry>>, DomainError> {
        let mut query = DriveListQuery {
            parent_id: target,
            ..Default::default()
        };
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        for _ in 0..OBSERVATION_MAX_PAGES {
            self.scoped(session, Some(epoch), |_, _, _| Ok(()))?;
            let page = self.drive.list_directory(session, query.clone()).await;
            self.scoped(session, Some(epoch), |_, _, _| Ok(()))?;
            let Ok(page) = page else {
                return Ok(None);
            };
            entries.extend(page.items);
            match page.next_cursor {
                Some(cursor) if seen.insert(cursor.clone()) => query.cursor = Some(cursor),
                None => return Ok(Some(entries)),
                _ => return Ok(None),
            }
        }
        Ok(None)
    }
}

fn validate_text(value: &str) -> Result<(), DomainError> {
    if value.trim().is_empty() || value.len() > 4096 || value.chars().any(char::is_control) {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

fn normalize_code(value: &str) -> Result<&str, DomainError> {
    let code = value.trim();
    if code.is_empty()
        || code.len() > 128
        || !code
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(DomainError::InvalidInput);
    }
    Ok(code)
}

fn validate_passcode(passcode: Option<&str>) -> Result<(), DomainError> {
    if let Some(value) = passcode {
        validate_text(value)?;
    }
    Ok(())
}

fn validate_expiration(expiration: &ShareExpiration) -> Result<(), DomainError> {
    expiration
        .valid()
        .then_some(())
        .ok_or(DomainError::InvalidInput)
}

fn normalize_ids(ids: Vec<String>) -> Result<Vec<String>, DomainError> {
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

fn sorted(values: &[String]) -> Vec<String> {
    let mut values = values.to_vec();
    values.sort_unstable();
    values
}

fn batch_item(entry_id: EntryId, name: String, outcome: MutationOutcome) -> BatchItemResult {
    BatchItemResult {
        entry_id,
        name,
        outcome,
        final_name: None,
        code: None,
        receipt: None,
    }
}

fn reconcile_results(results: Vec<BatchItemResult>) -> ReconcileOutcome {
    if results
        .iter()
        .any(|item| item.outcome == MutationOutcome::Unknown)
    {
        ReconcileOutcome::Unresolved { results }
    } else {
        ReconcileOutcome::Resolved { results }
    }
}
