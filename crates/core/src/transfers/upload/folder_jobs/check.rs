//! LUP-B18: every target directory is listed once at its end and compared
//! with the source by name and size. What is missing is sent again once;
//! still missing afterwards, it becomes a failed row without running.

use std::{collections::HashSet, sync::Arc};

use mypikpak_domain::{error::DomainError, transfers::UploadFolderJobRecord};

use super::feeder::job_relative_dir;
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
    pub(in crate::transfers) fn maybe_check(&mut self) {
        if self.checking_job.is_some() || self.session_stale() {
            return;
        }
        let Some(job) = self
            .folder_jobs
            .values()
            .filter(|job| {
                job.record.state.feedable()
                    && job.walk_done
                    && job.open_tasks == 0
                    && (!job.dirs_walked
                        || job
                            .known_dirs
                            .iter()
                            .any(|dir| !job.checked_dirs.contains(dir)))
            })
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
        self.checking_job = Some(record.job_id.clone());
        let tx = self.commands.clone();
        let job_id = record.job_id.clone();
        let epoch = current.epoch;
        self.spawns.spawn(
            "transfer.upload-folder-check",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let result = compare_job_dirs(
                    assembly.source.clone(),
                    assembly.remote.clone(),
                    fence,
                    &record,
                    checked,
                    resent,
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
        // the end of the walk).
        if !result.resend.is_empty() {
            let tasks: Vec<_> = result
                .resend
                .iter()
                .map(|file| super::feeder::job_task_record(&record, file, &current.session_id, now))
                .collect();
            let cursor = record.cursor.clone();
            let written = store_call(&self.store, {
                let job_id = job_id.clone();
                let cursor = cursor.clone();
                let tasks = tasks.clone();
                move |store| {
                    store.write_upload_folder_portion(&job_id, cursor.as_deref(), 0, 0, &tasks)
                }
            })
            .await;
            match written {
                Ok(()) => {
                    if let Some(job) = self.folder_jobs.get_mut(&job_id) {
                        job.resent_dirs.extend(result.resent.iter().cloned());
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
        // Still missing after the re-send: failed rows, never run.
        if !result.failed.is_empty() {
            let mut tasks: Vec<_> = result
                .failed
                .iter()
                .map(|file| super::feeder::job_task_record(&record, file, &current.session_id, now))
                .collect();
            for task in &mut tasks {
                task.state = mypikpak_domain::transfers::TransferState::Failed;
                task.error = Some("missing_after_retry".into());
            }
            let failed_count = tasks.len() as u32;
            let failed_bytes: u64 = tasks.iter().map(|task| task.fingerprint.size_bytes).sum();
            let inserted = store_call(&self.store, {
                let job_id = job_id.clone();
                move |store| store.insert_upload_folder_failures(&job_id, &tasks)
            })
            .await;
            if inserted.is_ok() {
                // The re-send settled these as completed (one transaction per
                // file end); the end check is the authority that they never
                // landed, so reverse that optimistic count before they become
                // failed rows. files_done + skipped + failed stays == total.
                if let Some(job) = self.folder_jobs.get_mut(&job_id) {
                    job.record.files_done =
                        job.record.files_done.saturating_sub(failed_count as u64);
                    job.record.bytes_done = job.record.bytes_done.saturating_sub(failed_bytes);
                    let record = job.record.clone();
                    let _ = store_call(&self.store, move |store| {
                        store.update_upload_folder_job(&record)
                    })
                    .await;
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
            job.record.state = mypikpak_domain::transfers::UploadFolderJobState::Done;
            job.record.reason = None;
            job.record.completed_at = Some(self.clock.unix_ms());
            let record = job.record.clone();
            let store = self.store.clone();
            self.spawns.spawn(
                "transfer.upload-folder-done",
                crate::shared::tasks::TaskScope::Global,
                async move {
                    let _ =
                        store_call(&store, move |store| store.update_upload_folder_job(&record))
                            .await;
                },
            );
            // B17: the finished directory is listed once at its end (the
            // comparison above was that list); the open page refreshes once.
            if let Some(assembly) = self.upload.as_ref() {
                assembly.completion.notify(&account, target.as_ref());
            }
        }
        self.mark_job_dirty(&job_id);
        self.update_counts();
        self.pump().await;
        self.maybe_feed().await;
        self.maybe_check();
    }
}

async fn compare_job_dirs(
    source: Arc<dyn SourceGrants>,
    remote: Arc<dyn UploadRemote>,
    fence: super::super::runner::UploadFence,
    job: &UploadFolderJobRecord,
    checked: HashSet<String>,
    resent: HashSet<String>,
) -> FolderCheckResult {
    match compare_job_dirs_inner(source, remote, fence, job, checked, resent).await {
        Ok(result) => result,
        Err(error) => FolderCheckResult {
            error: Some(stable_code(error).to_string()),
            ..FolderCheckResult::default()
        },
    }
}

// reuse-ignore: compares source vs remote listing; distinct from the platform portion walk (shared dir vocabulary only)
async fn compare_job_dirs_inner(
    source: Arc<dyn SourceGrants>,
    remote: Arc<dyn UploadRemote>,
    fence: super::super::runner::UploadFence,
    job: &UploadFolderJobRecord,
    checked: HashSet<String>,
    resent: HashSet<String>,
) -> Result<FolderCheckResult, DomainError> {
    let dirs = source.folder_dirs(&job.source_root).await?;
    let mut result = FolderCheckResult::default();
    let mut ordinal = crate::limits::UPLOAD_JOB_RESEND_ORDINAL_BASE;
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
        let missing: Vec<FolderDirEntry> = entries
            .into_iter()
            .filter(|entry| !landed(entry, &children))
            .collect();
        if missing.is_empty() {
            result.checked.push(remote_dir);
            continue;
        }
        if resent.contains(&remote_dir) {
            for entry in missing {
                ordinal += 1;
                result.failed.push(FolderPortionFile {
                    path: entry.path,
                    name: entry.name,
                    relative_dir: dir.clone(),
                    ordinal,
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
            ordinal += 1;
            let fingerprint = source.fingerprint(&entry.path).await?;
            result.resend.push(FolderPortionFile {
                path: entry.path,
                name: entry.name,
                relative_dir: dir.clone(),
                ordinal,
                fingerprint,
            });
        }
    }
    Ok(result)
}

/// A source file counts as landed when a non-folder child carries its size
/// and either its name or the server's `name(n)` rename of it (same name with
/// another size keeps both, as today).
fn landed(entry: &FolderDirEntry, children: &[UploadTargetChild]) -> bool {
    children.iter().any(|child| {
        if child.folder || child.size != entry.size {
            return false;
        }
        if child.name == entry.name {
            return true;
        }
        (1..=crate::limits::MAX_CANDIDATE_ATTEMPTS)
            .any(|attempt| child.name == candidate_name(&entry.name, attempt))
    })
}
