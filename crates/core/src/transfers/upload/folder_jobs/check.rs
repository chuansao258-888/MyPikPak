//! LUP-B18: every target directory is listed once at its end and compared
//! with the source by name and size. What is missing is sent again once;
//! still missing afterwards, it becomes a failed row without running.

use std::{collections::HashSet, sync::Arc};

use mypikpak_domain::{error::DomainError, transfers::UploadFolderJobRecord};

use super::feeder::{job_relative_dir, path_of};
use crate::transfers::{
    engine::core::{Engine, EngineCommand},
    ports::{FolderDirEntry, FolderPortionFile, SourceGrants, UploadRemote, UploadTargetChild},
    state::{candidate_name, stable_code},
    store_call::store_call,
};

/// The outcome of one end-of-job comparison, built off the actor.
#[derive(Default)]
pub(in crate::transfers) struct FolderCheckResult {
    pub checked: Vec<String>,
    pub resent: Vec<String>,
    pub resend: Vec<FolderPortionFile>,
    pub failed: Vec<FolderPortionFile>,
    pub error: Option<String>,
}

impl Engine {
    /// LUP-B18: when the walk is done and no file of the job is open, compare
    /// its target directories with the source once.
    // reuse-ignore: arms the end-of-directory compare; parallels maybe_feed which arms portions (distinct responsibilities)
    pub(in crate::transfers) async fn maybe_check(&mut self) {
        if self.checking_job.is_some() || self.session_stale() {
            return;
        }
        let Some(job) = self
            .folder_jobs
            .values()
            .filter(|job| job.record.state.feedable() && job.walk_done && job.open_tasks == 0)
            .min_by_key(|job| job.record.position)
            .map(|job| {
                (
                    job.record.clone(),
                    job.checked_dirs.clone(),
                    job.resent_dirs.clone(),
                )
            })
        else {
            return;
        };
        let (record, checked, resent) = job;
        let Some((assembly, current)) = self.upload.clone().zip(self.current.clone()) else {
            return;
        };
        let fence = super::super::runner::UploadFence {
            session: self.session.clone(),
            capability: self.capability.clone(),
            expected: current.session_id,
            epoch: current.epoch,
        };
        // F4a: files with a final failed row are never re-sent or re-failed.
        let failed_rows = store_call(&self.store, {
            let account = record.account.clone();
            let job_id = record.job_id.clone();
            move |store| store.load_upload_folder_failed_tasks(&account, &job_id)
        })
        .await
        .unwrap_or_default();
        let failed_paths: HashSet<String> = failed_rows
            .iter()
            .map(|task| path_of(&task.relative_dir, &task.name))
            .collect();
        self.checking_job = Some(record.job_id.clone());
        let tx = self.commands.clone();
        let job_id = record.job_id.clone();
        let epoch = current.epoch;
        self.spawns.spawn(
            "transfer.upload-folder-check",
            crate::shared::tasks::TaskScope::Global,
            async move {
                // F23: the flag clears on drop, a panic in the compare included.
                let _guard = super::feeder::FolderTaskGuard {
                    tx: tx.clone(),
                    job_id: job_id.clone(),
                    checking: true,
                };
                let result = compare_job_dirs(
                    assembly.source.clone(),
                    assembly.remote.clone(),
                    fence,
                    &record,
                    checked,
                    resent,
                    failed_paths,
                )
                .await;
                let _ = tx.send(EngineCommand::UploadFolderCheckDone {
                    job_id,
                    epoch,
                    result: Box::new(result),
                });
            },
        );
    }

