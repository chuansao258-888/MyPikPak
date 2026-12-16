use std::collections::HashMap;

use mypikpak_domain::{
    drive::{EntryId, RenameOutcome},
    error::DomainError,
};

use crate::drive::{
    DriveService, RENAME_OPERATION,
    ledger::{LedgerEntry, LedgerOutcome},
};

use super::common::{validate_name, validate_request_id};

fn rename_digest(id: &EntryId, new_name: &str) -> String {
    format!("rename:{:?}", (id, new_name))
}

pub(in crate::drive) async fn rename_entry(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    id: EntryId,
    new_name: String,
) -> Result<RenameOutcome, DomainError> {
    let remote = service.raw_remote(RENAME_OPERATION)?;
    validate_request_id(request_id)?;
    validate_name(&new_name)?;
    let new_name = new_name.trim().to_owned();
    if id.0.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    let _write = service.write_gate.lock().await;
    let digest = rename_digest(&id, &new_name);
    let (epoch, account, replay) =
        service
            .session
            .with_committed_account(expected_session_id, None, |epoch, account| {
                let mut ledger = crate::shared::sync::lock(&service.ledger);
                ledger.select_session(expected_session_id);
                let replay = match ledger.lookup(request_id) {
                    Some(entry) if entry.digest != digest => {
                        return Err(DomainError::RequestConflict);
                    }
                    Some(entry) => Some(entry.outcome.clone()),
                    None => None,
                };
                Ok((epoch, account.clone(), replay))
            })?;
    if let Some(LedgerOutcome::Rename {
        response: Some(response),
        ..
    }) = replay
    {
        return Ok(response);
    }
    if matches!(replay, Some(LedgerOutcome::Rename { response: None, .. })) {
        return Err(DomainError::MutationUnknown);
    }
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
    let response = match remote.rename_entry(&account, &id, &new_name).await {
        Ok(response) => Some(response),
        Err(DomainError::MutationUnknown) => None,
        Err(other) => {
            service
                .session
                .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
            return Err(other);
        }
    };
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| {
            let mut ledger = crate::shared::sync::lock(&service.ledger);
            ledger.select_session(expected_session_id);
            let receipt = ledger.fresh_receipt();
            ledger.record(
                request_id,
                LedgerEntry {
                    digest,
                    receipt,
                    outcome: LedgerOutcome::Rename {
                        id,
                        new_name,
                        response: response.clone(),
                    },
                    captures: HashMap::new(),
                },
            );
            match response {
                Some(response) => Ok(response),
                None => Err(DomainError::MutationUnknown),
            }
        })
}
