//! LUP-B11/B13: the feeder reads the next portion of the first feedable job,
//! opens each file once for its fingerprint, pre-lists each target directory
//! once (B14) and writes tasks, ledger rows and cursor in one transaction.
//! Restart restores jobs from their rows and re-queues the open tasks of
//! running jobs.

use std::{collections::HashSet, sync::Arc};

use mypikpak_domain::{
    drive::{EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
    transfers::{
        OperationId, SourceGrantId, TransferId, TransferState, UPLOAD_JOB_OPERATION_PREFIX,
        UploadFolderJobRecord, UploadFolderJobState, UploadTaskRecord, is_upload_job_operation,
    },
};

use super::{
    FolderJobRuntime,
    runs::{FolderRun, FolderRunGuard, FolderRunResult},
};
use crate::transfers::{
    engine::core::Engine,
    ports::{FolderPortion, FolderPortionFile, SourceGrants, UploadRemote},
    runtime::Runtime,
    state::stable_code,
    store_call::store_call,
};

/// The prepared portion of one job, built off the actor.
#[derive(Default)]
pub(in crate::transfers) struct PreparedPortion {
    pub files: Vec<FolderPortionFile>,
    pub skipped: Vec<FolderPortionFile>,
    pub listings: Vec<Arc<DirectoryListing>>,
    pub source_finished: bool,
    pub cursor: Option<String>,
    pub exhausted: bool,
    pub pending: Vec<String>,
    pub error: Option<DomainError>,
}

/// The remote directory of a job-relative source directory: the job uploads
/// its top folder itself under the drop target.
pub(in crate::transfers) fn job_relative_dir(display_name: &str, dir: &str) -> String {
    if dir.is_empty() {
        display_name.to_string()
    } else {
        format!("{display_name}/{dir}")
    }
}

fn cursor_path(file: &FolderPortionFile) -> String {
    path_of(&file.relative_dir, &file.name)
}

/// The path of a file relative to the job folder, '/'-separated.
pub(in crate::transfers) fn path_of(relative_dir: &str, name: &str) -> String {
    if relative_dir.is_empty() {
        name.to_string()
    } else {
        format!("{relative_dir}/{name}")
    }
}

/// One task row of a job file. F4a/F7/F20: the file identity is its path
/// relative to the job folder (`job:<stable hash of the path>`), not its
/// ordinal; sending order comes from admission order. `resend` marks the B18
/// re-send, whose end does not count again.
// reuse-ignore: builds a job task record in memory; name overlap with UploadTaskRecord only
pub(in crate::transfers) fn job_task_record(
    job: &UploadFolderJobRecord,
    file: &FolderPortionFile,
    session: &str,
    now: u64,
    resend: bool,
) -> UploadTaskRecord {
    let path = path_of(&file.relative_dir, &file.name);
    let key = format!(
        "{}:{}",
        job.job_id,
        crate::shared::ids::stable_tag(&[], &[&path])
    );
    let token = crate::shared::ids::random_tag(
        &now.to_le_bytes(),
        &[session, &job.request_id, &key, &path],
    );
    let prefix = if resend {
        mypikpak_domain::transfers::UPLOAD_JOB_RESEND_OPERATION_PREFIX
    } else {
        UPLOAD_JOB_OPERATION_PREFIX
    };
    queued_upload_record(
        TransferId(format!("u-{token}")),
        job.account.clone(),
        job.request_id.clone(),
        key,
        SourceGrantId(job.job_id.clone()),
        file.path.clone(),
        file.fingerprint.clone(),
        job.target.clone(),
        job.target_label.clone(),
        job_relative_dir(&job.display_name, &file.relative_dir),
        file.name.clone(),
        OperationId(format!("{prefix}{token}")),
        now,
    )
}

/// The shared fresh-queued upload record constructor: the varying identity
/// fields plus the common defaults. Used by normal admission and job files.
#[allow(clippy::too_many_arguments)]
// reuse-ignore: shared fresh-queued UploadTaskRecord constructor; name overlap with the struct only
pub(in crate::transfers) fn queued_upload_record(
    transfer_id: TransferId,
    account: AccountScope,
    request_id: String,
    item_key: String,
    grant_id: SourceGrantId,
    source: mypikpak_domain::transfers::PrivatePath,
    fingerprint: mypikpak_domain::transfers::SourceFingerprint,
    target: Option<EntryId>,
    target_label: String,
    relative_dir: String,
    name: String,
    operation: OperationId,
    created_at: u64,
) -> UploadTaskRecord {
    UploadTaskRecord {
        transfer_id,
        account,
        request_id,
        item_key,
        grant_id,
        source,
        fingerprint,
        target,
        target_label,
        relative_dir,
        name,
        operation,
        state: TransferState::Queued,
        bytes: 0,
        attempt: 0,
        error: None,
        created_at,
        completed_at: None,
        receipt: None,
        needs_reprobe: false,
        create_issued: false,
        remote_file_id: None,
        remote_task_id: None,
    }
}

impl Engine {
    /// Put job task rows into the scheduler and the job index without any
    /// per-file event (LUP-B17). Shared by feeding and the B18 re-send.
    pub(in crate::transfers) fn register_job_tasks(
        &mut self,
        job_id: &str,
        tasks: Vec<UploadTaskRecord>,
        now: u64,
    ) {
        for task in tasks {
            let id = task.transfer_id.clone();
            let runtime = Runtime::from_upload(task, now);
            self.scheduler.enqueue_kind(
                id.clone(),
                crate::transfers::scheduler::TransferKind::Upload,
            );
            self.tasks.insert(id.clone(), runtime);
            self.job_of_task.insert(id, job_id.to_string());
        }
    }

    /// LUP-B13: rebuild the job runtimes and their open tasks from the store.
    /// A running job re-queues its tasks and goes on; a paused one stays
    /// paused; failed rows never enter the engine (LUP-B15).
    // reuse-ignore: restores jobs+tasks from the store on restart; distinct from the check handler (shared restore vocabulary only)
    pub(in crate::transfers) async fn restore_folder_jobs(
        &mut self,
        expected: &str,
        epoch: u64,
        jobs: Vec<UploadFolderJobRecord>,
        counts: std::collections::HashMap<String, u64>,
        tasks: Vec<(String, UploadTaskRecord)>,
    ) -> Result<(), DomainError> {
        if jobs.is_empty() && tasks.is_empty() {
            return Ok(());
        }
        let now = self.clock.now_ms();
        for record in jobs {
            self.fence(expected, Some(epoch))?;
            let failed = counts.get(&record.job_id).copied().unwrap_or_default();
            self.folder_jobs.insert(
                record.job_id.clone(),
                FolderJobRuntime::new(record, failed, now),
            );
        }
        if self.hold_restored {
            self.hold_restored_jobs();
        }
        for (job_id, record) in tasks {
            self.fence(expected, Some(epoch))?;
            let Some(job) = self.folder_jobs.get(&job_id) else {
                continue;
            };
            let feedable = job.record.state.feedable();
            let id = record.transfer_id.clone();
            let runtime = Runtime::from_upload(record, now);
            self.tasks.insert(id.clone(), runtime);
            self.job_of_task.insert(id.clone(), job_id.clone());
            let Some(job) = self.folder_jobs.get_mut(&job_id) else {
                continue;
            };
            job.open_tasks += 1;
            if feedable {
                self.scheduler
                    .enqueue_kind(id, crate::transfers::scheduler::TransferKind::Upload);
            }
        }
        self.seed_restored_drops();
        let cancelled: Vec<_> = self
            .folder_jobs
            .values()
            .filter(|job| job.record.reason.as_deref() == Some("cancelled"))
            .map(|job| job.record.job_id.clone())
            .collect();
        for job_id in cancelled {
            self.cancel_job(&job_id).await?;
        }
        let counting: Vec<String> = self
            .folder_jobs
            .values()
            .filter(|job| job.record.state == UploadFolderJobState::Counting)
            .map(|job| job.record.job_id.clone())
            .collect();
        for job_id in counting {
            self.spawn_folder_count(job_id);
        }
        // LUP-B22/B25: the gate is new, so the jobs of the daily number go on.
        self.handle_pace_change().await;
        Ok(())
    }

    /// Register the freshly inserted jobs of one drop. `grant` is the platform
    /// count still running for a `counting` job.
    // reuse-ignore: puts admitted jobs into memory; handle_scan_progress only moves their counts
    pub(in crate::transfers) async fn register_folder_jobs(
        &mut self,
        expected: &str,
        epoch: u64,
        jobs: Vec<(UploadFolderJobRecord, Option<String>)>,
    ) -> Result<(), DomainError> {
        self.ensure_session(expected).await?;
        self.fence(expected, Some(epoch))?;
        let now = self.clock.now_ms();
        let mut counted: Vec<(String, u64, u64)> = Vec::new();
        for (record, grant) in jobs {
            let job_id = record.job_id.clone();
            // F13: a count that finished before registration is not lost.
            let finished = grant
                .as_ref()
                .and_then(|grant| self.scan_last.get(grant).copied())
                .filter(|(_, _, done)| *done);
            match (grant, finished) {
                (Some(grant), Some((files, bytes, _))) => {
                    self.scan_last.remove(&grant);
                    self.folder_jobs
                        .insert(job_id.clone(), FolderJobRuntime::new(record, 0, now));
                    counted.push((job_id.clone(), files, bytes));
                }
                (Some(grant), None) => {
                    self.scan_pending.insert(grant, job_id.clone());
                    self.folder_jobs
                        .insert(job_id.clone(), FolderJobRuntime::new(record, 0, now));
                }
                (None, _) => {
                    self.folder_jobs
                        .insert(job_id.clone(), FolderJobRuntime::new(record, 0, now));
                }
            }
            self.mark_job_dirty(&job_id);
        }
        for (job_id, files, bytes) in counted {
            self.apply_scan_done(&job_id, files, bytes, false).await;
        }
        // LUP-B25: a drop into a full drive waits for 「继续」 with the others.
        self.handle_pace_change().await;
        Ok(())
    }

    pub(in crate::transfers) fn open_job_tasks(&self) -> usize {
        self.folder_jobs
            .values()
            .filter(|job| job.record.state.feedable())
            .fold(0, |total, job| total.saturating_add(job.open_tasks))
    }

    /// The feedable flag and a snapshot of the job record, read without
    /// holding a borrow across the actor's later mutations.
    pub(in crate::transfers) fn job_feed_state(
        &self,
        job_id: &str,
    ) -> Option<(bool, UploadFolderJobRecord)> {
        let job = self.folder_jobs.get(job_id)?;
        Some((job.record.state.feedable(), job.record.clone()))
    }

    /// The first job in the order of the drops, LC-75. LUP-B29: a job whose list has
    /// failed comes after the others, and not while one file tests the gate:
    /// its next failure would close the gate before that file is through.
    pub(super) fn next_folder_job(
        &self,
        eligible: impl Fn(&FolderJobRuntime) -> bool,
    ) -> Option<UploadFolderJobRecord> {
        let testing = self.pace.testing();
        self.folder_jobs
            .values()
            .filter(|job| job.record.state.feedable() && eligible(job))
            .filter(|job| job.list_failures.0 == 0 || !testing)
            .min_by_key(|job| {
                let record = &job.record;
                (
                    job.list_failures.0,
                    record.created_at,
                    record.position,
                    record.job_id.clone(),
                )
            })
            .map(|job| job.record.clone())
    }

    /// LUP-B11: under 150 open job files, read the next portion of the first
    /// job that is neither done, paused nor stopped; never more than 300 tasks.
    // reuse-ignore: arms the next portion; parallels maybe_check which arms the compare (distinct responsibilities)
    pub(in crate::transfers) async fn maybe_feed(&mut self) {
        if self.feeding_job.is_some() || self.session_stale() || self.pace.closed() {
            return;
        }
        let open = self.open_job_tasks();
        if open >= crate::limits::UPLOAD_JOB_FEED_LOW {
            return;
        }
        let limit = crate::limits::UPLOAD_JOB_PORTION
            .min(crate::limits::UPLOAD_JOB_TASK_CAP.saturating_sub(open));
        let Some(job) = self.next_folder_job(|job| !job.walk_done) else {
            return;
        };
        let Some((assembly, current)) = self.upload.clone().zip(self.current.clone()) else {
            return;
        };
        let Some(runtime) = self.folder_jobs.get(&job.job_id) else {
            return;
        };
        let listings = runtime.listings.clone();
        let source_finished = runtime.source_finished;
        let epoch = current.epoch;
        let fence = super::super::runner::UploadFence {
            session: self.session.clone(),
            capability: self.capability.clone(),
            expected: current.session_id.clone(),
            epoch,
        };
        let run = FolderRun::new(job.job_id.clone(), epoch, false);
        self.feeding_job = Some(run.clone());
        self.mark_job_dirty(&job.job_id);
        let guard = FolderRunGuard::new(self.commands.clone(), run);
        let store = self.store.clone();
        self.spawns.spawn(
            "transfer.upload-folder-portion",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let portion = prepare_portion(
                    assembly.source.clone(),
                    assembly.remote.clone(),
                    fence,
                    job,
                    listings,
                    source_finished,
                    limit,
                    store,
                )
                .await;
                guard.finish(FolderRunResult::Portion(Box::new(portion)));
            },
        );
    }

    /// LUP-B24/B29: a cut network or a refused list is no reason to stop, the
    /// job waits at the gate. When files of others went through since its last
    /// failure, the fault is in this folder, and it stops alone.
    pub(super) async fn job_list_failed(&mut self, job_id: &str, error: DomainError) {
        if error == DomainError::Cancelled {
            return;
        }
        let retry_after_ms = match error {
            DomainError::RateLimitedFor(ms) => Some(ms),
            _ => None,
        };
        let error = stable_code(error);
        let opened = self.pace.opened();
        let own = error != "rate_limited"
            && self.folder_jobs.get_mut(job_id).is_some_and(|job| {
                let (count, last) = job.list_failures;
                if count == 0 || last != opened {
                    job.list_failures = (count + 1, opened);
                }
                job.list_failures.0 > crate::limits::UPLOAD_JOB_LIST_FAILURES_MAX
            });
        if own || !self.pace.hold(error, retry_after_ms) {
            self.job_list_read(job_id);
            self.stop_job(job_id, error).await;
        }
    }

    pub(super) fn job_list_read(&mut self, job_id: &str) {
        if let Some(job) = self.folder_jobs.get_mut(job_id) {
            job.list_failures = (0, 0);
        }
    }

    /// The portion arrives: ONE store transaction, then the tasks enter the
    /// scheduler without any per-file event (LUP-B17).
    // reuse-ignore: applies a prepared portion; parallels handle_check_done for the compare (distinct responsibilities)
    pub(in crate::transfers) async fn handle_portion_ready(
        &mut self,
        job_id: String,
        portion: PreparedPortion,
    ) {
        let Some((feedable, record)) = self.job_feed_state(&job_id) else {
            return;
        };
        if !feedable {
            // Paused or stopped while the portion was being read: nothing was
            // admitted, the cursor did not move, resume reads it again.
            return;
        }
        if let Some(error) = portion.error {
            self.job_list_failed(&job_id, error).await;
            return;
        }
        // LC-118 R1: another folder may have resumed while this portion was
        // being read. Put it back without moving the cursor or resetting
        // `list_failures`; `after_job_file` retries once open tasks drop below
        // the low-water mark.
        if self.open_job_tasks().saturating_add(portion.files.len())
            > crate::limits::UPLOAD_JOB_TASK_CAP
        {
            return;
        }
        self.job_list_read(&job_id);
        let Some(current) = self.current.clone() else {
            return;
        };
        let now = self.clock.now_ms();
        let tasks: Vec<UploadTaskRecord> = portion
            .files
            .iter()
            .map(|file| {
                job_task_record(
                    &record,
                    file,
                    &current.session_id,
                    now,
                    !portion.pending.is_empty(),
                )
            })
            .collect();
        let skipped_bytes: u64 = portion
            .skipped
            .iter()
            .map(|file| file.fingerprint.size_bytes)
            .sum();
        let cursor = portion.cursor.clone();
        let written = if portion.exhausted {
            Ok(())
        } else if portion.pending.is_empty() {
            self.write_folder_store({
                let account = record.account.clone();
                let job_id = job_id.clone();
                let cursor = cursor.clone();
                let tasks = tasks.clone();
                let skipped_files = portion.skipped.len() as u64;
                move |store| {
                    store.write_upload_folder_portion(
                        &account,
                        &job_id,
                        cursor.as_deref(),
                        skipped_files,
                        skipped_bytes,
                        &tasks,
                    )
                }
            })
            .await
        } else {
            self.write_folder_store({
                let account = record.account.clone();
                let job_id = job_id.clone();
                let tasks = tasks.clone();
                move |store| {
                    store.admit_upload_folder_pending(&account, &job_id, &portion.pending, &tasks)
                }
            })
            .await
        };
        if let Err(error) = written {
            self.stop_job(&job_id, stable_code(error)).await;
            return;
        }
        let Some(job) = self.folder_jobs.get_mut(&job_id) else {
            return;
        };
        job.record.cursor = cursor;
        job.record.files_skipped += portion.skipped.len() as u64;
        job.record.bytes_done += skipped_bytes;
        job.add_unsent(skipped_bytes);
        job.walk_done = portion.exhausted;
        job.listings = portion.listings;
        job.source_finished = portion.source_finished;
        job.open_tasks += tasks.len();
        self.register_job_tasks(&job_id, tasks, now);
        self.mark_job_dirty(&job_id);
        self.update_counts();
    }
}

