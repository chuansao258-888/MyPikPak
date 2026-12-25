use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeRunStatus, OrganizeUndoLeftReason,
    },
};

use super::FolderOutcome;
use super::journal::{new_request_id, terminal};
use super::{
    Progress, Runner, is_rate_limited, rate_limit_hint, reconcile_request, stops_run_at_once,
};
use crate::library::organize::{ActiveRun, OrganizeCloudEntry, OrganizeMutationOutcome};

pub(in crate::library::organize) fn in_parent(current: &OrganizeCloudEntry, parent: &str) -> bool {
    current.parent_id.as_deref() == Some(parent)
}

pub(in crate::library::organize) enum GroupEnd {
    Continue,
    Stop(String),
    RateLimited(Option<u64>),
}

pub(in crate::library::organize) fn group_end_for_error(error: &DomainError) -> Option<GroupEnd> {
    if is_rate_limited(error) {
        Some(GroupEnd::RateLimited(rate_limit_hint(error)))
    } else if stops_run_at_once(error) {
        Some(GroupEnd::Stop(
            crate::transfers::stable_code(error).to_owned(),
        ))
    } else {
        None
    }
}

pub(in crate::library::organize) enum MutationResult {
    Outcome(Option<OrganizeMutationOutcome>),
    RequestError(DomainError),
    ReconcileError(DomainError),
}

pub(in crate::library::organize) enum EntryRead {
    Found(OrganizeCloudEntry),
    Gone,
    RateLimited(Option<u64>),
    Stop(DomainError),
    Failed,
}

pub(in crate::library::organize) enum Streak {
    Reset,
    Count,
    Hold,
}

impl Streak {
    fn apply(self, failures: &mut u32) {
        match self {
            Self::Reset => *failures = 0,
            Self::Count => *failures = failures.saturating_add(1),
            Self::Hold => {}
        }
    }
}

impl Runner {
    pub(in crate::library::organize) async fn read_entry(&self, entry_id: &str) -> EntryRead {
        match self.cloud.entry(&self.session, entry_id).await {
            Ok(Some(current)) => EntryRead::Found(current),
            Ok(None) => EntryRead::Gone,
            Err(error) if is_rate_limited(&error) => {
                EntryRead::RateLimited(rate_limit_hint(&error))
            }
            Err(error) if stops_run_at_once(&error) => EntryRead::Stop(error),
            Err(_) => EntryRead::Failed,
        }
    }