    // reuse-ignore: applies the end-check result; parallels handle_portion_ready for feeding (distinct responsibilities)
    pub(in crate::transfers) async fn handle_check_done(
        &mut self,
        job_id: String,
        epoch: u64,
        result: FolderCheckResult,
    ) {
        if self.current.as_ref().map(|current| current.epoch) != Some(epoch) {
            return;
        }
        if self.checking_job.as_deref() == Some(job_id.as_str()) {
            self.checking_job = None;
        }
        let Some((feedable, record)) = self.job_feed_state(&job_id) else {
            return;
        };
        if let Some(error) = result.error {
            self.stop_job(&job_id, &error);
            return;
        }
        if !feedable {
            return;
        }
        let Some(current) = self.current.clone() else {
            return;
        };
        let now = self.clock.now_ms();
        // The one re-send: missing files become tasks again (cursor stays at
        // the end of the walk). F6: the durable `resent` marker is set in the
        // same transaction as the re-send rows.
        if !result.resend.is_empty() {
            let tasks: Vec<_> = result
                .resend
                .iter()
                .map(|file| {
                    super::feeder::job_task_record(&record, file, &current.session_id, now, true)
                })
                .collect();
            let written = super::feeder::write_folder_portion(
                &self.store,
                record.account.clone(),
                &job_id,
                record.cursor.as_deref(),
                0,
                0,
                &tasks,
                true,
            )
            .await;
            match written {
                Ok(()) => {
                    if let Some(job) = self.folder_jobs.get_mut(&job_id) {
                        job.resent_dirs.extend(result.resent.iter().cloned());
                        job.record.resent = true;
                        job.open_tasks += tasks.len();
                    }
                    self.register_job_tasks(&job_id, tasks, now);
                }
                Err(error) => {
                    self.stop_job(&job_id, stable_code(error));
                    return;
                }
            }
        }
        // Still missing after the re-send: failed rows, never run. F4a: the
        // rows and the count correction are one store transaction.
        if !result.failed.is_empty() {
            let mut tasks: Vec<_> = result
                .failed
                .iter()
                .map(|file| {
                    super::feeder::job_task_record(&record, file, &current.session_id, now, true)
                })
                .collect();
            for task in &mut tasks {
                task.state = mypikpak_domain::transfers::TransferState::Failed;
                task.error = Some("missing_after_retry".into());
            }
            let failed_count = tasks.len() as u64;
            let failed_bytes: u64 = tasks.iter().map(|task| task.fingerprint.size_bytes).sum();
            let inserted = store_call(&self.store, {
                let account = record.account.clone();
                let job_id = job_id.clone();
                move |store| store.insert_upload_folder_failures(&account, &job_id, &tasks)
            })
            .await;
            if inserted.is_ok() {
                if let Some(job) = self.folder_jobs.get_mut(&job_id) {
                    job.record.files_done = job.record.files_done.saturating_sub(failed_count);
                    job.record.bytes_done = job.record.bytes_done.saturating_sub(failed_bytes);
                }
                for _ in 0..failed_count {
                    self.note_job_failure(&job_id, "missing_after_retry").await;
                }
            } else {
                self.stop_job(&job_id, "storage_failed");
                return;
            }
        }
        let Some(job) = self.folder_jobs.get_mut(&job_id) else {
            return;
        };
        job.dirs_walked = true;
        job.checked_dirs.extend(result.checked.iter().cloned());
        let finished = job.open_tasks == 0
            && job.walk_done
            && job.record.state.feedable()
            && job
                .known_dirs
                .iter()
                .all(|dir| job.checked_dirs.contains(dir));
        if finished {
            let account = job.record.account.clone();
            let target = job.record.target.clone();
            let completed_at = self.clock.unix_ms();
            job.record.state = mypikpak_domain::transfers::UploadFolderJobState::Done;
            job.record.reason = None;
            job.record.completed_at = Some(completed_at);
            // F8: only the state columns are written; concurrent file counts
            // are not overwritten.
            let _ = store_call(&self.store, {
                let account = account.clone();
                let job_id = job_id.clone();
                move |store| {
                    store.set_upload_folder_job_state(
                        &account,
                        &job_id,
                        mypikpak_domain::transfers::UploadFolderJobState::Done,
                        None,
                        Some(completed_at),
                    )
                }
            })
            .await;
            // B17: the finished directory is listed once at its end (the
            // comparison above was that list); the open page refreshes once,
            // through the shared per-target throttle (F9).
            self.notify_target_throttled(&account, target.as_ref());
            // F15: one end event for the whole drop.
            self.maybe_notify_drop(&job_id);
        }
        self.mark_job_dirty(&job_id);
        self.update_counts();
        self.pump().await;
        self.maybe_feed().await;
        self.maybe_check().await;
    }
}

