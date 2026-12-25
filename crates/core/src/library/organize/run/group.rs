use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeRunStatus, OrganizeUndoLeftReason,
    },
};

use super::FolderOutcome;
use super::journal::{new_request_id, terminal};
use super::{
    Progress, Runner, is_rate_limited, rate_limit_hint, reconcile_request,
    reconcile_request_entries, stops_run_at_once,
};
use crate::library::organize::{
    ActiveRun, OrganizeCloud, OrganizeCloudEntry, OrganizeEntryResult, OrganizeMutationOutcome,
};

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
            crate::transfers::stable_code(*error).to_owned(),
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

#[derive(Clone)]
pub(in crate::library::organize) enum TargetHead {
    Found(OrganizeCloudEntry),
    Missing,
    Unavailable,
}

// reuse-ignore: per-group target head cache; read_entry is the per-entry read
pub(in crate::library::organize) async fn target_head(
    cloud: &Arc<dyn OrganizeCloud>,
    session: &str,
    target: &str,
    cache: &mut HashMap<String, TargetHead>,
) -> Result<TargetHead, GroupEnd> {
    if let Some(hit) = cache.get(target) {
        return Ok(hit.clone());
    }
    match cloud.entry(session, target).await {
        Ok(Some(entry)) => {
            let head = TargetHead::Found(entry);
            cache.insert(target.to_owned(), head.clone());
            Ok(head)
        }
        Ok(None) => {
            let head = TargetHead::Missing;
            cache.insert(target.to_owned(), head.clone());
            Ok(head)
        }
        Err(error) => {
            if let Some(end) = group_end_for_error(&error) {
                return Err(end);
            }
            Ok(TargetHead::Unavailable)
        }
    }
}

#[derive(Clone)]
enum HeadState {
    Found(OrganizeCloudEntry),
    Gone,
    Failed,
}

struct MoveBatch {
    source: String,
    target: String,
    items: Vec<(usize, OrganizeCloudEntry)>,
}

type ListedParents = HashMap<String, Option<HashMap<String, OrganizeCloudEntry>>>;

