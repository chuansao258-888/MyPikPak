//! Move drive entries into the trash.

use std::collections::HashMap;

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, MutationOutcome},
    error::DomainError,
};

use crate::drive::DriveService;

use crate::trash::{
    ledger::{Capture, TrashOutcome},
    views::TRASH_REMOVE_OPERATION,
};

use crate::trash::service::{
    TrashService, batch_digest, normalize_ids, unknown_items, validate_request_id,
};

impl TrashService {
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
                if timed_out || uncertain {
                    scope.bump();
                } else {
                    scope.apply_delta(succeeded);
                    if succeeded > 0 {
                        scope.rotate();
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
}

pub(in crate::trash) async fn capture_from_drive(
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
