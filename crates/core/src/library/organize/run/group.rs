use super::batch::{MoveBatch, add_batch};
use super::heads::{HeadState, TargetHead, in_parent, target_head};
use std::collections::HashMap;

use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeRunStatus, OrganizeUndoLeftReason,
    },
};

use super::FolderOutcome;
use super::journal::terminal;
use super::{Progress, Runner, is_rate_limited, rate_limit_hint, stops_run_at_once};
use crate::library::organize::{ActiveRun, OrganizeMutationOutcome};

pub(in crate::library::organize) enum GroupEnd {
    Continue,
    Defer,
    Recheck,
    Stop(String),
    RateLimited(Option<u64>),
}

pub(in crate::library::organize) fn group_end_for_error(error: &DomainError) -> Option<GroupEnd> {
    if is_rate_limited(error) {
        Some(GroupEnd::RateLimited(rate_limit_hint(error)))
    } else if stops_run_at_once(error) {
        Some(GroupEnd::Stop(
            crate::transfers::stable_code(*error).to_owned(),
        ))
    } else {
        None
    }
}

pub(in crate::library::organize) enum Streak {
    Reset,
    Count,
    Hold,
}

impl Streak {
    pub(in crate::library::organize) fn apply(self, failures: &mut u32) -> Result<(), DomainError> {
        match self {
            Self::Reset => *failures = 0,
            Self::Count => *failures = failures.saturating_add(1),
            Self::Hold => {}
        }
        if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
            return Err(DomainError::OrganizeTooManyFailures);
        }
        Ok(())
    }
}

impl Runner {
    pub(in crate::library::organize) fn stop_or_refence(
        &self,
        active: &ActiveRun,
    ) -> Option<GroupEnd> {
        if active.stopped() {
            return Some(GroupEnd::Stop("stopped".to_owned()));
        }
        if let Err(error) = self
            .service
            .refence(&self.session, self.epoch, &self.account)
        {
            return Some(GroupEnd::Stop(
                crate::transfers::stable_code(error).to_owned(),
            ));
        }
        None
    }

    // reuse-ignore: shared per-entry settle helper called by both group passes; run_undo_group is the undo pass
    #[allow(clippy::too_many_arguments)]
    pub(in crate::library::organize) async fn settle(
        &self,
        all: &mut [OrganizeJournalEntry],
        idx: usize,
        outcome: OrganizeEntryOutcome,
        left_reason: Option<OrganizeUndoLeftReason>,
        streak: Streak,
        status: OrganizeRunStatus,
        progress: &mut Progress,
        failures: &mut u32,
    ) -> Result<(), DomainError> {
        all[idx].outcome = outcome;
        if all[idx].left_reason.is_none() {
            all[idx].left_reason = match outcome {
                OrganizeEntryOutcome::SkippedChanged => Some("changed".to_owned()),
                OrganizeEntryOutcome::SkippedUnfinished => Some("unfinished_write".to_owned()),
                OrganizeEntryOutcome::Left => Some("left".to_owned()),
                _ => None,
            };
        }
        all[idx].undo_left_reason = left_reason;
        all[idx].updated_at = self.now();
        let entry = all[idx].clone();
        self.save_entry(&entry).await?;
        progress.emit(status, all, None);
        streak.apply(failures)
    }

    // reuse-ignore: shared forward missing-target settlement helper; run_undo_group is the undo pass
    #[allow(clippy::too_many_arguments)]
    async fn missing_target_end(
        &self,
        all: &mut [OrganizeJournalEntry],
        indices: &[usize],
        target: &str,
        progress: &mut Progress,
        failures: &mut u32,
    ) -> Result<GroupEnd, DomainError> {
        let missing = target == self.run.destination_id
            || matches!(
                self.missing_folder().await?,
                FolderOutcome::DestinationMissing
            );
        let reason = if missing {
            "destination_missing"
        } else {
            "changed"
        };
        for &idx in indices {
            if !terminal(all[idx].outcome) {
                all[idx].left_reason = Some(reason.to_owned());
                self.settle(
                    all,
                    idx,
                    OrganizeEntryOutcome::Left,
                    None,
                    Streak::Hold,
                    OrganizeRunStatus::Running,
                    progress,
                    failures,
                )
                .await?;
            }
        }
        Ok(if missing {
            GroupEnd::Stop("destination_missing".to_owned())
        } else {
            GroupEnd::Continue
        })
    }

