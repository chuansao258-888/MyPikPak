use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
};

use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeProgressEvent, OrganizeRun,
        OrganizeRunStatus, OrganizeStatusView,
    },
};
use tokio::sync::mpsc::UnboundedSender;

use super::{OrganizeCloud, OrganizeCloudEntry, OrganizeMutationOutcome};
use crate::library::LibraryService;
use crate::shared::tasks::TaskScope;

enum GroupEnd {
    Continue,
    Stop(String),
}

struct Progress {
    events: Option<UnboundedSender<OrganizeProgressEvent>>,
    seq: u64,
    session_id: String,
    run_id: String,
}

impl Progress {
    // reuse-ignore: progress event builder for the organizer runner; undo has its own event shape
    fn emit(
        &mut self,
        status: OrganizeRunStatus,
        entries: &[OrganizeJournalEntry],
        error_code: Option<&str>,
    ) {
        let Some(tx) = &self.events else {
            return;
        };
        self.seq = self.seq.saturating_add(1);
        let total = u32::try_from(entries.len()).unwrap_or(u32::MAX);
        let done = u32::try_from(
            entries
                .iter()
                .filter(|entry| {
                    matches!(
                        entry.outcome,
                        OrganizeEntryOutcome::Moved
                            | OrganizeEntryOutcome::Failed
                            | OrganizeEntryOutcome::SkippedChanged
                            | OrganizeEntryOutcome::SkippedUnfinished
                            | OrganizeEntryOutcome::Left
                            | OrganizeEntryOutcome::Undone
                    )
                })
                .count(),
        )
        .unwrap_or(u32::MAX);
        let moved = u32::try_from(
            entries
                .iter()
                .filter(|entry| entry.outcome == OrganizeEntryOutcome::Moved)
                .count(),
        )
        .unwrap_or(u32::MAX);
        let skipped = u32::try_from(
            entries
                .iter()
                .filter(|entry| {
                    matches!(
                        entry.outcome,
                        OrganizeEntryOutcome::SkippedChanged
                            | OrganizeEntryOutcome::SkippedUnfinished
                            | OrganizeEntryOutcome::Left
                    )
                })
                .count(),
        )
        .unwrap_or(u32::MAX);
        let failed = u32::try_from(
            entries
                .iter()
                .filter(|entry| {
                    matches!(
                        entry.outcome,
                        OrganizeEntryOutcome::Failed | OrganizeEntryOutcome::Unknown
                    )
                })
                .count(),
        )
        .unwrap_or(u32::MAX);
        let _ = tx.send(OrganizeProgressEvent {
            session_id: self.session_id.clone(),
            run_id: self.run_id.clone(),
            seq: self.seq,
            status,
            total,
            done,
            moved,
            skipped,
            failed,
            error_code: error_code.map(str::to_owned),
        });
    }
}

struct Runner {
    service: Arc<LibraryService>,
    store: Arc<dyn crate::library::LibraryStore>,
    cloud: Arc<dyn OrganizeCloud>,
    session: String,
    epoch: u64,
    account: String,
    run: OrganizeRun,
}

pub(super) fn stops_run_at_once(error: &DomainError) -> bool {
    matches!(
        error,
        DomainError::SessionChanged
            | DomainError::StaleSession
            | DomainError::UploadLimitExceeded
            | DomainError::RateLimited
            | DomainError::DestinationUnavailable
            | DomainError::OutcomeUnknown
    )
}

pub(super) fn new_request_id(run_id: &str, seq: u32, now: i64) -> String {
    let tag = crate::shared::ids::new_id(format!("organize:{run_id}:{seq}:{now}").as_bytes());
    format!("org:{run_id}:{seq}:{tag}")
}

