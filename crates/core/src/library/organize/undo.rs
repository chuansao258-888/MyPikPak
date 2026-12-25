use std::collections::HashMap;
use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeProgressEvent, OrganizeRunStatus,
        OrganizeUndoLeft, OrganizeUndoLeftReason, OrganizeUndoResult,
    },
};
use tokio::sync::mpsc::UnboundedSender;

use super::run::{
    Direction, EntryRead, GroupEnd, Progress, Runner, Streak, TargetHead, group_end_for_error,
    in_parent, load_runs, new_request_id, reconcile_request, reconcile_request_entries,
    target_head,
};
use super::{ActiveRun, OrganizeCloud, OrganizeCloudEntry, OrganizeMutationOutcome};
use crate::library::LibraryService;

struct UndoMoveBatch {
    source: String,
    target: String,
    items: Vec<(usize, OrganizeCloudEntry)>,
}

// reuse-ignore: undo batch accumulator; forward accumulates its own MoveBatch type
fn add_undo_batch(
    batches: &mut Vec<UndoMoveBatch>,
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
        batches.push(UndoMoveBatch {
            source,
            target,
            items: vec![(idx, head)],
        });
    }
}

pub(super) fn undo_result(entries: &[OrganizeJournalEntry]) -> OrganizeUndoResult {
    let mut result = OrganizeUndoResult::default();
    for entry in entries {
        if entry.outcome == OrganizeEntryOutcome::Undone {
            if entry.is_folder_create {
                result.trashed_folders = result.trashed_folders.saturating_add(1);
            } else {
                result.restored = result.restored.saturating_add(1);
            }
        }
        if let Some(reason) = entry.undo_left_reason {
            result.left.push(OrganizeUndoLeft {
                entry_id: entry.entry_id.clone(),
                name: entry.name.clone(),
                reason,
            });
        }
    }
    result
}

