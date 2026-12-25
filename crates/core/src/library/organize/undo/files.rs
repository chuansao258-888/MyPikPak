use super::super::run::{
    GroupEnd, HeadState, MoveBatch, Progress, Runner, Streak, TargetHead, add_batch,
    group_end_for_error, in_parent, target_head,
};
use super::super::{ActiveRun, OrganizeMutationOutcome};
use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeRunStatus, OrganizeUndoLeftReason,
    },
};
use std::collections::HashMap;

impl Runner {
    // reuse-ignore: interprets shared batch results as restoration outcomes
    #[allow(clippy::too_many_arguments)]
    async fn flush_undo_batches(
        &self,
        entries: &mut [OrganizeJournalEntry],
        batches: &mut Vec<MoveBatch>,
        user_write_version: Option<u64>,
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
            if self.cloud.user_write_version() != user_write_version {
                return Ok(Some(GroupEnd::Recheck));
            }
            let response = match self
                .dispatch_batch(
                    entries,
                    &batch,
                    target_head_entry.as_ref(),
                    true,
                    user_write_version,
                )
                .await
            {
                Ok(result) => result,
                Err(error) => {
                    return Ok(Some(group_end_for_error(&error).unwrap_or_else(|| {
                        GroupEnd::Stop(crate::transfers::stable_code(error).to_owned())
                    })));
                }
            };
            match response {
                Ok(by_id) => {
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
                                    Ok(HeadState::Found(current))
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
                                    Ok(HeadState::Found(current))
                                        if in_parent(&current, &intended_parent) =>
                                    {
                                        return Ok(Some(GroupEnd::Stop(
                                            "outcome_unknown".to_owned(),
                                        )));
                                    }
                                    Ok(HeadState::Gone) => {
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
                                    Ok(HeadState::Failed) | Ok(HeadState::Found(_)) => {
                                        return Ok(Some(GroupEnd::Stop(
                                            "outcome_unknown".to_owned(),
                                        )));
                                    }
                                    Err(end) => return Ok(Some(end)),
                                }
                            }
                        }
                    }
                    if any_failed {
                        Streak::Count.apply(failures)?;
                    }
                }
                Err(DomainError::ConfirmationInvalidated) => return Ok(Some(GroupEnd::Recheck)),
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

                    Streak::Count.apply(failures)?;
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
        if let Err(error) = self
            .recover_moves(
                entries,
                indices,
                OrganizeRunStatus::Undoing,
                progress,
                failures,
            )
            .await
        {
            return Ok(group_end_for_error(&error).unwrap_or_else(|| {
                GroupEnd::Stop(crate::transfers::stable_code(error).to_owned())
            }));
        }
        for &idx in indices {
            if entries[idx].is_folder_create && entries[idx].undo_left_reason.is_none() {
                self.recover_undo_folder(entries, idx, progress, failures)
                    .await?;
            }
        }
        let candidates: Vec<_> = indices
            .iter()
            .copied()
            .filter(|&idx| {
                let entry = &entries[idx];
                !entry.is_folder_create
                    && entry.outcome == OrganizeEntryOutcome::Moved
                    && entry.undo_left_reason.is_none()
            })
            .collect();
        let user_write_version = self.cloud.user_write_version();
        let heads = match self.group_heads(entries, &candidates, true).await {
            Ok(heads) => heads,
            Err(end) => return Ok(end),
        };
        let mut batches: Vec<MoveBatch> = Vec::new();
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
                        user_write_version,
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
                self.undo_folder_entry(entries, idx, progress, failures)
                    .await?;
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
            let read = match heads.get(&idx) {
                Some(state) => Ok(state.clone()),
                None => self.read_entry_or_end(&entry_id).await,
            };
            match read {
                Ok(HeadState::Gone) => {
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
                Ok(HeadState::Failed) => {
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
                    continue;
                }
                Ok(HeadState::Found(current)) => {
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
                    add_batch(&mut batches, intended_parent, parent_before, idx, current);
                }
                Err(end) => return Ok(end),
            }
        }
        if let Some(end) = self
            .flush_undo_batches(
                entries,
                &mut batches,
                user_write_version,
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