pub(super) async fn reconcile_request(
    cloud: &Arc<dyn OrganizeCloud>,
    session: &str,
    request_id: &str,
) -> Result<Option<OrganizeMutationOutcome>, DomainError> {
    let receipt = match cloud.pending_receipt(session, request_id).await {
        Ok(receipt) => receipt,
        Err(DomainError::OperationNotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    match cloud.reconcile_mutation(session, &receipt).await {
        Ok(outcome) => Ok(Some(outcome)),
        Err(DomainError::OperationNotFound) => Ok(None),
        Err(error) => Err(error),
    }
}

fn terminal(outcome: OrganizeEntryOutcome) -> bool {
    matches!(
        outcome,
        OrganizeEntryOutcome::Moved
            | OrganizeEntryOutcome::Undone
            | OrganizeEntryOutcome::SkippedChanged
            | OrganizeEntryOutcome::SkippedUnfinished
            | OrganizeEntryOutcome::Left
    )
}

impl Runner {
    fn now(&self) -> i64 {
        self.store.now_ms()
    }

    async fn save_entry(&self, entry: &OrganizeJournalEntry) -> Result<(), DomainError> {
        let store = Arc::clone(&self.store);
        let account = self.account.clone();
        let entry = entry.clone();
        crate::shared::store_call::store_call(move || store.organize_save_entry(&account, &entry))
            .await
    }

    async fn save_run(
        &self,
        status: OrganizeRunStatus,
        error_code: Option<&str>,
        finished_at: Option<i64>,
    ) -> Result<(), DomainError> {
        let store = Arc::clone(&self.store);
        let account = self.account.clone();
        let run_id = self.run.run_id.clone();
        let error_code = error_code.map(str::to_owned);
        let updated_at = self.now();
        crate::shared::store_call::store_call(move || {
            store.organize_save_run(
                &account,
                &run_id,
                status,
                error_code.as_deref(),
                finished_at,
                updated_at,
            )
        })
        .await
    }

    async fn reuse_folder(&self, folder_name: &str) -> Result<Option<String>, DomainError> {
        let entries = self
            .cloud
            .list_live(&self.session, &self.run.destination_id)
            .await?;
        let folded = crate::search::fold_name(folder_name);
        let mut folders: Vec<OrganizeCloudEntry> = entries
            .into_iter()
            .filter(|entry| entry.folder && crate::search::fold_name(&entry.name) == folded)
            .collect();
        if folders.len() != 1 {
            return Ok(None);
        }
        let Some(candidate) = folders.pop() else {
            return Ok(None);
        };
        let created_after = candidate
            .created_at
            .as_deref()
            .and_then(mypikpak_domain::time::parse_rfc3339_utc_ms)
            .is_some_and(|at| at >= self.run.started_at);
        if !created_after {
            return Ok(None);
        }
        let children = self
            .cloud
            .list_live(&self.session, &candidate.entry_id)
            .await?;
        if children.is_empty() {
            Ok(Some(candidate.entry_id))
        } else {
            Ok(None)
        }
    }

    // reuse-ignore: journal-backed folder creation for LIB-B39; undo is a separate reverse pass
    async fn ensure_folder(&self, entry: &mut OrganizeJournalEntry) -> Result<String, DomainError> {
        if let Some(id) = &entry.made_folder {
            return Ok(id.clone());
        }
        if matches!(
            entry.outcome,
            OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
        ) && let Some(request_id) = entry.request_id.clone()
        {
            match reconcile_request(&self.cloud, &self.session, &request_id).await? {
                Some(OrganizeMutationOutcome::Succeeded {
                    entry_id: Some(id), ..
                }) => {
                    entry.made_folder = Some(id.clone());
                    entry.outcome = OrganizeEntryOutcome::Moved;
                    entry.updated_at = self.now();
                    self.save_entry(entry).await?;
                    return Ok(id);
                }
                Some(OrganizeMutationOutcome::Failed) => {
                    entry.outcome = OrganizeEntryOutcome::Failed;
                    entry.updated_at = self.now();
                    self.save_entry(entry).await?;
                    return Err(DomainError::RequestConflict);
                }
                _ => {}
            }
        }
        if let Some(id) = self.reuse_folder(&entry.name).await? {
            entry.made_folder = Some(id.clone());
            entry.outcome = OrganizeEntryOutcome::Moved;
            entry.updated_at = self.now();
            self.save_entry(entry).await?;
            return Ok(id);
        }
        let request_id = new_request_id(&self.run.run_id, entry.seq, self.now());
        entry.request_id = Some(request_id.clone());
        entry.outcome = OrganizeEntryOutcome::Pending;
        entry.updated_at = self.now();
        self.save_entry(entry).await?;
        let result = self
            .cloud
            .create_folder(
                &self.session,
                &request_id,
                &self.run.destination_id,
                &entry.name,
            )
            .await;
        let outcome = match result {
            Ok(OrganizeMutationOutcome::Unknown) | Err(DomainError::MutationUnknown) => {
                match reconcile_request(&self.cloud, &self.session, &request_id).await? {
                    Some(outcome) => outcome,
                    None => OrganizeMutationOutcome::Unknown,
                }
            }
            Ok(outcome) => outcome,
            Err(error) => {
                entry.outcome = OrganizeEntryOutcome::Failed;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                return Err(error);
            }
        };
        match outcome {
            OrganizeMutationOutcome::Succeeded {
                entry_id: Some(id), ..
            } => {
                entry.made_folder = Some(id.clone());
                entry.outcome = OrganizeEntryOutcome::Moved;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                Ok(id)
            }
            OrganizeMutationOutcome::Succeeded { entry_id: None, .. }
            | OrganizeMutationOutcome::Failed => {
                entry.outcome = OrganizeEntryOutcome::Failed;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                Err(DomainError::RequestConflict)
            }
            OrganizeMutationOutcome::Unknown => {
                if let Some(id) = self.reuse_folder(&entry.name).await? {
                    entry.made_folder = Some(id.clone());
                    entry.outcome = OrganizeEntryOutcome::Moved;
                    entry.updated_at = self.now();
                    self.save_entry(entry).await?;
                    return Ok(id);
                }
                entry.outcome = OrganizeEntryOutcome::Unknown;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                Err(DomainError::OutcomeUnknown)
            }
        }
    }

    fn group_has_unfinished_write(
        &self,
        entries: &[&OrganizeJournalEntry],
    ) -> Result<bool, DomainError> {
        let ops = self.store.list_incomplete(&self.account)?;
        Ok(entries.iter().any(|entry| {
            if entry.is_folder_create {
                return false;
            }
            ops.iter().any(|op| {
                op.folder_id == entry.entry_id
                    || op.folder_id == entry.parent_before
                    || op.payload.video_id.as_deref() == Some(entry.entry_id.as_str())
            })
        }))
    }

    // reuse-ignore: organizer group runner under the library write lock; undo reverses journal rows
    async fn run_group(
        &self,
        all: &mut [OrganizeJournalEntry],
        indices: &[usize],
        stop: &Arc<std::sync::atomic::AtomicBool>,
        progress: &mut Progress,
        consecutive: &mut u32,
    ) -> Result<GroupEnd, DomainError> {
        if indices.iter().all(|&idx| terminal(all[idx].outcome)) {
            return Ok(GroupEnd::Continue);
        }
        if stop.load(Ordering::SeqCst) {
            return Ok(GroupEnd::Stop("stopped".to_owned()));
        }
        {
            let refs: Vec<&OrganizeJournalEntry> = indices.iter().map(|&idx| &all[idx]).collect();
            if self.group_has_unfinished_write(&refs)? {
                let now = self.now();
                for &idx in indices {
                    if !terminal(all[idx].outcome) {
                        all[idx].outcome = OrganizeEntryOutcome::SkippedUnfinished;
                        all[idx].updated_at = now;
                        let entry = all[idx].clone();
                        self.save_entry(&entry).await?;
                    }
                }
                progress.emit(OrganizeRunStatus::Running, all, None);
                return Ok(GroupEnd::Continue);
            }
        }

        let mut changed = false;
        let mut read_failure: Option<DomainError> = None;
        for &idx in indices {
            if all[idx].is_folder_create
                || terminal(all[idx].outcome)
                || all[idx].outcome != OrganizeEntryOutcome::Planned
            {
                continue;
            }
            match self.cloud.entry(&self.session, &all[idx].entry_id).await {
                Ok(Some(current)) => {
                    if current.parent_id.as_deref() != Some(all[idx].parent_before.as_str())
                        || current.name != all[idx].name
                    {
                        changed = true;
                        break;
                    }
                }
                Ok(None) => {
                    changed = true;
                    break;
                }
                Err(error) if stops_run_at_once(&error) => {
                    return Ok(GroupEnd::Stop(
                        crate::transfers::stable_code(error).to_owned(),
                    ));
                }
                Err(error) => {
                    read_failure = Some(error);
                    break;
                }
            }
        }
        if changed {
            let now = self.now();
            for &index in indices {
                if !terminal(all[index].outcome) {
                    all[index].outcome = OrganizeEntryOutcome::SkippedChanged;
                    all[index].updated_at = now;
                    let entry = all[index].clone();
                    self.save_entry(&entry).await?;
                }
            }
            progress.emit(OrganizeRunStatus::Running, all, None);
            return Ok(GroupEnd::Continue);
        }
        if read_failure.is_some() {
            let now = self.now();
            for &index in indices {
                if all[index].outcome == OrganizeEntryOutcome::Planned {
                    all[index].outcome = OrganizeEntryOutcome::Failed;
                    all[index].updated_at = now;
                    let entry = all[index].clone();
                    self.save_entry(&entry).await?;
                }
            }
            *consecutive = consecutive.saturating_add(1);
            progress.emit(OrganizeRunStatus::Running, all, None);
            if *consecutive >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
            }
            return Ok(GroupEnd::Continue);
        }

        let creation_idx = indices
            .iter()
            .copied()
            .find(|&idx| all[idx].is_folder_create);
        if let Some(idx) = creation_idx {
            match self.ensure_folder(&mut all[idx]).await {
                Ok(folder_id) => {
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
                Err(error) => {
                    let now = self.now();
                    let stop_now = stops_run_at_once(&error);
                    for &index in indices {
                        if !terminal(all[index].outcome) {
                            all[index].outcome = if stop_now {
                                OrganizeEntryOutcome::Unknown
                            } else {
                                OrganizeEntryOutcome::Left
                            };
                            all[index].updated_at = now;
                            let entry = all[index].clone();
                            self.save_entry(&entry).await?;
                        }
                    }
                    *consecutive = consecutive.saturating_add(1);
                    progress.emit(OrganizeRunStatus::Running, all, None);
                    if stops_run_at_once(&error) {
                        return Ok(GroupEnd::Stop(
                            crate::transfers::stable_code(error).to_owned(),
                        ));
                    }
                    if *consecutive >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                        return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                    }
                    return Ok(GroupEnd::Continue);
                }
            }
        }

        for &idx in indices {
            if all[idx].is_folder_create || terminal(all[idx].outcome) {
                continue;
            }
            if stop.load(Ordering::SeqCst) {
                return Ok(GroupEnd::Stop("stopped".to_owned()));
            }
            if let Err(error) = self
                .service
                .refence(&self.session, self.epoch, &self.account)
            {
                return Ok(GroupEnd::Stop(
                    crate::transfers::stable_code(error).to_owned(),
                ));
            }
            let entry_id = all[idx].entry_id.clone();
            let name = all[idx].name.clone();
            let parent_before = all[idx].parent_before.clone();
            let intended_parent = all[idx].intended_parent.clone();
            if intended_parent.is_empty() {
                all[idx].outcome = OrganizeEntryOutcome::Left;
                all[idx].updated_at = self.now();
                let entry = all[idx].clone();
                self.save_entry(&entry).await?;
                progress.emit(OrganizeRunStatus::Running, all, None);
                continue;
            }
            if matches!(
                all[idx].outcome,
                OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
            ) && let Some(request_id) = all[idx].request_id.clone()
            {
                match reconcile_request(&self.cloud, &self.session, &request_id).await {
                    Ok(Some(OrganizeMutationOutcome::Succeeded { .. })) => {
                        all[idx].outcome = OrganizeEntryOutcome::Moved;
                        all[idx].updated_at = self.now();
                        let entry = all[idx].clone();
                        self.save_entry(&entry).await?;
                        *consecutive = 0;
                        progress.emit(OrganizeRunStatus::Running, all, None);
                        continue;
                    }
                    Ok(Some(OrganizeMutationOutcome::Failed)) => {
                        all[idx].outcome = OrganizeEntryOutcome::Failed;
                        all[idx].updated_at = self.now();
                        let entry = all[idx].clone();
                        self.save_entry(&entry).await?;
                        *consecutive = consecutive.saturating_add(1);
                        progress.emit(OrganizeRunStatus::Running, all, None);
                        if *consecutive >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                            return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                        }
                        continue;
                    }
                    Ok(Some(OrganizeMutationOutcome::Unknown)) | Ok(None) => {}
                    Err(error) if stops_run_at_once(&error) => {
                        return Ok(GroupEnd::Stop(
                            crate::transfers::stable_code(error).to_owned(),
                        ));
                    }
                    Err(_) => {}
                }
            }

            let current = match self.cloud.entry(&self.session, &entry_id).await {
                Ok(current) => current,
                Err(error) if stops_run_at_once(&error) => {
                    return Ok(GroupEnd::Stop(
                        crate::transfers::stable_code(error).to_owned(),
                    ));
                }
                Err(_) => {
                    all[idx].outcome = OrganizeEntryOutcome::Failed;
                    all[idx].updated_at = self.now();
                    let entry = all[idx].clone();
                    self.save_entry(&entry).await?;
                    *consecutive = consecutive.saturating_add(1);
                    progress.emit(OrganizeRunStatus::Running, all, None);
                    if *consecutive >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                        return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                    }
                    continue;
                }
            };
            let Some(current) = current else {
                all[idx].outcome = OrganizeEntryOutcome::Failed;
                all[idx].updated_at = self.now();
                let entry = all[idx].clone();
                self.save_entry(&entry).await?;
                *consecutive = consecutive.saturating_add(1);
                progress.emit(OrganizeRunStatus::Running, all, None);
                if *consecutive >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                    return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                }
                continue;
            };
            if current.parent_id.as_deref() == Some(intended_parent.as_str()) {
                all[idx].outcome = OrganizeEntryOutcome::Moved;
                all[idx].updated_at = self.now();
                let entry = all[idx].clone();
                self.save_entry(&entry).await?;
                *consecutive = 0;
                progress.emit(OrganizeRunStatus::Running, all, None);
                continue;
            }
            if current.parent_id.as_deref() != Some(parent_before.as_str()) || current.name != name
            {
                all[idx].outcome = OrganizeEntryOutcome::SkippedChanged;
                all[idx].updated_at = self.now();
                let entry = all[idx].clone();
                self.save_entry(&entry).await?;
                progress.emit(OrganizeRunStatus::Running, all, None);
                continue;
            }
            if parent_before == intended_parent {
                all[idx].outcome = OrganizeEntryOutcome::Moved;
                all[idx].updated_at = self.now();
                let entry = all[idx].clone();
                self.save_entry(&entry).await?;
                *consecutive = 0;
                progress.emit(OrganizeRunStatus::Running, all, None);
                continue;
            }
            let request_id = new_request_id(&self.run.run_id, all[idx].seq, self.now());
            all[idx].request_id = Some(request_id.clone());
            all[idx].outcome = OrganizeEntryOutcome::Pending;
            all[idx].updated_at = self.now();
            let pending = all[idx].clone();
            self.save_entry(&pending).await?;
            let result = self
                .cloud
                .move_entry(&self.session, &request_id, &entry_id, &intended_parent)
                .await;
            if let Err(error) = &result
                && *error != DomainError::MutationUnknown
            {
                let error = *error;
                if stops_run_at_once(&error) {
                    return Ok(GroupEnd::Stop(
                        crate::transfers::stable_code(error).to_owned(),
                    ));
                }
                all[idx].outcome = OrganizeEntryOutcome::Failed;
                all[idx].updated_at = self.now();
                let entry = all[idx].clone();
                self.save_entry(&entry).await?;
                *consecutive = consecutive.saturating_add(1);
                progress.emit(OrganizeRunStatus::Running, all, None);
                if *consecutive >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                    return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
                }
                continue;
            }
            let outcome = match result {
                Ok(OrganizeMutationOutcome::Unknown) | Err(DomainError::MutationUnknown) => {
                    match reconcile_request(&self.cloud, &self.session, &request_id).await {
                        Ok(Some(outcome)) => Some(outcome),
                        Ok(None) => None,
                        Err(error) if stops_run_at_once(&error) => {
                            return Ok(GroupEnd::Stop(
                                crate::transfers::stable_code(error).to_owned(),
                            ));
                        }
                        Err(_) => None,
                    }
                }
                Ok(outcome) => Some(outcome),
                Err(_) => None,
            };
            match outcome {
                Some(OrganizeMutationOutcome::Succeeded { .. }) => {
                    all[idx].outcome = OrganizeEntryOutcome::Moved;
                    all[idx].updated_at = self.now();
                    let entry = all[idx].clone();
                    self.save_entry(&entry).await?;
                    *consecutive = 0;
                }
                Some(OrganizeMutationOutcome::Failed) => {
                    all[idx].outcome = OrganizeEntryOutcome::Failed;
                    all[idx].updated_at = self.now();
                    let entry = all[idx].clone();
                    self.save_entry(&entry).await?;
                    *consecutive = consecutive.saturating_add(1);
                }
                Some(OrganizeMutationOutcome::Unknown) | None => {
                    let moved = match self.cloud.entry(&self.session, &entry_id).await {
                        Ok(Some(current)) => {
                            current.parent_id.as_deref() == Some(intended_parent.as_str())
                        }
                        _ => false,
                    };
                    if moved {
                        all[idx].outcome = OrganizeEntryOutcome::Moved;
                        *consecutive = 0;
                    } else {
                        all[idx].outcome = OrganizeEntryOutcome::Unknown;
                        *consecutive = consecutive.saturating_add(1);
                    }
                    all[idx].updated_at = self.now();
                    let entry = all[idx].clone();
                    self.save_entry(&entry).await?;
                }
            }
            progress.emit(OrganizeRunStatus::Running, all, None);
            if *consecutive >= crate::limits::LIBRARY_ORGANIZE_MAX_FAILURES {
                return Ok(GroupEnd::Stop("too_many_failures".to_owned()));
            }
        }
        Ok(GroupEnd::Continue)
    }
}

