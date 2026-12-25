//! LUP-B11/B13: the feeder reads the next portion of the first feedable job,
//! opens each file once for its fingerprint, pre-lists each target directory
//! once (B14) and writes tasks, ledger rows and cursor in one transaction.
//! Restart restores jobs from their rows and re-queues the open tasks of
//! running jobs.

use std::{collections::HashSet, sync::Arc};

use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    session::AccountScope,
    transfers::{
        OperationId, SourceGrantId, TransferId, TransferState, UPLOAD_JOB_OPERATION_PREFIX,
        UploadFolderJobRecord, UploadFolderJobState, UploadTaskRecord, is_upload_job_operation,
    },
};

use super::FolderJobRuntime;
use crate::transfers::{
    engine::core::{Engine, EngineCommand},
    ports::{FolderPortion, FolderPortionFile, SourceGrants, UploadRemote, UploadTargetChild},
    runtime::Runtime,
    state::stable_code,
    store_call::store_call,
};

/// The prepared portion of one job, built off the actor.
pub(in crate::transfers) struct PreparedPortion {
    pub files: Vec<FolderPortionFile>,
    pub skipped: Vec<FolderPortionFile>,
    pub listed_dirs: Vec<String>,
    pub cursor: Option<String>,
    pub exhausted: bool,
    pub error: Option<String>,
}

impl Default for PreparedPortion {
    fn default() -> Self {
        Self {
            files: Vec::new(),
            skipped: Vec::new(),
            listed_dirs: Vec::new(),
            cursor: None,
            exhausted: false,
            error: None,
        }
    }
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
    if file.relative_dir.is_empty() {
        file.name.clone()
    } else {
        format!("{}/{}", file.relative_dir, file.name)
    }
}

