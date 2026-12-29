//! Share-code resolution and reconciliation of uncertain outcomes.

use mypikpak_domain::{
    drive::{DrivePage, EntryId, MutationOutcome, MutationReceiptId},
    error::DomainError,
    share::ShareStatus,
};

use crate::drive::ReconcileOutcome;

use crate::share::{
    state::{Observation, ResolvedShare, Settlement},
    views::{SHARE_BROWSE_OPERATION, SHARE_LIST_OPERATION, SHARE_RESOLVE_OPERATION},
};

use crate::share::service::{
    ShareService, batch_item, normalize_code, reconcile_results, validate_passcode,
};

impl ShareService {
    pub async fn resolve(
        &self,
        session: &str,
        code: &str,
        passcode: Option<&str>,
    ) -> Result<ResolvedShare, DomainError> {
        let remote = self.remote(SHARE_RESOLVE_OPERATION)?;
        let code = normalize_code(code)?;
        validate_passcode(passcode)?;
        let (epoch, account) = self.account(session)?;
        let result = remote.resolve(&account, &code, passcode).await;
        self.scoped(session, Some(epoch), |_, _, _| {
            result.map(|outcome| ResolvedShare {
                share_code: code,
                outcome,
            })
        })
    }

    pub async fn browse(
        &self,
        session: &str,
        handle: &str,
        parent: Option<&EntryId>,
        cursor: Option<&str>,
    ) -> Result<DrivePage, DomainError> {
        let remote = self.remote(SHARE_BROWSE_OPERATION)?;
        if handle.is_empty() || handle.contains(':') {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account(session)?;
        let result = remote.browse(&account, handle, parent, cursor).await;
        self.scoped(session, Some(epoch), |_, _, _| result)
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
                                let before = before.as_deref();
                                Some(&record.name) == name.as_ref()
                                    && before.is_some_and(|before| !before.contains(&record.id))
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
            (result, Observation::Save { before, mut items }) => {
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
                let observed = self.observe_landing(session, epoch).await?;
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
                            ShareStatus::Revoked | ShareStatus::Deleted => {
                                MutationOutcome::Succeeded
                            }
                            ShareStatus::Active => MutationOutcome::Failed,
                            _ => MutationOutcome::Unknown,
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
}
