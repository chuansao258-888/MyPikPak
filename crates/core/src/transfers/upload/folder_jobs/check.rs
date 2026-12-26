//! LUP-B18: the fresh source walk and the cloud listing determine final counts.

use std::collections::{HashMap, HashSet};

use mypikpak_domain::{
    drive::{DriveEntry, EntryKind},
    error::DomainError,
    transfers::{UploadFolderJobRecord, UploadFolderJobState},
};

use super::{
    feeder::{job_relative_dir, path_of},
    runs::{FolderRun, FolderRunGuard, FolderRunResult},
};
use crate::transfers::{
    engine::core::Engine,
    ports::{FolderDirEntry, SourceGrants, UploadRemote},
    state::{MISSING_AFTER_RETRY, candidate_name},
    store_call::store_call,
    upload::{UploadCompletionSlot, runner::UploadFence},
};

#[derive(Default)]
pub(in crate::transfers) struct FolderCheckResult {
    total: u64,
    bytes_total: u64,
    landed: u64,
    bytes_landed: u64,
    missing: Vec<(String, String)>,
    resend: Vec<String>,
    error: Option<DomainError>,
}

impl Engine {
    // reuse-ignore: arms the compare at the end of a job; maybe_feed arms the next portion
    pub(in crate::transfers) async fn maybe_check(&mut self) {
        if self.checking_job.is_some() || self.session_stale() || self.pace.closed() {
            return;
        }
        // LUPB3-3: also a job still counting; its count may have failed, and this walk brings the totals.
        let Some(record) = self.next_folder_job(|job| job.walk_done && job.open_tasks == 0) else {
            return;
        };
        let Some((assembly, current)) = self.upload.clone().zip(self.current.clone()) else {
            return;
        };
        let failed = store_call(&self.store, {
            let account = record.account.clone();
            let job_id = record.job_id.clone();
            move |store| store.load_upload_folder_failed_tasks(&account, &job_id)
        })
        .await;
        let Ok(failed) = failed else {
            self.stop_job(&record.job_id, "storage_failed").await;
            let _ = self
                .commands
                .send(crate::transfers::engine::core::EngineCommand::JobFileFailed);
            return;
        };
        let failed = failed
            .into_iter()
            .map(|task| (path_of(&task.relative_dir, &task.name), task.error))
            .collect();
        let fence = UploadFence {
            session: self.session.clone(),
            capability: self.capability.clone(),
            expected: current.session_id,
            epoch: current.epoch,
        };
        let run = FolderRun::new(record.job_id.clone(), current.epoch, true);
        self.checking_job = Some(run.clone());
        self.mark_job_dirty(&record.job_id);
        let guard = FolderRunGuard::new(self.commands.clone(), run);
        self.spawns.spawn(
            "transfer.upload-folder-check",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let result = compare_job_dirs(
                    assembly.source.as_ref(),
                    assembly.remote.as_ref(),
                    &assembly.completion,
                    fence,
                    &record,
                    failed,
                )
                .await
                .unwrap_or_else(|error| FolderCheckResult {
                    error: Some(error),
                    ..FolderCheckResult::default()
                });
                guard.finish(FolderRunResult::Check(Box::new(result)));
            },
        );
    }

    // reuse-ignore: ends a compare; handle_portion_ready takes in the files of a portion
    pub(super) async fn handle_check_done(&mut self, job_id: String, result: FolderCheckResult) {
        let Some((true, mut record)) = self.job_feed_state(&job_id) else {
            return;
        };
        if let Some(error) = result.error {
            self.job_list_failed(&job_id, error).await;
            return;
        }
        self.job_list_read(&job_id);
        if !result.resend.is_empty() {
            let marked = self
                .write_folder_store({
                    let account = record.account;
                    let job_id = job_id.clone();
                    move |store| store.mark_upload_folder_resend(&account, &job_id, &result.resend)
                })
                .await;
            if marked.is_err() {
                self.stop_job(&job_id, "storage_failed").await;
            } else if let Some(job) = self.folder_jobs.get_mut(&job_id) {
                job.record.resent = true;
                job.listings.clear();
                job.walk_done = false;
            }
            return;
        }
        record.files_total = Some(result.total);
        record.bytes_total = Some(result.bytes_total);
        record.files_skipped = record.files_skipped.min(result.landed);
        record.files_done = result.landed - record.files_skipped;
        record.bytes_done = result.bytes_landed;
        record.state = UploadFolderJobState::Done;
        record.reason = None;
        record.completed_at = Some(self.clock.unix_ms());
        let files_failed = result.missing.len() as u64;
        let saved = self
            .write_folder_store({
                let record = record.clone();
                move |store| store.finish_upload_folder_comparison(&record, &result.missing)
            })
            .await;
        if saved.is_err() {
            // Marks that refused the end are read after 「继续」.
            if let Some(job) = self.folder_jobs.get_mut(&job_id) {
                job.walk_done = false;
            }
            self.stop_job(&job_id, "storage_failed").await;
            return;
        }
        self.list_target_at_end(&record.account, record.target.as_ref());
        if let Some(job) = self.folder_jobs.get_mut(&job_id) {
            job.add_unsent(record.bytes_done.saturating_sub(job.record.bytes_done));
            job.record = record;
            job.files_failed = files_failed;
        }
        self.maybe_notify_drop(&job_id);
        self.mark_job_dirty(&job_id);
        self.update_counts();
    }
}