/// One task row of a job file. The operation prefix is the marker the worker
/// and the provider read (LUP-B18); the ordinal is zero-padded so `item_key`
/// order is walk order.
// reuse-ignore: builds a job task record in memory; name overlap with UploadTaskRecord only
pub(in crate::transfers) fn job_task_record(
    job: &UploadFolderJobRecord,
    file: &FolderPortionFile,
    session: &str,
    now: u64,
) -> UploadTaskRecord {
    let key = format!("{}:{:010}", job.job_id, file.ordinal);
    let token =
        crate::shared::ids::random_tag(&now.to_le_bytes(), &[session, &job.request_id, &key]);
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
        OperationId(format!("{UPLOAD_JOB_OPERATION_PREFIX}{token}")),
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
            self.scheduler.enqueue(id.clone());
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
        tasks: Vec<(String, UploadTaskRecord)>,
    ) -> Result<(), DomainError> {
        if jobs.is_empty() && tasks.is_empty() {
            return Ok(());
        }
        let now = self.clock.now_ms();
        for record in jobs {
            self.fence(expected, Some(epoch))?;
            let failed = store_call(&self.store, {
                let job_id = record.job_id.clone();
                move |store| store.count_upload_folder_failures(&job_id)
            })
            .await?;
            self.folder_jobs.insert(
                record.job_id.clone(),
                FolderJobRuntime::new(record, failed, now),
            );
        }
        for (job_id, mut record) in tasks {
            self.fence(expected, Some(epoch))?;
            let Some(job) = self.folder_jobs.get(&job_id) else {
                continue;
            };
            let feedable = job.record.state.feedable();
            self.recover_upload(&mut record).await?;
            let id = record.transfer_id.clone();
            let dir = record.relative_dir.clone();
            let runtime = Runtime::from_upload(record, now);
            self.tasks.insert(id.clone(), runtime);
            self.job_of_task.insert(id.clone(), job_id.clone());
            let Some(job) = self.folder_jobs.get_mut(&job_id) else {
                continue;
            };
            job.open_tasks += 1;
            job.known_dirs.insert(dir);
            if feedable {
                let mut next = self
                    .tasks
                    .get(&id)
                    .and_then(|runtime| runtime.upload.clone())
                    .ok_or(DomainError::TransferNotFound)?;
                let previous = next.state;
                next.state = TransferState::Queued;
                next.error = None;
                self.save_upload(next).await?;
                self.scheduler.enqueue(id);
            }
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
        self.update_counts();
        self.pump().await;
        self.maybe_feed().await;
        self.maybe_check();
        Ok(())
    }

    /// Register the freshly inserted jobs of one drop. `grant` is the platform
    /// count still running for a `counting` job.
    pub(in crate::transfers) async fn register_folder_jobs(
        &mut self,
        expected: &str,
        epoch: u64,
        jobs: Vec<(UploadFolderJobRecord, Option<String>)>,
    ) -> Result<(), DomainError> {
        self.ensure_session(expected).await?;
        self.fence(expected, Some(epoch))?;
        let now = self.clock.now_ms();
        for (record, grant) in jobs {
            let job_id = record.job_id.clone();
            if let Some(grant) = grant {
                self.scan_pending.insert(grant, job_id.clone());
            }
            self.folder_jobs
                .insert(job_id.clone(), FolderJobRuntime::new(record, 0, now));
            self.mark_job_dirty(&job_id);
        }
        self.maybe_feed().await;
        Ok(())
    }

    pub(in crate::transfers) fn open_job_tasks(&self) -> usize {
        self.folder_jobs.values().map(|job| job.open_tasks).sum()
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

    /// LUP-B11: under 150 open job files, read the next portion of the first
    /// job that is neither done, paused nor stopped; never more than 300 tasks.
    // reuse-ignore: arms the next portion; parallels maybe_check which arms the compare (distinct responsibilities)
    pub(in crate::transfers) async fn maybe_feed(&mut self) {
        if self.feeding_job.is_some() || self.session_stale() {
            return;
        }
        let open = self.open_job_tasks();
        if open >= crate::limits::UPLOAD_JOB_FEED_LOW {
            return;
        }
        let limit =
            crate::limits::UPLOAD_JOB_PORTION.min(crate::limits::UPLOAD_JOB_TASK_CAP - open);
        let Some(job) = self
            .folder_jobs
            .values()
            .filter(|job| job.record.state.feedable() && !job.walk_done)
            .min_by_key(|job| job.record.position)
            .map(|job| job.record.clone())
        else {
            return;
        };
        let Some((assembly, current)) = self.upload.clone().zip(self.current.as_ref()) else {
            return;
        };
        let listed = self
            .folder_jobs
            .get(&job.job_id)
            .map(|runtime| runtime.listed_dirs.clone())
            .unwrap_or_default();
        let epoch = current.epoch;
        let fence = super::super::runner::UploadFence {
            session: self.session.clone(),
            capability: self.capability.clone(),
            expected: current.session_id.clone(),
            epoch,
        };
        self.feeding_job = Some(job.job_id.clone());
        let tx = self.commands.clone();
        let job_id = job.job_id.clone();
        self.spawns.spawn(
            "transfer.upload-folder-portion",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let portion = prepare_portion(
                    assembly.source.clone(),
                    assembly.remote.clone(),
                    fence,
                    job,
                    listed,
                    limit,
                )
                .await;
                let _ = tx.send(EngineCommand::UploadFolderPortionReady {
                    job_id,
                    epoch,
                    portion: Box::new(portion),
                });
            },
        );
    }

    /// The portion arrives: ONE store transaction, then the tasks enter the
    /// scheduler without any per-file event (LUP-B17).
    // reuse-ignore: applies a prepared portion; parallels handle_check_done for the compare (distinct responsibilities)
    pub(in crate::transfers) async fn handle_portion_ready(
        &mut self,
        job_id: String,
        epoch: u64,
        portion: PreparedPortion,
    ) {
        if self.current.as_ref().map(|current| current.epoch) != Some(epoch) {
            return;
        }
        if self.feeding_job.as_deref() == Some(job_id.as_str()) {
            self.feeding_job = None;
        }
        let Some((feedable, record)) = self.job_feed_state(&job_id) else {
            return;
        };
        if let Some(error) = portion.error {
            self.stop_job(&job_id, &error);
            return;
        }
        if !feedable {
            // Paused or stopped while the portion was being read: nothing was
            // admitted, the cursor did not move, resume reads it again.
            return;
        }
        let Some(current) = self.current.clone() else {
            return;
        };
        let now = self.clock.now_ms();
        let tasks: Vec<UploadTaskRecord> = portion
            .files
            .iter()
            .map(|file| job_task_record(&record, file, &current.session_id, now))
            .collect();
        let skipped_bytes: u64 = portion
            .skipped
            .iter()
            .map(|file| file.fingerprint.size_bytes)
            .sum();
        let cursor = portion.cursor.clone();
        let written = store_call(&self.store, {
            let job_id = job_id.clone();
            let cursor = cursor.clone();
            let tasks = tasks.clone();
            let skipped = portion.skipped.len() as u64;
            move |store| {
                store.write_upload_folder_portion(
                    &job_id,
                    cursor.as_deref(),
                    skipped,
                    skipped_bytes,
                    &tasks,
                )
            }
        })
        .await;
        if let Err(error) = written {
            self.stop_job(&job_id, stable_code(error));
            return;
        }
        let Some(job) = self.folder_jobs.get_mut(&job_id) else {
            return;
        };
        job.record.cursor = cursor;
        job.record.files_skipped += portion.skipped.len() as u64;
        job.record.bytes_done += skipped_bytes;
        job.walk_done = portion.exhausted;
        job.listed_dirs.extend(portion.listed_dirs.iter().cloned());
        for file in portion.files.iter().chain(portion.skipped.iter()) {
            job.known_dirs
                .insert(job_relative_dir(&record.display_name, &file.relative_dir));
        }
        job.open_tasks += tasks.len();
        self.register_job_tasks(&job_id, tasks, now);
        self.mark_job_dirty(&job_id);
        self.update_counts();
        self.pump().await;
        self.maybe_feed().await;
        self.maybe_check();
    }

    /// LUP-B10: count progress of a grant (dialog open) or a job (restart).
    // reuse-ignore: applies count progress; distinct from the scan emitter it calls (shared vocabulary only)
    pub(in crate::transfers) async fn handle_scan_progress(
        &mut self,
        key: super::FolderScanKey,
        files: u64,
        bytes: u64,
        done: bool,
        error: Option<String>,
    ) {
        use super::FolderScanKey::{Grant, Job};
        let (grant_id, job_id) = match &key {
            Grant(grant) => (Some(grant.clone()), self.scan_pending.get(grant).cloned()),
            Job(job) => (None, Some(job.clone())),
        };
        if let Some(grant) = grant_id {
            // The dialog listens even before the job exists.
            self.emit_folder_scan(grant, files, bytes, done);
        }
        let Some(job_id) = job_id else {
            return;
        };
        if let Some(error) = error {
            if let Grant(grant) = &key {
                self.scan_pending.remove(grant);
            }
            self.stop_job(&job_id, &error);
            return;
        }
        if !done {
            return;
        }
        if let Grant(grant) = &key {
            self.scan_pending.remove(grant);
        }
        let persisted = store_call(&self.store, {
            let job_id = job_id.clone();
            move |store| store.record_upload_folder_scan(&job_id, files, bytes)
        })
        .await;
        if persisted.is_err() {
            self.stop_job(&job_id, "storage_failed");
            return;
        }
        let Some(job) = self.folder_jobs.get_mut(&job_id) else {
            return;
        };
        job.record.files_total = Some(files);
        job.record.bytes_total = Some(bytes);
        if job.record.state == UploadFolderJobState::Counting {
            job.record.state = UploadFolderJobState::Running;
        }
        self.mark_job_dirty(&job_id);
        self.maybe_feed().await;
    }

    /// The core-side count of a `counting` job after a restart (no platform
    /// scan is running for it).
    // reuse-ignore: spawns the core count of a counting job; distinct from the retry timer (shared spawn vocabulary only)
    pub(in crate::transfers) fn spawn_folder_count(&mut self, job_id: String) {
        let Some((assembly, job)) = self
            .upload
            .clone()
            .zip(self.folder_jobs.get(&job_id).map(|job| job.record.clone()))
        else {
            return;
        };
        let tx = self.commands.clone();
        self.spawns.spawn(
            "transfer.upload-folder-count",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let (files, bytes, error) =
                    match assembly.source.count_folder(&job.source_root).await {
                        Ok(count) => (count.files, count.bytes, None),
                        Err(error) => (0, 0, Some(stable_code(error).to_string())),
                    };
                let _ = tx.send(EngineCommand::UploadFolderScanProgress {
                    key: super::FolderScanKey::Job(job_id),
                    files,
                    bytes,
                    done: true,
                    error,
                });
            },
        );
    }

    /// LUP-B1A/B15: stop a job with a stable reason; running files end,
    /// queued files stay queued and are not fed.
    // reuse-ignore: stops a job with a reason; distinct from the check handler (shared vocabulary only)
    pub(in crate::transfers) fn stop_job(&mut self, job_id: &str, reason: &str) {
        let reason = if reason == "drive_not_found" {
            "target_deleted"
        } else {
            reason
        };
        let Some(job) = self.folder_jobs.get_mut(job_id) else {
            return;
        };
        job.record.state = UploadFolderJobState::Stopped;
        job.record.reason = Some(reason.to_string());
        let record = job.record.clone();
        let store = self.store.clone();
        self.spawns.spawn(
            "transfer.upload-folder-stop",
            crate::shared::tasks::TaskScope::Global,
            async move {
                let _ =
                    store_call(&store, move |store| store.update_upload_folder_job(&record)).await;
            },
        );
        self.mark_job_dirty(job_id);
    }

    /// LUP-B33: mark a job changed and arm the one 500 ms flush timer.
    // reuse-ignore: marks a job dirty and arms the flush timer; distinct from the retry timer (shared timer vocabulary only)
    pub(in crate::transfers) fn mark_job_dirty(&mut self, job_id: &str) {
        self.folders_dirty.insert(job_id.to_string());
        if self.folders_flush_pending || self.current.is_none() {
            return;
        }
        self.folders_flush_pending = true;
        let tx = self.commands.clone();
        self.spawns.spawn(
            "transfer.upload-folders-flush",
            crate::shared::tasks::TaskScope::Global,
            async move {
                crate::shared::retry::sleep_ms(crate::limits::UPLOAD_FOLDERS_FLUSH_MS).await;
                let _ = tx.send(EngineCommand::FlushUploadFolders);
            },
        );
    }
}

