use std::collections::HashMap;

use mypikpak_domain::{
    drive::{EntryId, FolderCreateOutcome},
    error::DomainError,
};

use crate::drive::{
    CREATE_FOLDER_OPERATION, DriveService,
    ledger::{LedgerEntry, LedgerOutcome},
};

use super::common::{validate_name, validate_request_id, validate_target};

fn create_digest(parent: &Option<EntryId>, name: &str) -> String {
    format!("create:{:?}", (parent, name))
}

pub(in crate::drive) async fn create_folder(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    parent: Option<EntryId>,
    name: String,
) -> Result<FolderCreateOutcome, DomainError> {
    let remote = service.raw_remote(CREATE_FOLDER_OPERATION)?;
    validate_request_id(request_id)?;
    validate_name(&name)?;
    let name = name.trim().to_owned();
    validate_target(&parent)?;
    let _write = service.write_gate.lock().await;
    let digest = create_digest(&parent, &name);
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
    if let Some(LedgerOutcome::Create {
        response: Some(response),
        ..
    }) = replay
    {
        return Ok(response);
    }
    if matches!(replay, Some(LedgerOutcome::Create { response: None, .. })) {
        return Err(DomainError::MutationUnknown);
    }
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
    let response = match remote.create_folder(&account, parent.as_ref(), &name).await {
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
                    outcome: LedgerOutcome::Create {
                        parent,
                        name,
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