impl Runner {
    // reuse-ignore: undo folder row pass under the write lock; undo_file batches the files
    #[allow(clippy::too_many_arguments)]
    async fn undo_folder_entry(
        &self,
        entries: &mut [OrganizeJournalEntry],
        idx: usize,
        progress: &mut Progress,
        failures: &mut u32,
    ) -> Result<Option<GroupEnd>, DomainError> {
        let outcome = entries[idx].outcome;
        if !matches!(
            outcome,
            OrganizeEntryOutcome::Moved
                | OrganizeEntryOutcome::Pending
                | OrganizeEntryOutcome::Unknown
        ) {
            return Ok(None);
        }
        let name = entries[idx].name.clone();
        let mut folder_id = entries[idx].made_folder.clone();
        if folder_id.is_none()
            && matches!(
                outcome,
                OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
            )
            && let Some(request_id) = entries[idx].request_id.clone()
        {
            let mut try_reuse = false;
            match reconcile_request(&self.cloud, &self.session, &request_id).await {
                Ok(Some(OrganizeMutationOutcome::Succeeded {
                    entry_id: Some(id), ..
                })) => {
                    folder_id = Some(id.clone());
                    entries[idx].made_folder = Some(id);
                    entries[idx].outcome = OrganizeEntryOutcome::Moved;
                    entries[idx].updated_at = self.now();
                    let entry = entries[idx].clone();
                    self.save_entry(&entry).await?;
                }
                Ok(Some(OrganizeMutationOutcome::Failed)) => {
                    // ORG2-6: the folder was never made, so nothing was trashed.
                    self.settle(
                        entries,
                        idx,
                        OrganizeEntryOutcome::Moved,
                        Some(OrganizeUndoLeftReason::Gone),
                        Streak::Hold,
                        OrganizeRunStatus::Undoing,
                        progress,
                        failures,
                    )
                    .await?;
                    return Ok(None);
                }
                Ok(_) => try_reuse = true,
                Err(error) => {
                    if let Some(end) = group_end_for_error(&error) {
                        return Ok(Some(end));
                    }
                    try_reuse = true;
                }
            }
            if try_reuse {
                match self.reuse_folder(&name).await {
                    Ok(Some(id)) => {
                        folder_id = Some(id.clone());
                        entries[idx].made_folder = Some(id);
                        entries[idx].outcome = OrganizeEntryOutcome::Moved;
                        entries[idx].updated_at = self.now();
                        let entry = entries[idx].clone();
                        self.save_entry(&entry).await?;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        if let Some(end) = group_end_for_error(&error) {
                            return Ok(Some(end));
                        }
                    }
                }
            }
        }
        let Some(folder_id) = folder_id else {
            // ORG2-6: a folder that cannot be found was not trashed.
            self.settle(
                entries,
                idx,
                OrganizeEntryOutcome::Moved,
                Some(OrganizeUndoLeftReason::Gone),
                Streak::Hold,
                OrganizeRunStatus::Undoing,
                progress,
                failures,
            )
            .await?;
            return Ok(None);
        };
        let was_pending = matches!(
            entries[idx].outcome,
            OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
        );
        match self.cloud.list_live(&self.session, &folder_id).await {
            Err(DomainError::DriveNotFound) => {
                if was_pending {
                    self.settle(
                        entries,
                        idx,
                        OrganizeEntryOutcome::Undone,
                        None,
                        Streak::Reset,
                        OrganizeRunStatus::Undoing,
                        progress,
                        failures,
                    )
                    .await?;
                } else {
                    // ORG2-6: gone before any trash request: left, not trashed.
                    self.settle(
                        entries,
                        idx,
                        OrganizeEntryOutcome::Moved,
                        Some(OrganizeUndoLeftReason::Gone),
                        Streak::Hold,
                        OrganizeRunStatus::Undoing,
                        progress,
                        failures,
                    )
                    .await?;
                }
                return Ok(None);
            }
            Err(error) => {
                if let Some(end) = group_end_for_error(&error) {
                    return Ok(Some(end));
                }
                self.settle(
                    entries,
                    idx,
                    OrganizeEntryOutcome::Moved,
                    Some(OrganizeUndoLeftReason::Failed),
                    Streak::Count,
                    OrganizeRunStatus::Undoing,
                    progress,
                    failures,
                )
                .await?;
                if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                    return Ok(Some(GroupEnd::Stop("too_many_failures".to_owned())));
                }
                return Ok(None);
            }
            Ok(live) => {
                if !live.is_empty() {
                    self.settle(
                        entries,
                        idx,
                        OrganizeEntryOutcome::Moved,
                        Some(OrganizeUndoLeftReason::NotEmpty),
                        Streak::Hold,
                        OrganizeRunStatus::Undoing,
                        progress,
                        failures,
                    )
                    .await?;
                    return Ok(None);
                }
            }
        }
        let request_id = new_request_id(&self.run.run_id, entries[idx].seq, self.now());
        entries[idx].request_id = Some(request_id.clone());
        entries[idx].outcome = OrganizeEntryOutcome::Pending;
        entries[idx].undo_left_reason = None;
        entries[idx].updated_at = self.now();
        let pending = entries[idx].clone();
        self.save_entry(&pending).await?;
        let response = self
            .cloud
            .trash_entry(&self.session, &request_id, &folder_id)
            .await;
        match response {
            Ok(OrganizeMutationOutcome::Unknown) | Err(DomainError::MutationUnknown) => {
                match reconcile_request(&self.cloud, &self.session, &request_id).await {
                    Ok(Some(OrganizeMutationOutcome::Succeeded { .. })) => {
                        self.settle(
                            entries,
                            idx,
                            OrganizeEntryOutcome::Undone,
                            None,
                            Streak::Reset,
                            OrganizeRunStatus::Undoing,
                            progress,
                            failures,
                        )
                        .await?;
                    }
                    Ok(Some(OrganizeMutationOutcome::Failed)) => {
                        self.settle(
                            entries,
                            idx,
                            OrganizeEntryOutcome::Moved,
                            Some(OrganizeUndoLeftReason::Failed),
                            Streak::Count,
                            OrganizeRunStatus::Undoing,
                            progress,
                            failures,
                        )
                        .await?;
                        if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                            return Ok(Some(GroupEnd::Stop("too_many_failures".to_owned())));
                        }
                    }
                    Ok(Some(OrganizeMutationOutcome::Unknown)) | Ok(None) => {
                        match self.cloud.list_live(&self.session, &folder_id).await {
                            Err(DomainError::DriveNotFound) => {
                                self.settle(
                                    entries,
                                    idx,
                                    OrganizeEntryOutcome::Undone,
                                    None,
                                    Streak::Reset,
                                    OrganizeRunStatus::Undoing,
                                    progress,
                                    failures,
                                )
                                .await?;
                            }
                            Err(error) => {
                                if let Some(end) = group_end_for_error(&error) {
                                    return Ok(Some(end));
                                }
                                return Ok(Some(GroupEnd::Stop("outcome_unknown".to_owned())));
                            }
                            Ok(_) => {
                                return Ok(Some(GroupEnd::Stop("outcome_unknown".to_owned())));
                            }
                        }
                    }
                    Err(error) => {
                        if let Some(end) = group_end_for_error(&error) {
                            return Ok(Some(end));
                        }
                        return Ok(Some(GroupEnd::Stop("outcome_unknown".to_owned())));
                    }
                }
            }
            Ok(OrganizeMutationOutcome::Succeeded { .. }) => {
                self.settle(
                    entries,
                    idx,
                    OrganizeEntryOutcome::Undone,
                    None,
                    Streak::Reset,
                    OrganizeRunStatus::Undoing,
                    progress,
                    failures,
                )
                .await?;
            }
            Ok(OrganizeMutationOutcome::Failed) => {
                self.settle(
                    entries,
                    idx,
                    OrganizeEntryOutcome::Moved,
                    Some(OrganizeUndoLeftReason::Failed),
                    Streak::Count,
                    OrganizeRunStatus::Undoing,
                    progress,
                    failures,
                )
                .await?;
                if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                    return Ok(Some(GroupEnd::Stop("too_many_failures".to_owned())));
                }
            }
            Err(error) => {
                if let Some(end) = group_end_for_error(&error) {
                    return Ok(Some(end));
                }
                self.settle(
                    entries,
                    idx,
                    OrganizeEntryOutcome::Moved,
                    Some(OrganizeUndoLeftReason::Failed),
                    Streak::Count,
                    OrganizeRunStatus::Undoing,
                    progress,
                    failures,
                )
                .await?;
                if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                    return Ok(Some(GroupEnd::Stop("too_many_failures".to_owned())));
                }
            }
        }
        Ok(None)
    }

    // reuse-ignore: undo file batches; forward group runner batches the opposite direction
    #[allow(clippy::too_many_arguments)]
    async fn flush_undo_batches(
        &self,
        entries: &mut [OrganizeJournalEntry],
        batches: &mut Vec<UndoMoveBatch>,
        target_heads: &mut HashMap<String, TargetHead>,
        active: &ActiveRun,
        progress: &mut Progress,
        failures: &mut u32,
    ) -> Result<Option<GroupEnd>, DomainError> {
        let taken = std::mem::take(batches);
        for batch in taken {
            if let Some(end) = self.stop_or_refence(active) {
                return Ok(Some(end));
            }
            let all_files = batch.items.iter().all(|(_, head)| !head.folder);
            let target_head_entry =
                if all_files {
                    let state =
                        match target_head(&self.cloud, &self.session, &batch.target, target_heads)
                            .await
                        {
                            Ok(state) => state,
                            Err(end) => return Ok(Some(end)),
                        };
                    match state {
                        TargetHead::Found(head) => Some(head),
                        TargetHead::Missing | TargetHead::Unavailable => None,
                    }
                } else {
                    None
                };
            let request_id =
                new_request_id(&self.run.run_id, entries[batch.items[0].0].seq, self.now());
            let now = self.now();
            let mut pending_entries = Vec::with_capacity(batch.items.len());
            for (idx, _) in &batch.items {
                entries[*idx].request_id = Some(request_id.clone());
                entries[*idx].outcome = OrganizeEntryOutcome::Pending;
                entries[*idx].undo_left_reason = None;
                entries[*idx].updated_at = now;
                pending_entries.push(entries[*idx].clone());
            }
            self.save_entries(&pending_entries).await?;
            let heads: Vec<OrganizeCloudEntry> =
                batch.items.iter().map(|(_, head)| head.clone()).collect();
            let response = self
                .cloud
                .move_entries(
                    &self.session,
                    &request_id,
                    &heads,
                    &batch.target,
                    target_head_entry.as_ref(),
                )
                .await;
            match response {
                Ok(results) => {
                    let mut by_id: HashMap<String, OrganizeMutationOutcome> = results
                        .into_iter()
                        .map(|result| (result.entry_id, result.outcome))
                        .collect();
                    if by_id
                        .values()
                        .any(|outcome| matches!(outcome, OrganizeMutationOutcome::Unknown))
                    {
                        match reconcile_request_entries(&self.cloud, &self.session, &request_id)
                            .await
                        {
                            Ok(Some(reconciled)) => {
                                for result in reconciled {
                                    by_id.insert(result.entry_id, result.outcome);
                                }
                            }
                            Ok(None) => {}
                            Err(error) => {
                                if let Some(end) = group_end_for_error(&error) {
                                    return Ok(Some(end));
                                }
                            }
                        }
                    }
                    let mut any_failed = false;
                    for (idx, _) in &batch.items {
                        let outcome = by_id
                            .get(&entries[*idx].entry_id)
                            .cloned()
                            .unwrap_or(OrganizeMutationOutcome::Unknown);
                        match outcome {
                            OrganizeMutationOutcome::Succeeded { .. } => {
                                self.settle(
                                    entries,
                                    *idx,
                                    OrganizeEntryOutcome::Undone,
                                    None,
                                    Streak::Reset,
                                    OrganizeRunStatus::Undoing,
                                    progress,
                                    failures,
                                )
                                .await?;
                            }
                            OrganizeMutationOutcome::Failed => {
                                self.settle(
                                    entries,
                                    *idx,
                                    OrganizeEntryOutcome::Moved,
                                    Some(OrganizeUndoLeftReason::Failed),
                                    Streak::Hold,
                                    OrganizeRunStatus::Undoing,
                                    progress,
                                    failures,
                                )
                                .await?;
                                any_failed = true;
                            }
                            OrganizeMutationOutcome::Unknown => {
                                let entry_id = entries[*idx].entry_id.clone();
                                let parent_before = entries[*idx].parent_before.clone();
                                let intended_parent = entries[*idx].intended_parent.clone();
                                match self.read_entry_or_end(&entry_id).await {
                                    Ok(EntryRead::Found(current))
                                        if in_parent(&current, &parent_before) =>
                                    {
                                        self.settle(
                                            entries,
                                            *idx,
                                            OrganizeEntryOutcome::Undone,
                                            None,
                                            Streak::Reset,
                                            OrganizeRunStatus::Undoing,
                                            progress,
                                            failures,
                                        )
                                        .await?;
                                    }
                                    Ok(EntryRead::Found(current))
                                        if in_parent(&current, &intended_parent) =>
                                    {
                                        return Ok(Some(GroupEnd::Stop(
                                            "outcome_unknown".to_owned(),
                                        )));
                                    }
                                    Ok(EntryRead::Gone) => {
                                        self.settle(
                                            entries,
                                            *idx,
                                            OrganizeEntryOutcome::Moved,
                                            Some(OrganizeUndoLeftReason::Gone),
                                            Streak::Hold,
                                            OrganizeRunStatus::Undoing,
                                            progress,
                                            failures,
                                        )
                                        .await?;
                                    }
                                    Ok(EntryRead::Failed) | Ok(EntryRead::Found(_)) => {
                                        return Ok(Some(GroupEnd::Stop(
                                            "outcome_unknown".to_owned(),
                                        )));
                                    }
                                    Ok(EntryRead::RateLimited(_)) | Ok(EntryRead::Stop(_)) => {}
                                    Err(end) => return Ok(Some(end)),
                                }
                            }
                        }
                    }
                    if any_failed {
                        *failures = failures.saturating_add(1);
                        if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                            return Ok(Some(GroupEnd::Stop("too_many_failures".to_owned())));
                        }
                    }
                }
                Err(error) => {
                    if let Some(end) = group_end_for_error(&error) {
                        return Ok(Some(end));
                    }
                    for (idx, _) in &batch.items {
                        self.settle(
                            entries,
                            *idx,
                            OrganizeEntryOutcome::Moved,
                            Some(OrganizeUndoLeftReason::Failed),
                            Streak::Hold,
                            OrganizeRunStatus::Undoing,
                            progress,
                            failures,
                        )
                        .await?;
                    }
                    *failures = failures.saturating_add(1);
                    if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                        return Ok(Some(GroupEnd::Stop("too_many_failures".to_owned())));
                    }
                }
            }
        }
        Ok(None)
    }

    // reuse-ignore: undo group runner under the library write lock; forward run is the separate pass
    #[allow(clippy::too_many_arguments)]
    pub(in crate::library::organize) async fn run_undo_group(
        &self,
        entries: &mut [OrganizeJournalEntry],
        indices: &[usize],
        active: &ActiveRun,
        progress: &mut Progress,
        failures: &mut u32,
    ) -> Result<GroupEnd, DomainError> {
        let mut batches: Vec<UndoMoveBatch> = Vec::new();
        let mut target_heads: HashMap<String, TargetHead> = HashMap::new();
        for &idx in indices {
            if let Some(end) = self.stop_or_refence(active) {
                return Ok(end);
            }
            let outcome = entries[idx].outcome;
            if outcome == OrganizeEntryOutcome::Undone || entries[idx].undo_left_reason.is_some() {
                continue;
            }
            if entries[idx].is_folder_create {
                if let Some(end) = self
                    .flush_undo_batches(
                        entries,
                        &mut batches,
                        &mut target_heads,
                        active,
                        progress,
                        failures,
                    )
                    .await?
                {
                    return Ok(end);
                }
                if let Some(end) = self.stop_or_refence(active) {
                    return Ok(end);
                }
                if let Some(end) = self
                    .undo_folder_entry(entries, idx, progress, failures)
                    .await?
                {
                    return Ok(end);
                }
                continue;
            }
            if !matches!(
                outcome,
                OrganizeEntryOutcome::Moved
                    | OrganizeEntryOutcome::Pending
                    | OrganizeEntryOutcome::Unknown
            ) {
                continue;
            }
            let entry_id = entries[idx].entry_id.clone();
            let parent_before = entries[idx].parent_before.clone();
            let intended_parent = entries[idx].intended_parent.clone();
            match self.read_entry_or_end(&entry_id).await {
                Ok(EntryRead::Gone) => {
                    self.settle(
                        entries,
                        idx,
                        OrganizeEntryOutcome::Moved,
                        Some(OrganizeUndoLeftReason::Gone),
                        Streak::Hold,
                        OrganizeRunStatus::Undoing,
                        progress,
                        failures,
                    )
                    .await?;
                    continue;
                }
                Ok(EntryRead::Failed) => {
                    self.settle(
                        entries,
                        idx,
                        OrganizeEntryOutcome::Moved,
                        Some(OrganizeUndoLeftReason::Failed),
                        Streak::Count,
                        OrganizeRunStatus::Undoing,
                        progress,
                        failures,
                    )
                    .await?;
                    if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                        return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                    }
                    continue;
                }
                Ok(EntryRead::Found(current)) => {
                    if in_parent(&current, &parent_before) {
                        // A9/B46: already back at its old place; never ask for
                        // a move to the place where the entry already is.
                        self.settle(
                            entries,
                            idx,
                            OrganizeEntryOutcome::Undone,
                            None,
                            Streak::Reset,
                            OrganizeRunStatus::Undoing,
                            progress,
                            failures,
                        )
                        .await?;
                        continue;
                    }
                    if !in_parent(&current, &intended_parent) {
                        self.settle(
                            entries,
                            idx,
                            OrganizeEntryOutcome::Moved,
                            Some(OrganizeUndoLeftReason::MovedAgain),
                            Streak::Hold,
                            OrganizeRunStatus::Undoing,
                            progress,
                            failures,
                        )
                        .await?;
                        continue;
                    }
                    add_undo_batch(&mut batches, intended_parent, parent_before, idx, current);
                }
                Ok(EntryRead::RateLimited(_)) | Ok(EntryRead::Stop(_)) => {}
                Err(end) => return Ok(end),
            }
        }
        if let Some(end) = self
            .flush_undo_batches(
                entries,
                &mut batches,
                &mut target_heads,
                active,
                progress,
                failures,
            )
            .await?
        {
            return Ok(end);
        }
        Ok(GroupEnd::Continue)
    }
}