// reuse-ignore: organizer background run loop; organize_undo is the separate reverse pass
#[allow(clippy::too_many_arguments)]
async fn run_task(
    service: Arc<LibraryService>,
    session: String,
    epoch: u64,
    account: String,
    run_id: String,
    cloud: Arc<dyn OrganizeCloud>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    events: Option<UnboundedSender<OrganizeProgressEvent>>,
) {
    let store = Arc::clone(&service.store);
    let account_load = account.clone();
    let run_load = run_id.clone();
    let run = match crate::shared::store_call::store_call(move || {
        store.organize_get_run(&account_load, &run_load)
    })
    .await
    {
        Ok(Some(run)) => run,
        _ => {
            let store_fail = Arc::clone(&service.store);
            let account_fail = account.clone();
            let run_fail = run_id.clone();
            let now = store_fail.now_ms();
            let _ = crate::shared::store_call::store_call(move || {
                store_fail.organize_save_run(
                    &account_fail,
                    &run_fail,
                    OrganizeRunStatus::Stopped,
                    Some("storage_failed"),
                    None,
                    now,
                )
            })
            .await;
            service.organize_state.clear_active(&session, &run_id);
            return;
        }
    };
    let store_entries = Arc::clone(&service.store);
    let account_entries = account.clone();
    let run_entries = run_id.clone();
    let mut all = match crate::shared::store_call::store_call(move || {
        store_entries.organize_list_entries(&account_entries, &run_entries)
    })
    .await
    {
        Ok(entries) => entries,
        Err(_) => {
            let store_fail = Arc::clone(&service.store);
            let account_fail = account.clone();
            let run_fail = run_id.clone();
            let now = store_fail.now_ms();
            let _ = crate::shared::store_call::store_call(move || {
                store_fail.organize_save_run(
                    &account_fail,
                    &run_fail,
                    OrganizeRunStatus::Stopped,
                    Some("storage_failed"),
                    None,
                    now,
                )
            })
            .await;
            service.organize_state.clear_active(&session, &run_id);
            return;
        }
    };
    let runner = Runner {
        service: Arc::clone(&service),
        store: Arc::clone(&service.store),
        cloud,
        session: session.clone(),
        epoch,
        account,
        run,
    };
    let mut progress = Progress {
        events,
        seq: 0,
        session_id: session.clone(),
        run_id: run_id.clone(),
    };
    progress.emit(OrganizeRunStatus::Running, &all, None);

    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut slots: HashMap<String, usize> = HashMap::new();
    for (index, entry) in all.iter().enumerate() {
        let slot = match slots.get(&entry.group_key) {
            Some(slot) => *slot,
            None => {
                let slot = groups.len();
                slots.insert(entry.group_key.clone(), slot);
                groups.push(Vec::new());
                slot
            }
        };
        groups[slot].push(index);
    }
    let mut consecutive: u32 = 0;
    let mut stopped: Option<String> = None;
    for indices in groups {
        if stop.load(Ordering::SeqCst) {
            stopped = Some("stopped".to_owned());
            break;
        }
        if let Err(error) = service.refence(&session, epoch, &runner.account) {
            stopped = Some(crate::transfers::stable_code(error).to_owned());
            break;
        }
        let outcome = {
            let _write = service.writes.lock().await;
            runner
                .run_group(&mut all, &indices, &stop, &mut progress, &mut consecutive)
                .await
        };
        match outcome {
            Ok(GroupEnd::Continue) => {}
            Ok(GroupEnd::Stop(error_code)) => {
                stopped = Some(error_code);
                break;
            }
            Err(error) => {
                stopped = Some(crate::transfers::stable_code(error).to_owned());
                break;
            }
        }
        tokio::task::yield_now().await;
    }
    match stopped {
        Some(error_code) => {
            let _ = runner
                .save_run(OrganizeRunStatus::Stopped, Some(&error_code), None)
                .await;
            progress.emit(OrganizeRunStatus::Stopped, &all, Some(&error_code));
        }
        None => {
            let now = runner.now();
            let _ = runner
                .save_run(OrganizeRunStatus::Done, None, Some(now))
                .await;
            progress.emit(OrganizeRunStatus::Done, &all, None);
        }
    }
    service.organize_state.clear_active(&session, &run_id);
}

