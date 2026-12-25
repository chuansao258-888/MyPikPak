use super::{Progress, Streak, in_parent, reconcile_request_entries};
use super::{Runner, reconcile_request};
use crate::library::organize::OrganizeMutationOutcome;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::library::{
    OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeRunStatus, OrganizeUndoLeftReason,
};
use std::collections::HashMap;
pub(in crate::library::organize) enum MutationResult {
    Outcome(Option<OrganizeMutationOutcome>),
    RequestError(DomainError),
    ReconcileError(DomainError),
}

impl Runner {
    pub(in crate::library::organize) async fn resolve_mutation(
        &self,
        request_id: &str,
        result: Result<OrganizeMutationOutcome, DomainError>,
    ) -> MutationResult {
        match result {
            Ok(OrganizeMutationOutcome::Unknown) | Err(DomainError::MutationUnknown) => {
                match reconcile_request(&self.cloud, &self.session, request_id).await {
                    Ok(outcome) => MutationResult::Outcome(outcome),
                    Err(error) => MutationResult::ReconcileError(error),
                }
            }
            Ok(outcome) => MutationResult::Outcome(Some(outcome)),
            Err(error) => MutationResult::RequestError(error),
        }
    }
}

impl Runner {
    // reuse-ignore: settles interrupted journal rows before either direction checks eligibility
    pub(in crate::library::organize) async fn recover_moves(
        &self,
        entries: &mut [OrganizeJournalEntry],
        indices: &[usize],
        status: OrganizeRunStatus,
        progress: &mut Progress,
        failures: &mut u32,
    ) -> Result<(), DomainError> {
        let mut receipts = HashMap::new();
        for &idx in indices {
            let entry = &entries[idx];
            if entry.is_folder_create
                || !matches!(
                    entry.outcome,
                    OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
                )
            {
                continue;
            }
            let mut confirmed = false;
            if let Some(id) = &entry.request_id {
                if !receipts.contains_key(id) {
                    receipts.insert(
                        id.clone(),
                        reconcile_request_entries(&self.cloud, &self.session, id).await?,
                    );
                }
                confirmed = receipts
                    .get(id)
                    .and_then(|rows| rows.as_ref())
                    .and_then(|rows| rows.iter().find(|row| row.entry_id == entry.entry_id))
                    .is_some_and(|row| {
                        matches!(row.outcome, OrganizeMutationOutcome::Succeeded { .. })
                    });
            }
            let (outcome, reason) = if confirmed {
                (
                    if entry.undo_request {
                        OrganizeEntryOutcome::Undone
                    } else {
                        OrganizeEntryOutcome::Moved
                    },
                    None,
                )
            } else if entry.request_id.is_none() {
                (OrganizeEntryOutcome::Planned, None)
            } else {
                let head = self.cloud.entry(&self.session, &entry.entry_id).await?;
                match head {
                    Some(head)
                        if in_parent(&head, &entry.parent_before) && head.name == entry.name =>
                    {
                        (
                            if entry.undo_request {
                                OrganizeEntryOutcome::Undone
                            } else {
                                OrganizeEntryOutcome::Planned
                            },
                            None,
                        )
                    }
                    Some(head)
                        if in_parent(&head, &entry.intended_parent) && head.name == entry.name =>
                    {
                        (OrganizeEntryOutcome::Moved, None)
                    }
                    head if entry.undo_request => (
                        OrganizeEntryOutcome::Moved,
                        Some(if head.is_some() {
                            OrganizeUndoLeftReason::MovedAgain
                        } else {
                            OrganizeUndoLeftReason::Gone
                        }),
                    ),
                    _ => (OrganizeEntryOutcome::SkippedChanged, None),
                }
            };
            if outcome == OrganizeEntryOutcome::Planned {
                entries[idx].request_id = None;
            }
            self.settle(
                entries,
                idx,
                outcome,
                reason,
                Streak::Hold,
                status,
                progress,
                failures,
            )
            .await?;
        }
        Ok(())
    }
}