impl LibraryService {
    // reuse-ignore: organizer undo entry; run.rs owns the forward run and progress emit
    pub async fn organize_undo(
        self: &Arc<Self>,
        expected: &str,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> Result<String, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        let cloud: Arc<dyn OrganizeCloud> = self.organize_state.cloud()?;
        let _gate = self.organize_state.start_gate().await;
        let runs = load_runs(&self.store, &account).await?;
        let chosen = runs
            .into_iter()
            .filter(|run| {
                matches!(
                    run.status,
                    OrganizeRunStatus::Done
                        | OrganizeRunStatus::Stopped
                        | OrganizeRunStatus::Failed
                        | OrganizeRunStatus::Undoing
                        | OrganizeRunStatus::Undone
                )
            })
            .max_by(|left, right| {
                left.updated_at
                    .cmp(&right.updated_at)
                    .then_with(|| left.run_id.cmp(&right.run_id))
            });
        let Some(run) = chosen else {
            return Err(DomainError::OperationNotFound);
        };
        if run.status == OrganizeRunStatus::Undone {
            return Ok(run.run_id);
        }
        let run_id = run.run_id.clone();
        let store_entries = Arc::clone(&self.store);
        let account_entries = account.clone();
        let run_entries = run_id.clone();
        let entries = crate::shared::store_call::store_call(move || {
            store_entries.organize_list_entries(&account_entries, &run_entries)
        })
        .await?;
        if self.organize_state.active_run(expected).is_some() {
            return Err(DomainError::RequestConflict);
        }
        let active = self.organize_state.claim_active(expected, &run_id)?;
        self.save_and_spawn_run(
            expected,
            epoch,
            &account,
            &run_id,
            OrganizeRunStatus::Undoing,
            cloud,
            active,
            events,
            Direction::Undo,
            Some((run, entries)),
        )
        .await
    }
}