pub(in crate::transfers) struct DirectoryListing {
    dir: String,
    files: HashSet<(String, u64)>,
}

#[allow(clippy::too_many_arguments)]
async fn prepare_portion(
    source: Arc<dyn SourceGrants>,
    remote: Arc<dyn UploadRemote>,
    fence: super::super::runner::UploadFence,
    job: UploadFolderJobRecord,
    listings: Vec<Arc<DirectoryListing>>,
    source_finished: bool,
    limit: usize,
    store: Arc<dyn crate::transfers::ports::TransferStore>,
) -> PreparedPortion {
    let result = async {
        let mut portion = if source_finished {
            prepare_pending(&store, source.as_ref(), &job, limit).await?
        } else {
            let raw: FolderPortion = source
                .folder_portion(&job.source_root, job.cursor.as_deref(), limit)
                .await?;
            PreparedPortion {
                cursor: raw
                    .files
                    .last()
                    .map(cursor_path)
                    .or_else(|| job.cursor.clone()),
                files: raw.files,
                source_finished: raw.exhausted,
                ..PreparedPortion::default()
            }
        };
        portion.listings = listings;
        prelist(remote.as_ref(), &fence, &job, &mut portion).await?;
        Ok(portion)
    }
    .await;
    result.unwrap_or_else(|error| PreparedPortion {
        error: Some(error),
        ..PreparedPortion::default()
    })
}