// reuse-ignore: journal row builder from a preview plan; organize_plan computes the rows
fn plan_entries(
    plan: &mypikpak_domain::library::OrganizePlan,
    selected_rows: Option<&[String]>,
    run_id: &str,
    now: i64,
) -> Result<Vec<OrganizeJournalEntry>, DomainError> {
    let selected: Option<std::collections::HashSet<&str>> =
        selected_rows.map(|rows| rows.iter().map(String::as_str).collect());
    let mut entries = Vec::new();
    let mut seq: u32 = 0;
    for row in &plan.rows {
        let chosen =
            match &selected {
                Some(selected) => selected.contains(row.row_id().as_str())
                    && (row.decision != mypikpak_domain::library::OrganizeDecision::LeftOut
                        || row.reason
                            == Some(
                                mypikpak_domain::library::OrganizeReason::SameNumberDifferentName,
                            ))
                    && row.shape.is_some(),
                None => row.ticked && row.shape.is_some(),
            };
        if !chosen {
            continue;
        }
        let Some(shape) = row.shape else {
            continue;
        };
        let group_key = row.row_id();
        let next = |seq: &mut u32| -> Result<u32, DomainError> {
            let value = *seq;
            *seq = seq.checked_add(1).ok_or(DomainError::StorageFailed)?;
            Ok(value)
        };
        match shape {
            mypikpak_domain::library::OrganizeDecision::Pair => {
                let Some(unit) = row
                    .entries
                    .iter()
                    .find(|entry| entry.kind == mypikpak_domain::library::OrganizeEntryKind::Unit)
                else {
                    continue;
                };
                for entry in row
                    .entries
                    .iter()
                    .filter(|entry| entry.kind != mypikpak_domain::library::OrganizeEntryKind::Unit)
                {
                    entries.push(OrganizeJournalEntry {
                        run_id: run_id.to_owned(),
                        seq: next(&mut seq)?,
                        group_key: group_key.clone(),
                        entry_id: entry.entry_id.clone(),
                        name: entry.name.clone(),
                        parent_before: entry.parent_id.clone(),
                        intended_parent: unit.entry_id.clone(),
                        request_id: None,
                        outcome: OrganizeEntryOutcome::Planned,
                        made_folder: None,
                        is_folder_create: false,
                        updated_at: now,
                    });
                }
                entries.push(OrganizeJournalEntry {
                    run_id: run_id.to_owned(),
                    seq: next(&mut seq)?,
                    group_key: group_key.clone(),
                    entry_id: unit.entry_id.clone(),
                    name: unit.name.clone(),
                    parent_before: unit.parent_id.clone(),
                    intended_parent: plan.destination_id.clone(),
                    request_id: None,
                    outcome: OrganizeEntryOutcome::Planned,
                    made_folder: None,
                    is_folder_create: false,
                    updated_at: now,
                });
            }
            mypikpak_domain::library::OrganizeDecision::OwnFolder => {
                let Some(target) = row.target_folder_name.clone() else {
                    continue;
                };
                let create_seq = next(&mut seq)?;
                entries.push(OrganizeJournalEntry {
                    run_id: run_id.to_owned(),
                    seq: create_seq,
                    group_key: group_key.clone(),
                    entry_id: format!("make:{create_seq}"),
                    name: target,
                    parent_before: plan.destination_id.clone(),
                    intended_parent: plan.destination_id.clone(),
                    request_id: None,
                    outcome: OrganizeEntryOutcome::Planned,
                    made_folder: None,
                    is_folder_create: true,
                    updated_at: now,
                });
                for entry in row
                    .entries
                    .iter()
                    .filter(|entry| entry.kind != mypikpak_domain::library::OrganizeEntryKind::Unit)
                {
                    entries.push(OrganizeJournalEntry {
                        run_id: run_id.to_owned(),
                        seq: next(&mut seq)?,
                        group_key: group_key.clone(),
                        entry_id: entry.entry_id.clone(),
                        name: entry.name.clone(),
                        parent_before: entry.parent_id.clone(),
                        intended_parent: String::new(),
                        request_id: None,
                        outcome: OrganizeEntryOutcome::Planned,
                        made_folder: None,
                        is_folder_create: false,
                        updated_at: now,
                    });
                }
            }
            mypikpak_domain::library::OrganizeDecision::MoveOnly => {
                let Some(unit) = row
                    .entries
                    .iter()
                    .find(|entry| entry.kind == mypikpak_domain::library::OrganizeEntryKind::Unit)
                else {
                    continue;
                };
                entries.push(OrganizeJournalEntry {
                    run_id: run_id.to_owned(),
                    seq: next(&mut seq)?,
                    group_key: group_key.clone(),
                    entry_id: unit.entry_id.clone(),
                    name: unit.name.clone(),
                    parent_before: unit.parent_id.clone(),
                    intended_parent: plan.destination_id.clone(),
                    request_id: None,
                    outcome: OrganizeEntryOutcome::Planned,
                    made_folder: None,
                    is_folder_create: false,
                    updated_at: now,
                });
            }
            mypikpak_domain::library::OrganizeDecision::LeftOut => {}
        }
    }
    Ok(entries)
}

