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

/// The one store entry point of a portion write (feeding and the B18 re-send).
#[allow(clippy::too_many_arguments)]
pub(in crate::transfers) async fn write_folder_portion(
    store: &Arc<dyn crate::transfers::ports::TransferStore>,
    account: AccountScope,
    job_id: &str,
    cursor: Option<&str>,
    skipped_files: u64,
    skipped_bytes: u64,
    tasks: &[UploadTaskRecord],
    mark_resent: bool,
) -> Result<(), DomainError> {
    let job_id = job_id.to_string();
    let cursor = cursor.map(str::to_string);
    let tasks = tasks.to_vec();
    store_call(store, move |store| {
        store.write_upload_folder_portion(
            &account,
            &job_id,
            cursor.as_deref(),
            skipped_files,
            skipped_bytes,
            &tasks,
            mark_resent,
        )
    })
    .await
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
                let account = record.account.clone();
                let job_id = record.job_id.clone();
                move |store| store.count_upload_folder_failures(&account, &job_id)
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
        self.maybe_check().await;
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
                    let mut record = record;
                    record.files_total = Some(files);
                    record.bytes_total = Some(bytes);
                    if record.state == UploadFolderJobState::Counting {
                        record.state = UploadFolderJobState::Running;
                    }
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
                // F23: the flag clears on drop, a panic in the portion included.
                let _guard = FolderTaskGuard {
                    tx: tx.clone(),
                    job_id: job_id.clone(),
                    checking: false,
                };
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

    /// F23: the portion/check task ended (also on panic); clear its flag and
    /// let the next one be armed.
    pub(in crate::transfers) async fn handle_folder_task_ended(
        &mut self,
        job_id: String,
        checking: bool,
    ) {
        if checking {
            if self.checking_job.as_deref() == Some(job_id.as_str()) {
                self.checking_job = None;
                self.maybe_check().await;
            }
        } else if self.feeding_job.as_deref() == Some(job_id.as_str()) {
            self.feeding_job = None;
            self.maybe_feed().await;
        }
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
            .map(|file| job_task_record(&record, file, &current.session_id, now, false))
            .collect();
        let skipped_bytes: u64 = portion
            .skipped
            .iter()
            .map(|file| file.fingerprint.size_bytes)
            .sum();
        let cursor = portion.cursor.clone();
        let written = write_folder_portion(
            &self.store,
            record.account.clone(),
            &job_id,
            cursor.as_deref(),
            portion.skipped.len() as u64,
            skipped_bytes,
            &tasks,
            false,
        )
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
        self.maybe_check().await;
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
            self.emit_folder_scan(grant.clone(), files, bytes, done);
            // F13: keep the last count per grant until the job registers.
            if job_id.is_none() {
                self.scan_last.insert(grant, (files, bytes, done));
            }
        }
        let Some(job_id) = job_id else {
            return;
        };
        if let Some(error) = error {
            if let Grant(grant) = &key {
                self.scan_pending.remove(grant);
                self.scan_last.remove(grant);
            }
            self.stop_job(&job_id, &error);
            return;
        }
        if !done {
            return;
        }
        if let Grant(grant) = &key {
            self.scan_pending.remove(grant);
            self.scan_last.remove(grant);
        }
        self.apply_scan_done(&job_id, files, bytes, true).await;
    }

    /// F13: persist the finished count of a job; `transition` lets the store
    /// move counting -> running while the in-memory row was already updated.
    async fn apply_scan_done(&mut self, job_id: &str, files: u64, bytes: u64, transition: bool) {
        let Some(record) = self.folder_jobs.get(job_id).map(|job| job.record.clone()) else {
            return;
        };
        let persisted = store_call(&self.store, {
            let account = record.account.clone();
            let job_id = job_id.to_string();
            move |store| store.record_upload_folder_scan(&account, &job_id, files, bytes)
        })
        .await;
        if persisted.is_err() {
            self.stop_job(job_id, "storage_failed");
            return;
        }
        if let Some(job) = self.folder_jobs.get_mut(job_id) {
            job.record.files_total = Some(files);
            job.record.bytes_total = Some(bytes);
            if transition && job.record.state == UploadFolderJobState::Counting {
                job.record.state = UploadFolderJobState::Running;
            }
        }
        self.mark_job_dirty(job_id);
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
        let job_id = job_id.to_string();
        let reason = match reason {
            "drive_not_found" | "destination_unavailable" => "target_deleted",
            other => other,
        };
        let reason = normalize_job_reason(reason);
        let account = {
            let Some(job) = self.folder_jobs.get_mut(&job_id) else {
                return;
            };
            job.record.state = UploadFolderJobState::Stopped;
            job.record.reason = Some(reason.clone());
            job.record.account.clone()
        };
        let store = self.store.clone();
        let store_job = job_id.clone();
        let store_reason = reason.clone();
        self.spawns.spawn(
            "transfer.upload-folder-stop",
            crate::shared::tasks::TaskScope::Global,
            async move {
                // F8: only the state columns; concurrent counts are not overwritten.
                let _ = store_call(&store, move |store| {
                    store.set_upload_folder_job_state(
                        &account,
                        &store_job,
                        UploadFolderJobState::Stopped,
                        Some(&store_reason),
                        None,
                    )
                })
                .await;
            },
        );
        self.mark_job_dirty(&job_id);
        self.maybe_notify_drop(&job_id);
    }

    /// F15: one end event per drop, sent when the last job of a request has
    /// ended, through the same terminal path as a normal upload.
    // reuse-ignore: drop-level terminal event; the name overlaps observe_terminal, the job-level observer (distinct responsibility)
    pub(in crate::transfers) fn maybe_notify_drop(&mut self, job_id: &str) {
        let Some(request_id) = self
            .folder_jobs
            .get(job_id)
            .map(|job| job.record.request_id.clone())
        else {
            return;
        };
        if self.drop_notified.contains(&request_id) {
            return;
        }
        let (all_ended, failed) = {
            let jobs: Vec<&FolderJobRuntime> = self
                .folder_jobs
                .values()
                .filter(|job| job.record.request_id == request_id)
                .collect();
            let all_ended = !jobs.is_empty()
                && jobs.iter().all(|job| {
                    matches!(
                        job.record.state,
                        UploadFolderJobState::Done | UploadFolderJobState::Stopped
                    )
                });
            let failed = jobs.iter().any(|job| {
                job.files_failed > 0 || job.record.state == UploadFolderJobState::Stopped
            });
            (all_ended, failed)
        };
        if !all_ended {
            return;
        }
        self.drop_notified.insert(request_id.clone());
        self.terminal_revision += 1;
        let event = mypikpak_domain::settings::TerminalEvent {
            task_id: request_id,
            kind: if failed {
                mypikpak_domain::settings::NotificationKind::TaskFailed
            } else {
                mypikpak_domain::settings::NotificationKind::TaskCompleted
            },
            revision: self.terminal_revision,
            source: mypikpak_domain::settings::TerminalSource::Upload,
        };
        self.terminal_subscribers
            .retain(|sender| sender.send(event.clone()).is_ok());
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

/// F17: a job reason is one of the wire §9 codes; anything else becomes a
/// failure-limit code with its stable code.
pub(in crate::transfers) fn normalize_job_reason(reason: &str) -> String {
    match reason {
        "space"
        | "traffic"
        | "daily"
        | "target_deleted"
        | "target_parent_deleted"
        | "source_missing"
        | "source_unreadable"
        | "storage_failed"
        | "cancelled" => reason.to_string(),
        _ if reason.starts_with("failure_limit:") => reason.to_string(),
        _ => format!("failure_limit:{reason}"),
    }
}

/// F23: clears the feeding/checking flag on drop, a panic included.
pub(in crate::transfers) struct FolderTaskGuard {
    pub(in crate::transfers) tx: tokio::sync::mpsc::UnboundedSender<EngineCommand>,
    pub(in crate::transfers) job_id: String,
    pub(in crate::transfers) checking: bool,
}

impl Drop for FolderTaskGuard {
    // reuse-ignore: clears the folder-task flag on task drop (panic safety)
    fn drop(&mut self) {
        let _ = self.tx.send(EngineCommand::FolderTaskEnded {
            job_id: self.job_id.clone(),
            checking: self.checking,
        });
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