async fn prepare_pending(
    store: &Arc<dyn crate::transfers::ports::TransferStore>,
    source: &dyn SourceGrants,
    job: &UploadFolderJobRecord,
    limit: usize,
) -> Result<PreparedPortion, DomainError> {
    let pending = store_call(store, {
        let account = job.account.clone();
        let job_id = job.job_id.clone();
        move |store| store.load_upload_folder_pending(&account, &job_id, limit)
    })
    .await?;
    let exhausted = pending.is_empty();
    let files = if exhausted {
        Vec::new()
    } else {
        source
            .folder_portion_for_paths(&job.source_root, &pending)
            .await?
    };
    Ok(PreparedPortion {
        files,
        pending,
        cursor: job.cursor.clone(),
        exhausted,
        source_finished: true,
        ..PreparedPortion::default()
    })
}

// reuse-ignore: pre-lists cloud directories; the platform portion walk reads local paths.
async fn prelist(
    remote: &dyn UploadRemote,
    fence: &super::super::runner::UploadFence,
    job: &UploadFolderJobRecord,
    portion: &mut PreparedPortion,
) -> Result<(), DomainError> {
    for file in std::mem::take(&mut portion.files) {
        let dir = job_relative_dir(&job.display_name, &file.relative_dir);
        // A sorted walk can return to an ancestor after the last child.
        portion.listings.retain(|cached| {
            dir == cached.dir
                || dir
                    .strip_prefix(cached.dir.as_str())
                    .is_some_and(|tail| tail.starts_with('/'))
        });
        if portion
            .listings
            .last()
            .is_none_or(|cached| cached.dir != dir)
        {
            let listing = fence
                .call(
                    "drive.list.children",
                    remote.list_upload_target(&job.account, job.target.as_ref(), &dir),
                )
                .await?;
            portion.listings.push(Arc::new(DirectoryListing {
                dir,
                files: listing
                    .into_iter()
                    .flat_map(|listing| listing.entries)
                    .filter(|entry| entry.kind != EntryKind::Folder)
                    .map(|entry| (entry.name, entry.size_bytes.unwrap_or(0)))
                    .collect(),
            }));
        }
        if portion.listings.last().is_some_and(|cached| {
            cached
                .files
                .contains(&(file.name.clone(), file.fingerprint.size_bytes))
        }) {
            if portion.pending.is_empty() {
                portion.skipped.push(file);
            }
        } else {
            portion.files.push(file);
        }
    }
    Ok(())
}

/// The marker the worker reads to skip the per-file target-label read.
pub(in crate::transfers) fn is_job_task(record: &UploadTaskRecord) -> bool {
    is_upload_job_operation(&record.operation)
}