impl LibraryService {
    // reuse-ignore: organizer run start; actor photo start owns a different job and lifetime
    pub async fn organize_start(
        self: &Arc<Self>,
        expected: &str,
        plan_id: &str,
        selected_rows: Option<Vec<String>>,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> Result<String, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        let cloud = self.organize_state.cloud()?;
        let plan = self.organize_state.plan(expected, epoch, plan_id)?;
        let store = Arc::clone(&self.store);
        let account_lookup = account.clone();
        let plan_lookup = plan_id.to_owned();
        if let Some(existing) = crate::shared::store_call::store_call(move || {
            store.organize_get_run_for_plan(&account_lookup, &plan_lookup)
        })
        .await?
        {
            return Ok(existing.run_id);
        }
        if self.organize_state.active_run(expected).is_some() {
            return Err(DomainError::RequestConflict);
        }
        let now = self.store.now_ms();
        let run_id = crate::shared::ids::new_id(
            format!("organize-run:{expected}:{epoch}:{plan_id}:{now}").as_bytes(),
        );
        let entries = plan_entries(&plan, selected_rows.as_deref(), &run_id, now)?;
        let run = OrganizeRun {
            run_id: run_id.clone(),
            plan_id: plan_id.to_owned(),
            status: OrganizeRunStatus::Running,
            destination_id: plan.destination_id.clone(),
            all_together: plan.all_together,
            created_at: now,
            started_at: now,
            updated_at: now,
            finished_at: None,
            error_code: None,
        };
        self.refence(expected, epoch, &account)?;
        let store_insert = Arc::clone(&self.store);
        let account_insert = account.clone();
        let run_insert = run.clone();
        let entries_insert = entries.clone();
        crate::shared::store_call::store_call(move || {
            store_insert.organize_insert_run(&account_insert, &run_insert, &entries_insert)
        })
        .await?;
        let stop = self.organize_state.set_active(expected, &run_id);
        let service = Arc::clone(self);
        let session = expected.to_owned();
        let account_task = account.clone();
        let run_task_id = run_id.clone();
        self.tasks
            .spawn("library.organize-run", TaskScope::Global, async move {
                run_task(
                    service,
                    session,
                    epoch,
                    account_task,
                    run_task_id,
                    cloud,
                    stop,
                    events,
                )
                .await;
            });
        Ok(run_id)
    }