/// Walk the next portion and pre-list each new target directory once
/// (LUP-B14). Runs off the actor; every failure becomes a stable reason.
async fn prepare_portion(
    source: Arc<dyn SourceGrants>,
    remote: Arc<dyn UploadRemote>,
    fence: super::super::runner::UploadFence,
    job: UploadFolderJobRecord,
    mut listed: HashSet<String>,
    limit: usize,
) -> PreparedPortion {
    match prepare_portion_inner(source, remote, fence, &job, &mut listed, limit).await {
        Ok(portion) => portion,
        Err(error) => PreparedPortion {
            error: Some(stable_code(error).to_string()),
            ..PreparedPortion::default()
        },
    }
}

// reuse-ignore: walks+pre-lists a portion off the actor; distinct from the platform portion walk (shared vocabulary only)
async fn prepare_portion_inner(
    source: Arc<dyn SourceGrants>,
    remote: Arc<dyn UploadRemote>,
    fence: super::super::runner::UploadFence,
    job: &UploadFolderJobRecord,
    listed: &mut HashSet<String>,
    limit: usize,
) -> Result<PreparedPortion, DomainError> {
    let portion: FolderPortion = source
        .folder_portion(&job.source_root, job.cursor.as_deref(), limit)
        .await?;
    let account: AccountScope = job.account.clone();
    let target: Option<EntryId> = job.target.clone();
    let mut newly_listed = Vec::new();
    let mut children_cache: std::collections::HashMap<String, Option<Vec<UploadTargetChild>>> =
        std::collections::HashMap::new();
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let mut cursor = job.cursor.clone();
    for file in portion.files {
        let dir = job_relative_dir(&job.display_name, &file.relative_dir);
        if !listed.contains(&dir) {
            let children = fence
                .call(
                    "drive.list.children",
                    remote.list_upload_target(&account, target.as_ref(), &dir),
                )
                .await?;
            listed.insert(dir.clone());
            newly_listed.push(dir.clone());
            children_cache.insert(dir.clone(), children);
        }
        cursor = Some(cursor_path(&file));
        let already_there = children_cache
            .get(&dir)
            .and_then(|children| children.as_ref())
            .is_some_and(|children| {
                children.iter().any(|child| {
                    !child.folder
                        && child.name == file.name
                        && child.size == file.fingerprint.size_bytes
                })
            });
        if already_there {
            skipped.push(file);
        } else {
            files.push(file);
        }
    }
    Ok(PreparedPortion {
        files,
        skipped,
        listed_dirs: newly_listed,
        cursor,
        exhausted: portion.exhausted,
        error: None,
    })
}

/// The marker the worker reads to skip the per-file target-label read.
pub(in crate::transfers) fn is_job_task(record: &UploadTaskRecord) -> bool {
    is_upload_job_operation(&record.operation)
}