// reuse-ignore: forward batch accumulator; undo accumulates its own UndoMoveBatch type
fn add_batch(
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

// reuse-ignore: classify loose group entries for the list threshold; no shared counter
fn loose_count(all: &[OrganizeJournalEntry], indices: &[usize]) -> usize {
    let ids: HashSet<&str> = indices
        .iter()
        .filter(|&&idx| !all[idx].is_folder_create)
        .map(|&idx| all[idx].entry_id.as_str())
        .collect();
    let units: HashSet<&str> = indices
        .iter()
        .filter(|&&idx| !all[idx].is_folder_create)
        .map(|&idx| all[idx].intended_parent.as_str())
        .filter(|intended| !intended.is_empty() && ids.contains(intended))
        .collect();
    indices
        .iter()
        .filter(|&&idx| {
            let entry = &all[idx];
            !entry.is_folder_create && !units.contains(entry.entry_id.as_str())
        })
        .count()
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

        let mut handled: HashSet<usize> = HashSet::new();
        let mut pending_indices: Vec<usize> = Vec::new();
        for &idx in indices {
            if all[idx].is_folder_create || terminal(all[idx].outcome) {
                continue;
            }
            if matches!(
                all[idx].outcome,
                OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
            ) {
                pending_indices.push(idx);
            }
        }

        // ORG2-3: reconcile in-flight rows before any group change decision.
        let mut reconciled: HashMap<String, Option<Vec<OrganizeEntryResult>>> = HashMap::new();
        for &idx in &pending_indices {
            let Some(request_id) = all[idx].request_id.clone() else {
                continue;
            };
            if !reconciled.contains_key(&request_id) {
                let results = match reconcile_request_entries(
                    &self.cloud,
                    &self.session,
                    &request_id,
                )
                .await
                {
                    Ok(results) => results,
                    Err(error) => {
                        if let Some(end) = group_end_for_error(&error) {
                            return Ok(end);
                        }
                        None
                    }
                };
                reconciled.insert(request_id.clone(), results);
            }
            let outcome = reconciled
                .get(&request_id)
                .and_then(|results| results.as_ref())
                .and_then(|results| {
                    results
                        .iter()
                        .find(|result| result.entry_id == all[idx].entry_id)
                })
                .map(|result| result.outcome.clone());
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
                    handled.insert(idx);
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
                    handled.insert(idx);
                    if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                        return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                    }
                }
                _ => {}
            }
        }

        let mut need_head: Vec<usize> = Vec::new();
        let mut need_set: HashSet<usize> = HashSet::new();
        for &idx in &pending_indices {
            if !handled.contains(&idx) && need_set.insert(idx) {
                need_head.push(idx);
            }
        }
        for &idx in indices {
            if all[idx].is_folder_create || terminal(all[idx].outcome) || handled.contains(&idx) {
                continue;
            }
            if matches!(
                all[idx].outcome,
                OrganizeEntryOutcome::Planned | OrganizeEntryOutcome::Failed
            ) && need_set.insert(idx)
            {
                need_head.push(idx);
            }
        }

        let mut heads: HashMap<usize, HeadState> = HashMap::new();
        if !need_head.is_empty() {
            let use_list =
                loose_count(all, indices) > crate::limits::LIBRARY_ORGANIZE_LIST_THRESHOLD;
            let mut listed: ListedParents = HashMap::new();
            if use_list {
                let mut parents: Vec<String> = Vec::new();
                for &idx in &need_head {
                    let parent = all[idx].parent_before.clone();
                    if !parents.contains(&parent) {
                        parents.push(parent);
                    }
                }
                for parent in parents {
                    match self.cloud.list_live(&self.session, &parent).await {
                        Ok(entries) => {
                            let map = entries
                                .into_iter()
                                .map(|entry| (entry.entry_id.clone(), entry))
                                .collect();
                            listed.insert(parent, Some(map));
                        }
                        Err(error) if is_rate_limited(&error) => {
                            return Ok(GroupEnd::RateLimited(rate_limit_hint(&error)));
                        }
                        Err(error) if stops_run_at_once(&error) => {
                            return Ok(GroupEnd::Stop(
                                crate::transfers::stable_code(error).to_owned(),
                            ));
                        }
                        Err(_) => {
                            listed.insert(parent, None);
                        }
                    }
                }
            }
            for &idx in &need_head {
                let entry_id = all[idx].entry_id.clone();
                let parent = all[idx].parent_before.clone();
                let in_list = listed.get(&parent).and_then(|entries| entries.as_ref());
                if let Some(entries) = in_list {
                    if let Some(head) = entries.get(&entry_id) {
                        heads.insert(idx, HeadState::Found(head.clone()));
                        continue;
                    }
                    if !matches!(
                        all[idx].outcome,
                        OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
                    ) {
                        heads.insert(idx, HeadState::Gone);
                        continue;
                    }
                }
                match self.read_entry_or_end(&entry_id).await {
                    Ok(EntryRead::Found(current)) => {
                        heads.insert(idx, HeadState::Found(current));
                    }
                    Ok(EntryRead::Gone) => {
                        heads.insert(idx, HeadState::Gone);
                    }
                    Ok(EntryRead::Failed) => {
                        heads.insert(idx, HeadState::Failed);
                    }
                    Ok(EntryRead::RateLimited(_)) | Ok(EntryRead::Stop(_)) => {}
                    Err(end) => return Ok(end),
                }
            }
        }

        for &idx in &pending_indices {
            if handled.contains(&idx) {
                continue;
            }
            match heads.get(&idx).cloned() {
                Some(HeadState::Found(current)) => {
                    let intended = all[idx].intended_parent.clone();
                    let parent_before = all[idx].parent_before.clone();
                    let intended_differs = !intended.is_empty() && intended != parent_before;
                    if intended_differs && in_parent(&current, &intended) {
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
                                OrganizeEntryOutcome::SkippedChanged,
                                None,
                                Streak::Hold,
                                OrganizeRunStatus::Running,
                                progress,
                                failures,
                            )
                            .await?;
                        }
                        handled.insert(idx);
                    } else if !in_parent(&current, &parent_before) || current.name != all[idx].name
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
                        handled.insert(idx);
                    } else {
                        all[idx].outcome = OrganizeEntryOutcome::Planned;
                        all[idx].request_id = None;
                        all[idx].updated_at = self.now();
                    }
                }
                Some(HeadState::Gone) => {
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
                    handled.insert(idx);
                }
                Some(HeadState::Failed) | None => {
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
                    handled.insert(idx);
                    if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                        return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                    }
                }
            }
        }

        let mut already_moved: Vec<usize> = Vec::new();
        let mut changed = false;
        let mut read_failure = false;
        for &idx in indices {
            if all[idx].is_folder_create || terminal(all[idx].outcome) || handled.contains(&idx) {
                continue;
            }
            if !matches!(
                all[idx].outcome,
                OrganizeEntryOutcome::Planned | OrganizeEntryOutcome::Failed
            ) {
                continue;
            }
            let intended = all[idx].intended_parent.clone();
            let parent_before = all[idx].parent_before.clone();
            let intended_differs = !intended.is_empty() && intended != parent_before;
            match heads.get(&idx).cloned() {
                Some(HeadState::Found(current)) => {
                    if intended_differs && in_parent(&current, &intended) {
                        if all[idx].request_id.is_some() {
                            already_moved.push(idx);
                        } else {
                            changed = true;
                            break;
                        }
                    } else if !in_parent(&current, &parent_before) || current.name != all[idx].name
                    {
                        changed = true;
                        break;
                    } else if parent_before == intended && !intended.is_empty() {
                        if all[idx].request_id.is_some() {
                            already_moved.push(idx);
                        }
                    }
                }
                Some(HeadState::Gone) => {
                    changed = true;
                    break;
                }
                Some(HeadState::Failed) | None => {
                    read_failure = true;
                    break;
                }
            }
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
        if changed {
            for &idx in indices {
                if handled.contains(&idx) || terminal(all[idx].outcome) {
                    continue;
                }
                if !matches!(
                    all[idx].outcome,
                    OrganizeEntryOutcome::Planned | OrganizeEntryOutcome::Failed
                ) {
                    continue;
                }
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
            return Ok(GroupEnd::Continue);
        }
        if read_failure {
            for &idx in indices {
                if handled.contains(&idx) {
                    continue;
                }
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

        let creation_idx = indices
            .iter()
            .copied()
            .find(|&idx| all[idx].is_folder_create);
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
                FolderOutcome::NameTaken => {
                    for &index in indices {
                        if !terminal(all[index].outcome) {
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
                    for &index in indices {
                        if !terminal(all[index].outcome) {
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
                    return Ok(GroupEnd::Stop("destination_missing".to_owned()));
                }
                FolderOutcome::Failed => {
                    *failures = failures.saturating_add(1);
                    progress.emit(OrganizeRunStatus::Running, all, None);
                    if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                        return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                    }
                    return Ok(GroupEnd::Continue);
                }
            }
        }

        let mut batches: Vec<MoveBatch> = Vec::new();
        for &idx in indices {
            if all[idx].is_folder_create || terminal(all[idx].outcome) || handled.contains(&idx) {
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
            let head = match heads.get(&idx).cloned() {
                Some(HeadState::Found(head)) => head,
                _ => match self.read_entry_or_end(&all[idx].entry_id).await {
                    Ok(EntryRead::Found(head)) => head,
                    Ok(EntryRead::Gone) => {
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
                    Ok(EntryRead::RateLimited(_)) | Ok(EntryRead::Stop(_)) => continue,
                    Err(end) => return Ok(end),
                },
            };
            add_batch(&mut batches, parent_before, intended, idx, head);
        }

        let mut target_heads: HashMap<String, TargetHead> = HashMap::new();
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
            if matches!(head_state, TargetHead::Missing) && batch.target == self.run.destination_id
            {
                for (idx, _) in &batch.items {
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
                return Ok(GroupEnd::Stop("destination_missing".to_owned()));
            }
            let request_id =
                new_request_id(&self.run.run_id, all[batch.items[0].0].seq, self.now());
            let now = self.now();
            let mut pending_entries = Vec::with_capacity(batch.items.len());
            for (idx, _) in &batch.items {
                all[*idx].request_id = Some(request_id.clone());
                all[*idx].outcome = OrganizeEntryOutcome::Pending;
                all[*idx].updated_at = now;
                pending_entries.push(all[*idx].clone());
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
                    target_head_entry.as_ref(),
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
                                    return Ok(end);
                                }
                            }
                        }
                    }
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
                        let intended = all[idx].intended_parent.clone();
                        let entry_id = all[idx].entry_id.clone();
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
                                Streak::Hold,
                                OrganizeRunStatus::Running,
                                progress,
                                failures,
                            )
                            .await?;
                            any_failed = true;
                        }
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
                        *failures = failures.saturating_add(1);
                        if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                            return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                        }
                    }
                }
                Err(error) => {
                    if is_rate_limited(&error) {
                        return Ok(GroupEnd::RateLimited(rate_limit_hint(&error)));
                    }
                    if (error == DomainError::DriveNotFound
                        && batch.target == self.run.destination_id)
                        || error == DomainError::DestinationUnavailable
                    {
                        for (idx, _) in &batch.items {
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
                        return Ok(GroupEnd::Stop("destination_missing".to_owned()));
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
                    *failures = failures.saturating_add(1);
                    if *failures >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                        return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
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