    // reuse-ignore: organizer resume entry; undo is the separate reverse entry point
    pub async fn organize_resume(
        self: &Arc<Self>,
        expected: &str,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> Result<String, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        let cloud = self.organize_state.cloud()?;
        if self.organize_state.active_run(expected).is_some() {
            return Err(DomainError::RequestConflict);
        }
        let store = Arc::clone(&self.store);
        let account_runs = account.clone();
        let runs =
            crate::shared::store_call::store_call(move || store.organize_list_runs(&account_runs))
                .await?;
        let unfinished = runs
            .into_iter()
            .filter(|run| {
                matches!(
                    run.status,
                    OrganizeRunStatus::Planned
                        | OrganizeRunStatus::Running
                        | OrganizeRunStatus::Stopped
                        | OrganizeRunStatus::Failed
                )
            })
            .max_by(|left, right| {
                left.updated_at
                    .cmp(&right.updated_at)
                    .then_with(|| left.run_id.cmp(&right.run_id))
            });
        let Some(run) = unfinished else {
            return Err(DomainError::OperationNotFound);
        };
        let run_id = run.run_id.clone();
        let store_save = Arc::clone(&self.store);
        let account_save = account.clone();
        let run_save = run_id.clone();
        let now = self.store.now_ms();
        crate::shared::store_call::store_call(move || {
            store_save.organize_save_run(
                &account_save,
                &run_save,
                OrganizeRunStatus::Running,
                None,
                None,
                now,
            )
        })
        .await?;
        self.refence(expected, epoch, &account)?;
        let stop = self.organize_state.set_active(expected, &run_id);
        let service = Arc::clone(self);
        let session = expected.to_owned();
        let account_task = account.clone();
        let run_task_id = run_id.clone();
        self.tasks
            .spawn("library.organize-run", TaskScope::Global, async move {
                run_task(
                    service,
                    session,
                    epoch,
                    account_task,
                    run_task_id,
                    cloud,
                    stop,
                    events,
                )
                .await;
            });
        Ok(run_id)
    }

