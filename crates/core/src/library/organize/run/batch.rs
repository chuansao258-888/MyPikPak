use super::{Runner, new_request_id, reconcile_request_entries};
use crate::library::organize::{OrganizeCloudEntry, OrganizeMutationOutcome};
use mypikpak_domain::{
    error::DomainError,
    library::{OrganizeEntryOutcome, OrganizeJournalEntry},
};
use std::collections::HashMap;
pub(in crate::library::organize) struct MoveBatch {
    pub(in crate::library::organize) source: String,
    pub(in crate::library::organize) target: String,
    pub(in crate::library::organize) items: Vec<(usize, OrganizeCloudEntry)>,
}

pub(in crate::library::organize) fn add_batch(
    batches: &mut Vec<MoveBatch>,
    source: String,
    target: String,
    idx: usize,
    head: OrganizeCloudEntry,
) {
    if let Some(batch) = batches.iter_mut().find(|batch| {
        batch.source == source
            && batch.target == target
            && batch.items.len() < crate::limits::LIBRARY_ORGANIZE_MOVE_BATCH
    }) {
        batch.items.push((idx, head));
    } else {
        batches.push(MoveBatch {
            source,
            target,
            items: vec![(idx, head)],
        });
    }
}

impl Runner {
    // reuse-ignore: dispatches and reconciles a batch before either direction interprets it
    pub(in crate::library::organize) async fn dispatch_batch(
        &self,
        entries: &mut [OrganizeJournalEntry],
        batch: &MoveBatch,
        target_head: Option<&OrganizeCloudEntry>,
        undo: bool,
        user_write_version: Option<u64>,
    ) -> Result<Result<HashMap<String, OrganizeMutationOutcome>, DomainError>, DomainError> {
        let request_id =
            new_request_id(&self.run.run_id, entries[batch.items[0].0].seq, self.now());
        let now = self.now();
        let mut pending_entries = Vec::with_capacity(batch.items.len());
        for (idx, _) in &batch.items {
            entries[*idx].request_id = Some(request_id.clone());
            entries[*idx].outcome = OrganizeEntryOutcome::Pending;
            entries[*idx].undo_request = undo;
            entries[*idx].updated_at = now;
            pending_entries.push(entries[*idx].clone());
        }
        self.save_entries(&pending_entries).await?;
        let heads: Vec<OrganizeCloudEntry> =
            batch.items.iter().map(|(_, head)| head.clone()).collect();
        let result = self
            .cloud
            .move_entries(
                &self.session,
                &request_id,
                &heads,
                &batch.target,
                target_head,
                user_write_version,
            )
            .await;
        match result {
            Ok(results) => {
                let mut by_id: HashMap<String, OrganizeMutationOutcome> = results
                    .into_iter()
                    .map(|result| (result.entry_id, result.outcome))
                    .collect();
                if by_id
                    .values()
                    .any(|outcome| matches!(outcome, OrganizeMutationOutcome::Unknown))
                    || by_id.len() < batch.items.len()
                {
                    match reconcile_request_entries(&self.cloud, &self.session, &request_id).await {
                        Ok(Some(reconciled)) => {
                            for result in reconciled {
                                by_id.insert(result.entry_id, result.outcome);
                            }
                        }
                        Ok(None) => {}
                        Err(error) => return Err(error),
                    }
                }
                Ok(Ok(by_id))
            }
            Err(error) => Ok(Err(error)),
        }
    }
}