    pub(in crate::library::organize) async fn read_entry_or_end(
        &self,
        entry_id: &str,
    ) -> Result<EntryRead, GroupEnd> {
        match self.read_entry(entry_id).await {
            EntryRead::RateLimited(hint) => Err(GroupEnd::RateLimited(hint)),
            EntryRead::Stop(error) => Err(GroupEnd::Stop(
                crate::transfers::stable_code(error).to_owned(),
            )),
            read => Ok(read),
        }
    }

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
        all[idx].undo_left_reason = left_reason;
        all[idx].updated_at = self.now();
        let entry = all[idx].clone();
        self.save_entry(&entry).await?;
        streak.apply(failures);
        progress.emit(status, all, None);
        Ok(())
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
                        self.settle(
                            all,
                            idx,
                            OrganizeEntryOutcome::SkippedUnfinished,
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

        let mut already_moved: Vec<usize> = Vec::new();
        let mut changed = false;
        let mut read_failure = false;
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
            if !intended.is_empty() && all[idx].parent_before == intended {
                already_moved.push(idx);
                continue;
            }
            match self.read_entry_or_end(&all[idx].entry_id).await {
                Ok(EntryRead::Found(current)) => {
                    if !intended.is_empty() && in_parent(&current, &intended) {
                        already_moved.push(idx);
                    } else if !in_parent(&current, &all[idx].parent_before)
                        || current.name != all[idx].name
                    {
                        changed = true;
                        break;
                    }
                }
                Ok(EntryRead::Gone) => {
                    changed = true;
                    break;
                }
                Ok(EntryRead::Failed) => {
                    read_failure = true;
                    break;
                }
                Ok(EntryRead::RateLimited(_)) | Ok(EntryRead::Stop(_)) => {}
                Err(end) => return Ok(end),
            }
        }
        if changed {
            for &idx in indices {
                if !terminal(all[idx].outcome) {
                    self.settle(
                        all,
                        idx,
                        OrganizeEntryOutcome::SkippedChanged,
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
            *failures = failures.saturating_add(1);
            progress.emit(OrganizeRunStatus::Running, all, None);
            if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
            }
            return Ok(GroupEnd::Continue);
        }
        for idx in already_moved {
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

        let creation_idx = indices
            .iter()
            .copied()
            .find(|&idx| all[idx].is_folder_create);
        if let Some(idx) = creation_idx {
            match self.ensure_folder(&mut all[idx]).await? {
                FolderOutcome::Made(folder_id) => {
                    for &index in indices {
                        if all[index].is_folder_create {
                            continue;
                        }
                        if all[index].intended_parent != folder_id
                            || all[index].made_folder.as_deref() != Some(folder_id.as_str())
                        {
                            all[index].intended_parent = folder_id.clone();
                            all[index].made_folder = Some(folder_id.clone());
                            all[index].updated_at = self.now();
                            let entry = all[index].clone();
                            self.save_entry(&entry).await?;
                        }
                    }
                }
                FolderOutcome::RateLimited(hint) => return Ok(GroupEnd::RateLimited(hint)),
                FolderOutcome::Stopped(error) => {
                    for &index in indices {
                        if !terminal(all[index].outcome) {
                            self.settle(
                                all,
                                index,
                                OrganizeEntryOutcome::Unknown,
                                None,
                                Streak::Hold,
                                OrganizeRunStatus::Running,
                                progress,
                                failures,
                            )
                            .await?;
                        }
                    }
                    *failures = failures.saturating_add(1);
                    progress.emit(OrganizeRunStatus::Running, all, None);
                    return Ok(GroupEnd::Stop(
                        crate::transfers::stable_code(error).to_owned(),
                    ));
                }
                FolderOutcome::Failed => {
                    // A7: the folder row is Failed, the files stay Planned and
                    // are tried again with the folder on 「继续整理」.
                    *failures = failures.saturating_add(1);
                    progress.emit(OrganizeRunStatus::Running, all, None);
                    if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                        return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                    }
                    return Ok(GroupEnd::Continue);
                }
            }
        }

        for idx in indices.iter().copied() {
            if all[idx].is_folder_create || terminal(all[idx].outcome) {
                continue;
            }
            if let Some(end) = self.stop_or_refence(active) {
                return Ok(end);
            }
            if matches!(
                all[idx].outcome,
                OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
            ) {
                if let Some(request_id) = all[idx].request_id.clone() {
                    match reconcile_request(&self.cloud, &self.session, &request_id).await {
                        Ok(Some(OrganizeMutationOutcome::Succeeded { .. })) => {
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
                            continue;
                        }
                        Ok(Some(OrganizeMutationOutcome::Failed)) => {
                            self.settle(
                                all,
                                idx,
                                OrganizeEntryOutcome::Failed,
                                None,
                                Streak::Count,
                                OrganizeRunStatus::Running,
                                progress,
                                failures,
                            )
                            .await?;
                            if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                                return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                            }
                            continue;
                        }
                        Ok(_) => {}
                        Err(error) => {
                            if let Some(end) = group_end_for_error(&error) {
                                return Ok(end);
                            }
                        }
                    }
                }
                match self.read_entry_or_end(&all[idx].entry_id).await {
                    Ok(EntryRead::Found(current)) => {
                        let intended = all[idx].intended_parent.clone();
                        if !intended.is_empty() && in_parent(&current, &intended) {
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
                            continue;
                        }
                        if intended.is_empty()
                            || !in_parent(&current, &all[idx].parent_before)
                            || current.name != all[idx].name
                        {
                            self.settle(
                                all,
                                idx,
                                OrganizeEntryOutcome::SkippedChanged,
                                None,
                                Streak::Hold,
                                OrganizeRunStatus::Running,
                                progress,
                                failures,
                            )
                            .await?;
                            continue;
                        }
                    }
                    Ok(EntryRead::Gone) => {
                        // A8: an entry that is gone is 「已改变」, not a failure.
                        self.settle(
                            all,
                            idx,
                            OrganizeEntryOutcome::SkippedChanged,
                            None,
                            Streak::Hold,
                            OrganizeRunStatus::Running,
                            progress,
                            failures,
                        )
                        .await?;
                        continue;
                    }
                    Ok(EntryRead::Failed) => {
                        self.settle(
                            all,
                            idx,
                            OrganizeEntryOutcome::Failed,
                            None,
                            Streak::Count,
                            OrganizeRunStatus::Running,
                            progress,
                            failures,
                        )
                        .await?;
                        if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                            return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                        }
                        continue;
                    }
                    Ok(EntryRead::RateLimited(_)) | Ok(EntryRead::Stop(_)) => {}
                    Err(end) => return Ok(end),
                }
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
            if all[idx].parent_before == intended {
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
                continue;
            }
            let entry_id = all[idx].entry_id.clone();
            let request_id = new_request_id(&self.run.run_id, all[idx].seq, self.now());
            all[idx].request_id = Some(request_id.clone());
            all[idx].outcome = OrganizeEntryOutcome::Pending;
            all[idx].updated_at = self.now();
            let pending = all[idx].clone();
            self.save_entry(&pending).await?;
            let result = self
                .cloud
                .move_entry(&self.session, &request_id, &entry_id, &intended)
                .await;
            let outcome = match self.resolve_mutation(&request_id, result).await {
                MutationResult::Outcome(outcome) => outcome,
                MutationResult::ReconcileError(error) => {
                    if let Some(end) = group_end_for_error(&error) {
                        return Ok(end);
                    }
                    None
                }
                MutationResult::RequestError(error) => {
                    if let Some(end) = group_end_for_error(&error) {
                        return Ok(end);
                    }
                    self.settle(
                        all,
                        idx,
                        OrganizeEntryOutcome::Failed,
                        None,
                        Streak::Count,
                        OrganizeRunStatus::Running,
                        progress,
                        failures,
                    )
                    .await?;
                    if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                        return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                    }
                    continue;
                }
            };
            match outcome {
                Some(OrganizeMutationOutcome::Succeeded { .. }) => {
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
                Some(OrganizeMutationOutcome::Failed) => {
                    self.settle(
                        all,
                        idx,
                        OrganizeEntryOutcome::Failed,
                        None,
                        Streak::Count,
                        OrganizeRunStatus::Running,
                        progress,
                        failures,
                    )
                    .await?;
                    if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                        return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                    }
                }
                Some(OrganizeMutationOutcome::Unknown) | None => {
                    let moved = match self.read_entry_or_end(&entry_id).await {
                        Ok(EntryRead::Found(current)) => in_parent(&current, &intended),
                        Ok(EntryRead::Gone) | Ok(EntryRead::Failed) => false,
                        Ok(EntryRead::RateLimited(_)) | Ok(EntryRead::Stop(_)) => false,
                        Err(end) => return Ok(end),
                    };
                    if moved {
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
                            OrganizeEntryOutcome::Unknown,
                            None,
                            Streak::Count,
                            OrganizeRunStatus::Running,
                            progress,
                            failures,
                        )
                        .await?;
                        if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                            return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                        }
                    }
                }
            }
        }
        Ok(GroupEnd::Continue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