    // reuse-ignore: organizer group runner under the library write lock; undo reverses journal rows
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_group(
        &self,
        all: &mut [OrganizeJournalEntry],
        indices: &[usize],
        active: &ActiveRun,
        progress: &mut Progress,
        failures: &mut u32,
    ) -> Result<GroupEnd, DomainError> {
        if indices.iter().all(|&idx| terminal(all[idx].outcome)) {
            return Ok(GroupEnd::Continue);
        }
        if active.stopped() {
            return Ok(GroupEnd::Stop("stopped".to_owned()));
        }
        if let Err(error) = self
            .recover_moves(all, indices, OrganizeRunStatus::Running, progress, failures)
            .await
        {
            return Ok(group_end_for_error(&error).unwrap_or_else(|| {
                GroupEnd::Stop(crate::transfers::stable_code(error).to_owned())
            }));
        }
        let creation_idx = indices
            .iter()
            .copied()
            .find(|&idx| all[idx].is_folder_create);
        if let Some(idx) = creation_idx {
            self.recover_created_folder(&mut all[idx]).await?;
        }
        {
            let ops = self.store.list_incomplete(&self.account)?;
            let has_unfinished = indices.iter().any(|&idx| {
                let entry = &all[idx];
                if entry.is_folder_create {
                    return false;
                }
                ops.iter().any(|op| {
                    op.folder_id == entry.entry_id
                        || op.folder_id == entry.parent_before
                        || op.payload.video_id.as_deref() == Some(entry.entry_id.as_str())
                })
            });
            if has_unfinished {
                for &idx in indices {
                    if !terminal(all[idx].outcome) {
                        let outcome = if all[idx].is_folder_create && all[idx].made_folder.is_some()
                        {
                            all[idx].left_reason = Some("unfinished_write".to_owned());
                            OrganizeEntryOutcome::Moved
                        } else {
                            OrganizeEntryOutcome::SkippedUnfinished
                        };
                        self.settle(
                            all,
                            idx,
                            outcome,
                            None,
                            Streak::Hold,
                            OrganizeRunStatus::Running,
                            progress,
                            failures,
                        )
                        .await?;
                    }
                }
                return Ok(GroupEnd::Continue);
            }
        }

        let need_head: Vec<_> = indices
            .iter()
            .copied()
            .filter(|&idx| !all[idx].is_folder_create && !terminal(all[idx].outcome))
            .collect();
        let user_write_version = self.cloud.user_write_version();
        let heads = match self.group_heads(all, &need_head, false).await {
            Ok(heads) => heads,
            Err(end) => return Ok(end),
        };
        let changed = indices
            .iter()
            .any(|&idx| all[idx].outcome == OrganizeEntryOutcome::SkippedChanged)
            || need_head.iter().any(|idx| match heads.get(idx) {
                Some(HeadState::Found(current)) => {
                    !in_parent(current, &all[*idx].parent_before) || current.name != all[*idx].name
                }
                Some(HeadState::Gone) => true,
                _ => false,
            });
        let read_failure = need_head
            .iter()
            .any(|idx| matches!(heads.get(idx), Some(HeadState::Failed) | None));
        if changed {
            for &idx in indices {
                if terminal(all[idx].outcome) {
                    continue;
                }
                if !matches!(
                    all[idx].outcome,
                    OrganizeEntryOutcome::Planned
                        | OrganizeEntryOutcome::Failed
                        | OrganizeEntryOutcome::Pending
                ) {
                    continue;
                }
                let outcome = if all[idx].is_folder_create && all[idx].made_folder.is_some() {
                    all[idx].left_reason = Some("changed".to_owned());
                    OrganizeEntryOutcome::Moved
                } else {
                    OrganizeEntryOutcome::SkippedChanged
                };
                self.settle(
                    all,
                    idx,
                    outcome,
                    None,
                    Streak::Hold,
                    OrganizeRunStatus::Running,
                    progress,
                    failures,
                )
                .await?;
            }
            return Ok(GroupEnd::Continue);
        }
        if read_failure {
            for &idx in indices {
                if all[idx].outcome == OrganizeEntryOutcome::Planned {
                    self.settle(
                        all,
                        idx,
                        OrganizeEntryOutcome::Failed,
                        None,
                        Streak::Hold,
                        OrganizeRunStatus::Running,
                        progress,
                        failures,
                    )
                    .await?;
                }
            }

            progress.emit(OrganizeRunStatus::Running, all, None);
            Streak::Count.apply(failures)?;
            return Ok(GroupEnd::Continue);
        }

        if let Some(idx) = creation_idx {
            match self.ensure_folder(&mut all[idx]).await? {
                FolderOutcome::Made(folder_id) => {
                    let now = self.now();
                    let mut updates = Vec::new();
                    for &index in indices {
                        if all[index].is_folder_create {
                            continue;
                        }
                        if all[index].intended_parent != folder_id
                            || all[index].made_folder.as_deref() != Some(folder_id.as_str())
                        {
                            all[index].intended_parent = folder_id.clone();
                            all[index].made_folder = Some(folder_id.clone());
                            all[index].updated_at = now;
                            updates.push(all[index].clone());
                        }
                    }
                    if !updates.is_empty() {
                        self.save_entries(&updates).await?;
                    }
                }
                FolderOutcome::RateLimited(hint) => return Ok(GroupEnd::RateLimited(hint)),
                FolderOutcome::Stopped(error) => {
                    return Ok(GroupEnd::Stop(
                        crate::transfers::stable_code(error).to_owned(),
                    ));
                }
                result @ (FolderOutcome::NameTaken | FolderOutcome::Changed) => {
                    for &index in indices {
                        if !terminal(all[index].outcome) {
                            all[index].left_reason = Some(
                                if matches!(result, FolderOutcome::NameTaken) {
                                    "name_taken"
                                } else {
                                    "changed"
                                }
                                .to_owned(),
                            );
                            self.settle(
                                all,
                                index,
                                OrganizeEntryOutcome::Left,
                                None,
                                Streak::Hold,
                                OrganizeRunStatus::Running,
                                progress,
                                failures,
                            )
                            .await?;
                        }
                    }
                    return Ok(GroupEnd::Continue);
                }
                FolderOutcome::DestinationMissing => {
                    return self
                        .missing_target_end(
                            all,
                            indices,
                            &self.run.destination_id,
                            progress,
                            failures,
                        )
                        .await;
                }
                FolderOutcome::Failed => {
                    progress.emit(OrganizeRunStatus::Running, all, None);
                    Streak::Count.apply(failures)?;
                    return Ok(GroupEnd::Continue);
                }
            }
        }

        let mut batches: Vec<MoveBatch> = Vec::new();
        for &idx in indices {
            if all[idx].is_folder_create || terminal(all[idx].outcome) {
                continue;
            }
            if !matches!(
                all[idx].outcome,
                OrganizeEntryOutcome::Planned | OrganizeEntryOutcome::Failed
            ) {
                continue;
            }
            let intended = all[idx].intended_parent.clone();
            if intended.is_empty() {
                self.settle(
                    all,
                    idx,
                    OrganizeEntryOutcome::Left,
                    None,
                    Streak::Hold,
                    OrganizeRunStatus::Running,
                    progress,
                    failures,
                )
                .await?;
                continue;
            }
            let parent_before = all[idx].parent_before.clone();
            if parent_before == intended {
                if all[idx].request_id.is_some() {
                    self.settle(
                        all,
                        idx,
                        OrganizeEntryOutcome::Moved,
                        None,
                        Streak::Reset,
                        OrganizeRunStatus::Running,
                        progress,
                        failures,
                    )
                    .await?;
                } else {
                    self.settle(
                        all,
                        idx,
                        OrganizeEntryOutcome::Left,
                        None,
                        Streak::Hold,
                        OrganizeRunStatus::Running,
                        progress,
                        failures,
                    )
                    .await?;
                }
                continue;
            }
            let Some(HeadState::Found(head)) = heads.get(&idx).cloned() else {
                return Ok(GroupEnd::Recheck);
            };
            add_batch(&mut batches, parent_before, intended, idx, head);
        }

        let mut target_heads: HashMap<String, TargetHead> = heads
            .values()
            .filter_map(|state| match state {
                HeadState::Found(head) if head.folder => {
                    Some((head.entry_id.clone(), TargetHead::Found(head.clone())))
                }
                _ => None,
            })
            .collect();
        if batches
            .iter()
            .any(|batch| batch.target == self.run.destination_id)
        {
            match target_head(
                &self.cloud,
                &self.session,
                &self.run.destination_id,
                &mut target_heads,
            )
            .await
            {
                Ok(TargetHead::Missing) => {
                    return self
                        .missing_target_end(
                            all,
                            indices,
                            &self.run.destination_id,
                            progress,
                            failures,
                        )
                        .await;
                }
                Err(end) => return Ok(end),
                _ => {}
            }
        }
        for batch in batches {
            if let Some(end) = self.stop_or_refence(active) {
                return Ok(end);
            }
            let head_state =
                match target_head(&self.cloud, &self.session, &batch.target, &mut target_heads)
                    .await
                {
                    Ok(state) => state,
                    Err(end) => return Ok(end),
                };
            let target_head_entry = match &head_state {
                TargetHead::Found(head) => Some(head.clone()),
                TargetHead::Missing | TargetHead::Unavailable => None,
            };
            if matches!(head_state, TargetHead::Missing) {
                return self
                    .missing_target_end(all, indices, &batch.target, progress, failures)
                    .await;
            }
            if self.cloud.user_write_version() != user_write_version {
                return Ok(GroupEnd::Recheck);
            }
            let response = match self
                .dispatch_batch(
                    all,
                    &batch,
                    target_head_entry.as_ref(),
                    false,
                    user_write_version,
                )
                .await
            {
                Ok(result) => result,
                Err(error) => {
                    return Ok(group_end_for_error(&error).unwrap_or_else(|| {
                        GroupEnd::Stop(crate::transfers::stable_code(error).to_owned())
                    }));
                }
            };
            match response {
                Ok(by_id) => {
                    let mut any_failed = false;
                    let mut unresolved = Vec::new();
                    for (idx, _) in &batch.items {
                        let outcome = by_id
                            .get(&all[*idx].entry_id)
                            .cloned()
                            .unwrap_or(OrganizeMutationOutcome::Unknown);
                        match outcome {
                            OrganizeMutationOutcome::Succeeded { .. } => {
                                self.settle(
                                    all,
                                    *idx,
                                    OrganizeEntryOutcome::Moved,
                                    None,
                                    Streak::Reset,
                                    OrganizeRunStatus::Running,
                                    progress,
                                    failures,
                                )
                                .await?;
                            }
                            OrganizeMutationOutcome::Failed => {
                                self.settle(
                                    all,
                                    *idx,
                                    OrganizeEntryOutcome::Failed,
                                    None,
                                    Streak::Hold,
                                    OrganizeRunStatus::Running,
                                    progress,
                                    failures,
                                )
                                .await?;
                                any_failed = true;
                            }
                            OrganizeMutationOutcome::Unknown => unresolved.push(*idx),
                        }
                    }
                    for idx in unresolved {
                        let head = self.cloud.entry(&self.session, &all[idx].entry_id).await?;
                        if !head.as_ref().is_some_and(|head| {
                            in_parent(head, &all[idx].intended_parent) && head.name == all[idx].name
                        }) {
                            return Ok(GroupEnd::Stop("outcome_unknown".to_owned()));
                        }
                        self.settle(
                            all,
                            idx,
                            OrganizeEntryOutcome::Moved,
                            None,
                            Streak::Reset,
                            OrganizeRunStatus::Running,
                            progress,
                            failures,
                        )
                        .await?;
                    }
                    if any_failed && batch.target == self.run.destination_id {
                        let dest_missing = match self
                            .cloud
                            .entry(&self.session, &self.run.destination_id)
                            .await
                        {
                            Ok(None) => true,
                            Ok(Some(_)) => false,
                            Err(error) => {
                                if let Some(end) = group_end_for_error(&error) {
                                    return Ok(end);
                                }
                                false
                            }
                        };
                        if dest_missing {
                            for (idx, _) in &batch.items {
                                if all[*idx].outcome != OrganizeEntryOutcome::Moved {
                                    all[*idx].left_reason = Some("destination_missing".to_owned());
                                    self.settle(
                                        all,
                                        *idx,
                                        OrganizeEntryOutcome::Left,
                                        None,
                                        Streak::Hold,
                                        OrganizeRunStatus::Running,
                                        progress,
                                        failures,
                                    )
                                    .await?;
                                }
                            }
                            return Ok(GroupEnd::Stop("destination_missing".to_owned()));
                        }
                    }
                    if any_failed {
                        Streak::Count.apply(failures)?;
                    }
                }
                Err(DomainError::ConfirmationInvalidated) => return Ok(GroupEnd::Recheck),
                Err(error) => {
                    if is_rate_limited(&error) {
                        return Ok(GroupEnd::RateLimited(rate_limit_hint(&error)));
                    }
                    if matches!(
                        error,
                        DomainError::DriveNotFound | DomainError::DestinationUnavailable
                    ) && self
                        .cloud
                        .entry(&self.session, &batch.target)
                        .await?
                        .is_none()
                    {
                        return self
                            .missing_target_end(all, indices, &batch.target, progress, failures)
                            .await;
                    }
                    if stops_run_at_once(&error) {
                        return Ok(GroupEnd::Stop(
                            crate::transfers::stable_code(error).to_owned(),
                        ));
                    }
                    for (idx, _) in &batch.items {
                        self.settle(
                            all,
                            *idx,
                            OrganizeEntryOutcome::Failed,
                            None,
                            Streak::Hold,
                            OrganizeRunStatus::Running,
                            progress,
                            failures,
                        )
                        .await?;
                    }

                    Streak::Count.apply(failures)?;
                }
            }
        }
        Ok(GroupEnd::Continue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::organize::OrganizeCloudEntry;

    fn current(parent: Option<&str>) -> OrganizeCloudEntry {
        OrganizeCloudEntry {
            entry_id: "e".to_owned(),
            parent_id: parent.map(|parent| parent.to_owned()),
            name: "n".to_owned(),
            folder: false,
            created_at: None,
        }
    }

    #[test]
    fn lib_b40_place_check_reads_the_current_parent() {
        assert!(in_parent(&current(Some("here")), "here"));
        assert!(!in_parent(&current(Some("else")), "here"));
        assert!(!in_parent(&current(None), "here"));
    }
}