#[allow(clippy::too_many_arguments)]
async fn compare_job_dirs(
    source: Arc<dyn SourceGrants>,
    remote: Arc<dyn UploadRemote>,
    fence: super::super::runner::UploadFence,
    job: &UploadFolderJobRecord,
    checked: HashSet<String>,
    resent: HashSet<String>,
    failed_paths: HashSet<String>,
) -> FolderCheckResult {
    match compare_job_dirs_inner(source, remote, fence, job, checked, resent, failed_paths).await {
        Ok(result) => result,
        Err(error) => FolderCheckResult {
            error: Some(stable_code(error).to_string()),
            ..FolderCheckResult::default()
        },
    }
}

// reuse-ignore: compares source vs remote listing; distinct from the platform portion walk (shared dir vocabulary only)
#[allow(clippy::too_many_arguments)]
async fn compare_job_dirs_inner(
    source: Arc<dyn SourceGrants>,
    remote: Arc<dyn UploadRemote>,
    fence: super::super::runner::UploadFence,
    job: &UploadFolderJobRecord,
    checked: HashSet<String>,
    resent: HashSet<String>,
    failed_paths: HashSet<String>,
) -> Result<FolderCheckResult, DomainError> {
    let dirs = source.folder_dirs(&job.source_root).await?;
    let mut result = FolderCheckResult::default();
    for dir in dirs {
        let remote_dir = job_relative_dir(&job.display_name, &dir);
        if checked.contains(&remote_dir) {
            continue;
        }
        let children = fence
            .call(
                "drive.list.children",
                remote.list_upload_target(&job.account, job.target.as_ref(), &remote_dir),
            )
            .await?
            .unwrap_or_default();
        let entries = source.folder_dir_entries(&job.source_root, &dir).await?;
        let missing: Vec<FolderDirEntry> = missing_entries(&entries, &children)
            .into_iter()
            .filter(|entry| !failed_paths.contains(&path_of(&remote_dir, &entry.name)))
            .cloned()
            .collect();
        if missing.is_empty() {
            result.checked.push(remote_dir);
            continue;
        }
        // F6: after a restart with `resent` set the check only compares.
        if resent.contains(&remote_dir) || job.resent {
            for entry in missing {
                result.failed.push(FolderPortionFile {
                    path: entry.path,
                    name: entry.name,
                    relative_dir: dir.clone(),
                    ordinal: 0,
                    fingerprint: mypikpak_domain::transfers::SourceFingerprint {
                        size_bytes: entry.size,
                        modified_at_unix_ms: 0,
                        identity: None,
                        content_hash: None,
                    },
                });
            }
            result.checked.push(remote_dir);
            continue;
        }
        result.resent.push(remote_dir);
        for entry in missing {
            let fingerprint = source.fingerprint(&entry.path).await?;
            result.resend.push(FolderPortionFile {
                path: entry.path,
                name: entry.name,
                relative_dir: dir.clone(),
                ordinal: 0,
                fingerprint,
            });
        }
    }
    Ok(result)
}

/// F5: match names as a multiset per directory: exact names first, then
/// renamed children (`name(n)`) whose name is not an exact source entry; each
/// child counts once.
fn missing_entries<'a>(
    entries: &'a [FolderDirEntry],
    children: &[UploadTargetChild],
) -> Vec<&'a FolderDirEntry> {
    let source_names: HashSet<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    let mut used = vec![false; children.len()];
    let mut landed = vec![false; entries.len()];
    for (index, entry) in entries.iter().enumerate() {
        if let Some(child_index) = children
            .iter()
            .enumerate()
            .position(|(child_index, child)| {
                !used[child_index]
                    && !child.folder
                    && child.name == entry.name
                    && child.size == entry.size
            })
        {
            used[child_index] = true;
            landed[index] = true;
        }
    }
    for (index, entry) in entries.iter().enumerate() {
        if landed[index] {
            continue;
        }
        for attempt in 1..=crate::limits::MAX_CANDIDATE_ATTEMPTS {
            let candidate = candidate_name(&entry.name, attempt);
            if source_names.contains(candidate.as_str()) {
                continue;
            }
            if let Some(child_index) =
                children
                    .iter()
                    .enumerate()
                    .position(|(child_index, child)| {
                        !used[child_index]
                            && !child.folder
                            && child.name == candidate
                            && child.size == entry.size
                    })
            {
                used[child_index] = true;
                landed[index] = true;
                break;
            }
        }
    }
    entries
        .iter()
        .enumerate()
        .filter(|(index, _)| !landed[*index])
        .map(|(_, entry)| entry)
        .collect()
}