    // reuse-ignore: organizer stop flag and journal status; undo is the reverse entry point
    pub fn organize_stop(&self, expected: &str, run_id: Option<&str>) -> Result<(), DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        if self.organize_state.stop_active(expected, run_id) {
            return Ok(());
        }
        let target = match run_id {
            Some(run_id) => self.store.organize_get_run(&account, run_id)?,
            None => self
                .store
                .organize_list_runs(&account)?
                .into_iter()
                .filter(|run| {
                    matches!(
                        run.status,
                        OrganizeRunStatus::Planned | OrganizeRunStatus::Running
                    )
                })
                .max_by(|left, right| left.updated_at.cmp(&right.updated_at)),
        };
        if let Some(run) = target
            && matches!(
                run.status,
                OrganizeRunStatus::Planned | OrganizeRunStatus::Running
            )
        {
            let now = self.store.now_ms();
            self.store.organize_save_run(
                &account,
                &run.run_id,
                OrganizeRunStatus::Stopped,
                Some("stopped"),
                None,
                now,
            )?;
        }
        self.refence(expected, epoch, &account)
    }

    /// Test hook: lets a test queue behind the same per-group library write
    /// lock a scrape write uses (LIB-B38).
    #[doc(hidden)]
    pub async fn organize_write_lock_for_test(&self) -> tokio::sync::OwnedMutexGuard<()> {
        Arc::clone(&self.writes).lock_owned().await
    }

    // reuse-ignore: organizer status read; undo is the reverse entry point
    pub fn organize_status(
        &self,
        expected: &str,
    ) -> Result<Option<OrganizeStatusView>, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        let runs = self.store.organize_list_runs(&account)?;
        let unfinished = runs
            .iter()
            .filter(|run| {
                matches!(
                    run.status,
                    OrganizeRunStatus::Planned
                        | OrganizeRunStatus::Running
                        | OrganizeRunStatus::Stopped
                        | OrganizeRunStatus::Undoing
                        | OrganizeRunStatus::Failed
                )
            })
            .max_by(|left, right| {
                left.updated_at
                    .cmp(&right.updated_at)
                    .then_with(|| left.run_id.cmp(&right.run_id))
            });
        let chosen = unfinished.cloned().or_else(|| {
            runs.into_iter().max_by(|left, right| {
                left.updated_at
                    .cmp(&right.updated_at)
                    .then_with(|| left.run_id.cmp(&right.run_id))
            })
        });
        let view = match chosen {
            Some(run) => {
                let entries = self.store.organize_list_entries(&account, &run.run_id)?;
                Some(OrganizeStatusView { run, entries })
            }
            None => None,
        };
        self.refence(expected, epoch, &account)?;
        Ok(view)
    }
}