// reuse-ignore: compares the source with the listed target; the portion walk only reads the source
async fn compare_job_dirs(
    source: &dyn SourceGrants,
    remote: &dyn UploadRemote,
    index: &UploadCompletionSlot,
    fence: UploadFence,
    job: &UploadFolderJobRecord,
    failed: HashMap<String, Option<String>>,
) -> Result<FolderCheckResult, DomainError> {
    let dirs = source
        .folder_dirs(&job.source_root)
        .await
        .map_err(|_| DomainError::SourceUnreadable)?;
    let mut result = FolderCheckResult::default();
    for dir in dirs {
        let entries = match source.folder_dir_entries(&job.source_root, &dir).await {
            Ok(entries) => entries,
            Err(DomainError::SourceUnreadable) if !dir.is_empty() => {
                if !source.folder_dirs(&job.source_root).await?.contains(&dir) {
                    continue;
                }
                return Err(DomainError::SourceUnreadable);
            }
            Err(error) => return Err(error),
        };
        let remote_dir = job_relative_dir(&job.display_name, &dir);
        // LIB-B68: the index takes each complete list; parents come first in `dirs`.
        let observer = index.observer();
        let stamp = observer
            .as_ref()
            .and_then(|observer| observer.listing_started(&job.account));
        let listing = fence
            .call(
                "drive.list.children",
                remote.list_upload_target(&job.account, job.target.as_ref(), &remote_dir),
            )
            .await?;
        if let (Some(observer), Some(stamp), Some(listing)) = (&observer, stamp, &listing) {
            observer.folder_listed(&job.account, listing, stamp).await;
        }
        let children = listing.map(|listing| listing.entries).unwrap_or_default();
        let missing = missing_entries(&entries, &children);
        result.total += entries.len() as u64;
        if result.total > mypikpak_domain::limits::UPLOAD_JOB_MAX_FILES as u64 {
            return Err(DomainError::UploadLimitExceeded);
        }
        result.bytes_total += entries.iter().map(|entry| entry.size).sum::<u64>();
        result.landed += (entries.len() - missing.len()) as u64;
        result.bytes_landed += entries.iter().map(|entry| entry.size).sum::<u64>()
            - missing.iter().map(|entry| entry.size).sum::<u64>();
        for entry in missing {
            let previous = failed.get(&path_of(&remote_dir, &entry.name));
            let path = path_of(&dir, &entry.name);
            if !job.resent && previous.is_none() {
                result.resend.push(path);
            } else {
                let reason = previous
                    .and_then(|reason| reason.clone())
                    .unwrap_or_else(|| MISSING_AFTER_RETRY.into());
                result.missing.push((path, reason));
            }
        }
    }
    Ok(result)
}

/// F5: match names as a multiset per directory: exact names first, then
/// renamed children (`name(n)`) whose name is not an exact source entry; each
/// child counts once.
fn missing_entries<'a>(
    entries: &'a [FolderDirEntry],
    children: &[DriveEntry],
) -> Vec<&'a FolderDirEntry> {
    let source_names: HashSet<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    let mut available = HashMap::new();
    for child in children
        .iter()
        .filter(|child| child.kind != EntryKind::Folder)
    {
        *available
            .entry(child.name.as_str())
            .or_insert_with(HashMap::new)
            .entry(child.size_bytes.unwrap_or(0))
            .or_insert(0_usize) += 1;
    }
    let mut take = |name: &str, size: u64| {
        let Some(count) = available
            .get_mut(name)
            .and_then(|sizes| sizes.get_mut(&size))
            .filter(|count| **count > 0)
        else {
            return false;
        };
        *count -= 1;
        true
    };
    let mut missing: Vec<_> = entries
        .iter()
        .filter(|entry| !take(&entry.name, entry.size))
        .collect();
    missing.retain(|entry| {
        !(1..=crate::limits::MAX_CANDIDATE_ATTEMPTS).any(|attempt| {
            let candidate = candidate_name(&entry.name, attempt);
            !source_names.contains(candidate.as_str()) && take(&candidate, entry.size)
        })
    });
    missing
}
