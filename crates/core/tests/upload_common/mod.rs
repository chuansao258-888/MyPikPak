#![allow(dead_code)]

#[path = "../transfer_common.rs"]
mod transfer_common;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::DriveService,
    session::LOGIN_OPERATION,
    transfers::{
        ControlAction, ENQUEUE_OPERATION, TransferEvent, TransferService, TransferTaskView,
        TransferUpdate, UPLOAD_ENQUEUE_OPERATION, UPLOAD_RESULT_OPERATION, UploadAssembly,
        UploadCompletionSlot, UploadInput,
        ports::{
            FolderAdmission, InsertOutcome, ResolvedUpload, SegmentCheckpoint, SourceGrants,
            StorageError, TransferFuture, TransferStore, UploadFolderFailure, UploadPart,
            UploadPlan, UploadRemote, UploadRemoteCleanup, UploadRemoteRef, UploadResult,
            UploadWrite,
        },
    },
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
    session::AccountScope,
    transfers::{
        CommitIntent, FinalFile, OperationId, PrivatePath, SourceFingerprint, SourceGrantId,
        StagingFile, TransferId, TransferRequestRecord, TransferState, TransferTask,
        UploadAdmission, UploadCandidate, UploadCandidateKind, UploadFolderJobRecord,
        UploadFolderJobState, UploadReceipt, UploadTaskRecord,
    },
};
use tokio::sync::{mpsc, oneshot};
pub(crate) use transfer_common::Fixture;
use transfer_common::MemStore;
pub use transfer_common::TestClock;

#[derive(Default)]
struct MemoryRows {
    requests: HashMap<(String, String), (TransferRequestRecord, UploadAdmission)>,
    tasks: HashMap<TransferId, UploadTaskRecord>,
}

#[derive(Default)]
pub struct UploadStore {
    download: MemStore,
    uploads: Mutex<MemoryRows>,
    cleanups: Mutex<HashMap<TransferId, UploadRemoteCleanup>>,
    fail_cleanup_load: AtomicBool,
    fail_cleanup_mark: AtomicBool,
    fail_upload_save: AtomicBool,
    /// LUP F21: the next job-file settle fails once.
    fail_folder_complete_once: AtomicBool,
    /// LUP F24: counting job failures fails while set.
    fail_folder_failures: AtomicBool,
    /// LUP L1: job rows and the job each task belongs to.
    jobs: Mutex<HashMap<String, UploadFolderJobRecord>>,
    job_of: Mutex<HashMap<TransferId, String>>,
}

impl UploadStore {
    pub fn fail_cleanup_loads(&self, fail: bool) {
        self.fail_cleanup_load.store(fail, Relaxed);
    }
    pub fn fail_cleanup_marks(&self, fail: bool) {
        self.fail_cleanup_mark.store(fail, Relaxed);
    }
    pub fn fail_upload_saves(&self, fail: bool) {
        self.fail_upload_save.store(fail, Relaxed);
    }
    pub fn fail_next_folder_complete(&self) {
        self.fail_folder_complete_once.store(true, Relaxed);
    }
    pub fn fail_folder_failure_counts(&self, fail: bool) {
        self.fail_folder_failures.store(fail, Relaxed);
    }
}

macro_rules! downloads {
    ($(fn $name:ident(&self, $($arg:ident: $type:ty),*) -> $result:ty;)*) => {
        $(fn $name(&self, $($arg: $type),*) -> Result<$result, StorageError> {
            self.download.$name($($arg),*)
        })*
    };
}

impl TransferStore for UploadStore {
    downloads! {
        fn load_segments(&self, id: &TransferId) -> Vec<SegmentCheckpoint>;
        fn save_segments(&self, id: &TransferId, segments: &[SegmentCheckpoint]) -> ();
        fn checkpoint_segment(&self, id: &TransferId, segment_index: u32, downloaded_bytes: u64, total_transferred_bytes: u64) -> ();
        fn clear_segments(&self, id: &TransferId) -> ();
        fn load_account(&self, account: &str) -> Vec<TransferTask>;
        fn save_task_state(&self, id: &TransferId, state: TransferState, error: Option<&str>, bytes: Option<u64>) -> ();
        fn save_task_states(&self, rows: &[(TransferId, TransferState, Option<&str>, Option<u64>)]) -> ();
        fn checkpoint_progress(&self, id: &TransferId, bytes: u64) -> ();
        fn record_staging(&self, id: &TransferId, file: &StagingFile) -> ();
        fn record_commit_intent(&self, id: &TransferId, intent: &CommitIntent) -> ();
        fn mark_completed(&self, id: &TransferId, file: &FinalFile) -> ();
        fn clear_staging(&self, id: &TransferId) -> ();
        fn clear_commit(&self, id: &TransferId) -> ();
        fn reset_progress(&self, id: &TransferId) -> ();
        fn set_source_metadata(&self, id: &TransferId, identity: &str, bytes: u64) -> ();
        fn mark_removed(&self, id: &TransferId) -> ();
        fn set_removal_intent(&self, id: &TransferId) -> ();
        fn clear_intent(&self, id: &TransferId) -> ();
    }

    fn find_request(
        &self,
        account: &str,
        request: &str,
    ) -> Result<Option<TransferRequestRecord>, StorageError> {
        if let Some((header, _)) = self
            .uploads
            .lock()
            .unwrap()
            .requests
            .get(&(account.into(), request.into()))
        {
            return Ok(Some(header.clone()));
        }
        self.download.find_request(account, request)
    }

    fn insert_request_and_tasks(
        &self,
        header: &TransferRequestRecord,
        tasks: &[TransferTask],
    ) -> Result<InsertOutcome, StorageError> {
        if self
            .uploads
            .lock()
            .unwrap()
            .requests
            .contains_key(&(header.account_scope.clone(), header.request_id.clone()))
        {
            return Ok(InsertOutcome::Conflict);
        }
        self.download.insert_request_and_tasks(header, tasks)
    }

    fn load_uploads(&self, account: &str) -> Result<Vec<UploadTaskRecord>, StorageError> {
        let job_of = self.job_of.lock().unwrap();
        Ok(self
            .uploads
            .lock()
            .unwrap()
            .tasks
            .values()
            .filter(|task| task.account == account && !job_of.contains_key(&task.transfer_id))
            .cloned()
            .collect())
    }

    fn replay_upload(&self, account: &str, request: &str) -> Result<UploadAdmission, StorageError> {
        Ok(
            self.uploads.lock().unwrap().requests[&(account.into(), request.into())]
                .1
                .clone(),
        )
    }

    fn admit_upload(
        &self,
        header: &TransferRequestRecord,
        result: &UploadAdmission,
        tasks: &[UploadTaskRecord],
    ) -> Result<InsertOutcome, StorageError> {
        let mut rows = self.uploads.lock().unwrap();
        rows.requests.insert(
            (header.account_scope.clone(), header.request_id.clone()),
            (header.clone(), result.clone()),
        );
        rows.tasks.extend(
            tasks
                .iter()
                .map(|task| (task.transfer_id.clone(), task.clone())),
        );
        Ok(InsertOutcome::Inserted)
    }

    fn save_upload(
        &self,
        next: &UploadTaskRecord,
        previous: TransferState,
        attempt: u64,
    ) -> Result<(), StorageError> {
        if self.fail_upload_save.load(Relaxed) {
            return Err(StorageError::Failed);
        }
        let mut rows = self.uploads.lock().unwrap();
        let current = rows
            .tasks
            .get_mut(&next.transfer_id)
            .ok_or(StorageError::Failed)?;
        if current.state != previous || current.attempt != attempt {
            return Err(StorageError::Failed);
        }
        *current = next.clone();
        Ok(())
    }

    fn save_removed_upload(
        &self,
        next: &UploadTaskRecord,
        previous: TransferState,
        attempt: u64,
        cleanup: &UploadRemoteCleanup,
    ) -> Result<(), StorageError> {
        if self.fail_cleanup_mark.load(Relaxed) {
            return Err(StorageError::Failed);
        }
        self.save_upload(next, previous, attempt)?;
        self.cleanups
            .lock()
            .unwrap()
            .insert(cleanup.transfer_id.clone(), cleanup.clone());
        Ok(())
    }

    fn mark_upload_cleanup_task_sent(&self, id: &TransferId) -> Result<(), StorageError> {
        let mut cleanups = self.cleanups.lock().unwrap();
        let cleanup = cleanups.get_mut(id).ok_or(StorageError::Failed)?;
        cleanup.task_delete_sent = true;
        Ok(())
    }

    fn bump_unanswered_upload_cleanup(&self, id: &TransferId) -> Result<(), StorageError> {
        let mut cleanups = self.cleanups.lock().unwrap();
        let cleanup = cleanups.get_mut(id).ok_or(StorageError::Failed)?;
        cleanup.unanswered_starts += 1;
        Ok(())
    }

    fn clear_upload_remote_cleanup(&self, id: &TransferId) -> Result<(), StorageError> {
        self.cleanups.lock().unwrap().remove(id);
        Ok(())
    }

    fn load_upload_remote_cleanups(
        &self,
        account: &str,
    ) -> Result<Vec<UploadRemoteCleanup>, StorageError> {
        if self.fail_cleanup_load.load(Relaxed) {
            return Err(StorageError::Failed);
        }
        let mut rows: Vec<_> = self
            .cleanups
            .lock()
            .unwrap()
            .values()
            .filter(|cleanup| cleanup.account == account)
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.transfer_id.0.cmp(&b.transfer_id.0));
        Ok(rows)
    }

    // ---- LUP L1 folder jobs ----
    fn load_upload_folder_jobs(
        &self,
        account: &str,
    ) -> Result<Vec<UploadFolderJobRecord>, StorageError> {
        let mut jobs: Vec<_> = self
            .jobs
            .lock()
            .unwrap()
            .values()
            .filter(|job| job.account == account)
            .cloned()
            .collect();
        jobs.sort_by_key(|job| job.position);
        Ok(jobs)
    }

    fn load_upload_folder_job_tasks(
        &self,
        account: &str,
    ) -> Result<Vec<(String, UploadTaskRecord)>, StorageError> {
        let job_of = self.job_of.lock().unwrap();
        let rows = self.uploads.lock().unwrap();
        Ok(rows
            .tasks
            .values()
            .filter(|task| task.account == account)
            .filter_map(|task| {
                let job_id = job_of.get(&task.transfer_id)?;
                if matches!(
                    task.state,
                    TransferState::Failed | TransferState::Removed | TransferState::Completed
                ) {
                    return None;
                }
                Some((job_id.clone(), task.clone()))
            })
            .collect())
    }

    fn load_upload_folder_failed_tasks(
        &self,
        account: &str,
        job_id: &str,
    ) -> Result<Vec<UploadTaskRecord>, StorageError> {
        let job_of = self.job_of.lock().unwrap();
        let rows = self.uploads.lock().unwrap();
        let mut tasks: Vec<_> = rows
            .tasks
            .values()
            .filter(|task| {
                task.account == account
                    && task.state == TransferState::Failed
                    && job_of.get(&task.transfer_id).map(String::as_str) == Some(job_id)
            })
            .cloned()
            .collect();
        tasks.sort_by(|a, b| a.item_key.cmp(&b.item_key));
        Ok(tasks)
    }

    fn insert_upload_folder_jobs(
        &self,
        header: &TransferRequestRecord,
        jobs: &[UploadFolderJobRecord],
        result: &UploadAdmission,
        tasks: &[UploadTaskRecord],
    ) -> Result<FolderAdmission, StorageError> {
        let mut rows = self.uploads.lock().unwrap();
        let mut job_rows = self.jobs.lock().unwrap();
        if let Some((existing, _)) = rows
            .requests
            .get(&(header.account_scope.clone(), header.request_id.clone()))
        {
            let outcome = if existing.request_digest == header.request_digest {
                InsertOutcome::Replayed(header.clone())
            } else {
                InsertOutcome::Conflict
            };
            return Ok(FolderAdmission {
                outcome,
                inserted: Vec::new(),
                existing: Vec::new(),
            });
        }
        let mut inserted = Vec::new();
        let mut existing = Vec::new();
        for job in jobs {
            let live = job_rows.values().find(|live| {
                live.account == job.account
                    && live.source_root == job.source_root
                    && live.target == job.target
                    && live.state != UploadFolderJobState::Done
            });
            if let Some(live) = live {
                existing.push(live.clone());
                continue;
            }
            job_rows.insert(job.job_id.clone(), job.clone());
            inserted.push(job.clone());
        }
        rows.requests.insert(
            (header.account_scope.clone(), header.request_id.clone()),
            (header.clone(), result.clone()),
        );
        for task in tasks {
            rows.tasks.insert(task.transfer_id.clone(), task.clone());
        }
        Ok(FolderAdmission {
            outcome: InsertOutcome::Inserted,
            inserted,
            existing,
        })
    }

    fn replay_upload_folder_jobs(
        &self,
        account: &str,
        request: &str,
    ) -> Result<Vec<UploadFolderJobRecord>, StorageError> {
        let mut jobs: Vec<_> = self
            .jobs
            .lock()
            .unwrap()
            .values()
            .filter(|job| job.account == account && job.request_id == request)
            .cloned()
            .collect();
        jobs.sort_by_key(|job| job.position);
        Ok(jobs)
    }

    fn write_upload_folder_portion(
        &self,
        account: &str,
        job_id: &str,
        cursor: Option<&str>,
        skipped_files: u64,
        skipped_bytes: u64,
        tasks: &[UploadTaskRecord],
        mark_resent: bool,
    ) -> Result<(), StorageError> {
        let mut job_rows = self.jobs.lock().unwrap();
        let job = job_rows
            .get_mut(job_id)
            .filter(|job| job.account == account)
            .ok_or(StorageError::Failed)?;
        job.cursor = cursor.map(str::to_string);
        job.files_skipped += skipped_files;
        job.bytes_done += skipped_bytes;
        if mark_resent {
            job.resent = true;
        }
        let mut rows = self.uploads.lock().unwrap();
        let mut job_of = self.job_of.lock().unwrap();
        for task in tasks {
            replace_in_memory(&mut rows.tasks, &mut job_of, job_id, task);
        }
        Ok(())
    }

    fn complete_upload_folder_file(
        &self,
        account: &str,
        job_id: &str,
        id: &TransferId,
        bytes: u64,
    ) -> Result<(), StorageError> {
        if self.fail_folder_complete_once.swap(false, Relaxed) {
            return Err(StorageError::Failed);
        }
        let mut job_rows = self.jobs.lock().unwrap();
        let job = job_rows
            .get_mut(job_id)
            .filter(|job| job.account == account)
            .ok_or(StorageError::Failed)?;
        let mut rows = self.uploads.lock().unwrap();
        let mut job_of = self.job_of.lock().unwrap();
        let belongs = rows
            .tasks
            .get(id)
            .is_some_and(|task| task.account == account)
            && job_of.get(id).is_some_and(|job| job == job_id);
        if !belongs || rows.tasks.remove(id).is_none() || job_of.remove(id).is_none() {
            return Err(StorageError::Failed);
        }
        job.files_done += 1;
        job.bytes_done += bytes;
        Ok(())
    }

    fn remove_upload_folder_file(
        &self,
        record: &UploadTaskRecord,
        _previous: TransferState,
        _attempt: u64,
        cleanup: Option<&UploadRemoteCleanup>,
    ) -> Result<(), StorageError> {
        let mut rows = self.uploads.lock().unwrap();
        let mut job_of = self.job_of.lock().unwrap();
        rows.tasks.remove(&record.transfer_id);
        job_of.remove(&record.transfer_id);
        if let Some(cleanup) = cleanup {
            self.cleanups
                .lock()
                .unwrap()
                .insert(cleanup.transfer_id.clone(), cleanup.clone());
        }
        Ok(())
    }

    fn set_upload_folder_job_state(
        &self,
        account: &str,
        job_id: &str,
        state: UploadFolderJobState,
        reason: Option<&str>,
        completed_at: Option<u64>,
    ) -> Result<(), StorageError> {
        let mut jobs = self.jobs.lock().unwrap();
        let job = jobs
            .get_mut(job_id)
            .filter(|job| job.account == account)
            .ok_or(StorageError::Failed)?;
        job.state = state;
        job.reason = reason.map(str::to_string);
        job.completed_at = completed_at;
        Ok(())
    }

    fn retarget_upload_folder_job(
        &self,
        account: &str,
        job_id: &str,
        target: Option<&mypikpak_domain::drive::EntryId>,
    ) -> Result<(), StorageError> {
        let mut jobs = self.jobs.lock().unwrap();
        let job = jobs
            .get_mut(job_id)
            .filter(|job| job.account == account)
            .ok_or(StorageError::Failed)?;
        job.target = target.cloned();
        let job_of = self.job_of.lock().unwrap();
        let mut rows = self.uploads.lock().unwrap();
        for (id, task) in rows.tasks.iter_mut() {
            if task.account == account && job_of.get(id).map(String::as_str) == Some(job_id) {
                task.target = target.cloned();
            }
        }
        Ok(())
    }

    fn retry_upload_folder_failures(
        &self,
        account: &str,
        job_id: &str,
        tasks: &[UploadTaskRecord],
    ) -> Result<(), StorageError> {
        if !self
            .jobs
            .lock()
            .unwrap()
            .get(job_id)
            .is_some_and(|job| job.account == account)
        {
            return Err(StorageError::Failed);
        }
        let mut rows = self.uploads.lock().unwrap();
        let mut job_of = self.job_of.lock().unwrap();
        for task in tasks {
            replace_in_memory(&mut rows.tasks, &mut job_of, job_id, task);
        }
        Ok(())
    }

    fn record_upload_folder_scan(
        &self,
        account: &str,
        job_id: &str,
        files_total: u64,
        bytes_total: u64,
    ) -> Result<(), StorageError> {
        let mut jobs = self.jobs.lock().unwrap();
        let job = jobs
            .get_mut(job_id)
            .filter(|job| job.account == account)
            .ok_or(StorageError::Failed)?;
        job.files_total = Some(files_total);
        job.bytes_total = Some(bytes_total);
        if job.state == UploadFolderJobState::Counting {
            job.state = UploadFolderJobState::Running;
        }
        Ok(())
    }

    fn count_upload_folder_failures(
        &self,
        account: &str,
        job_id: &str,
    ) -> Result<u64, StorageError> {
        if self.fail_folder_failures.load(Relaxed) {
            return Err(StorageError::Failed);
        }
        Ok(self.load_upload_folder_failed_tasks(account, job_id)?.len() as u64)
    }

    fn read_upload_folder_failures(
        &self,
        account: &str,
        job_id: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<Vec<UploadFolderFailure>, StorageError> {
        let tasks = self.load_upload_folder_failed_tasks(account, job_id)?;
        Ok(tasks
            .into_iter()
            .filter(|task| cursor.is_none_or(|cursor| task.item_key.as_str() > cursor))
            .take(limit as usize)
            .map(|task| UploadFolderFailure {
                task_id: task.transfer_id,
                relative_path: if task.relative_dir.is_empty() {
                    task.name.clone()
                } else {
                    format!("{}/{}", task.relative_dir, task.name)
                },
                reason: task.error,
                item_key: task.item_key,
            })
            .collect())
    }

    fn insert_upload_folder_failures(
        &self,
        account: &str,
        job_id: &str,
        tasks: &[UploadTaskRecord],
    ) -> Result<(), StorageError> {
        let mut jobs = self.jobs.lock().unwrap();
        let job = jobs
            .get_mut(job_id)
            .filter(|job| job.account == account)
            .ok_or(StorageError::Failed)?;
        let failed_bytes: u64 = tasks.iter().map(|task| task.fingerprint.size_bytes).sum();
        job.files_done = job.files_done.saturating_sub(tasks.len() as u64);
        job.bytes_done = job.bytes_done.saturating_sub(failed_bytes);
        let mut rows = self.uploads.lock().unwrap();
        let mut job_of = self.job_of.lock().unwrap();
        for task in tasks {
            replace_in_memory(&mut rows.tasks, &mut job_of, job_id, task);
        }
        Ok(())
    }

    fn remove_upload_folder_job(&self, account: &str, job_id: &str) -> Result<(), StorageError> {
        let mut jobs = self.jobs.lock().unwrap();
        if !jobs.get(job_id).is_some_and(|job| job.account == account) {
            return Err(StorageError::Failed);
        }
        jobs.remove(job_id);
        let mut job_of = self.job_of.lock().unwrap();
        let ids: Vec<_> = job_of
            .iter()
            .filter(|(_, job)| *job == job_id)
            .map(|(id, _)| id.clone())
            .collect();
        let mut rows = self.uploads.lock().unwrap();
        for id in ids {
            if rows
                .tasks
                .get(&id)
                .is_some_and(|task| task.account == account)
            {
                job_of.remove(&id);
                rows.tasks.remove(&id);
            }
        }
        Ok(())
    }
}

/// F4a/F7/F20: one row per file; a replaced row leaves no earlier row behind.
fn replace_in_memory(
    tasks: &mut HashMap<TransferId, UploadTaskRecord>,
    job_of: &mut HashMap<TransferId, String>,
    job_id: &str,
    task: &UploadTaskRecord,
) {
    let old: Vec<TransferId> = tasks
        .iter()
        .filter(|(id, existing)| {
            existing.account == task.account
                && existing.item_key == task.item_key
                && job_of.get(*id).map(String::as_str) == Some(job_id)
        })
        .map(|(id, _)| id.clone())
        .collect();
    for id in old {
        tasks.remove(&id);
        job_of.remove(&id);
    }
    tasks.insert(task.transfer_id.clone(), task.clone());
    job_of.insert(task.transfer_id.clone(), job_id.to_string());
}

#[derive(Default)]
pub struct UploadSource {
    pub resolves: AtomicUsize,
    pub changed: AtomicBool,
}

const FILE_SIZE: u64 = 6;

impl SourceGrants for UploadSource {
    fn resolve(
        &self,
        _: &str,
        grant: &SourceGrantId,
    ) -> Result<(UploadCandidate, Vec<ResolvedUpload>, u32), DomainError> {
        self.resolves.fetch_add(1, Relaxed);
        let (files, size, folder, empty) = match grant.0.as_str() {
            "denied" => return Err(DomainError::SourceUnreadable),
            "large" => (1, 1_u64 << 45, false, 0),
            "empty" => (0, 0, true, 1),
            "directory" => (2, FILE_SIZE, true, 1),
            _ => (1, FILE_SIZE, false, 0),
        };
        Ok((
            UploadCandidate {
                source_grant_id: grant.clone(),
                kind: if folder {
                    UploadCandidateKind::Directory
                } else {
                    UploadCandidateKind::File
                },
                display_name: if folder {
                    "folder".into()
                } else {
                    "same.bin".into()
                },
                relative_dir: String::new(),
                file_count: files,
                total_bytes: size * u64::from(files),
            },
            (0..files)
                .map(|index| ResolvedUpload {
                    path: PrivatePath(format!("private-{}-{index}", grant.0)),
                    fingerprint: SourceFingerprint {
                        size_bytes: size,
                        modified_at_unix_ms: 1,
                        identity: Some("identity".into()),
                        content_hash: None,
                    },
                    name: "same.bin".into(),
                    relative_dir: if folder {
                        format!("folder/branch{index}")
                    } else {
                        String::new()
                    },
                })
                .collect(),
            empty,
        ))
    }
    fn consume(&self, _: &str, _: &[SourceGrantId]) {}
    fn fingerprint<'a>(&'a self, _: &'a PrivatePath) -> TransferFuture<'a, SourceFingerprint> {
        Box::pin(async move {
            Ok(SourceFingerprint {
                size_bytes: FILE_SIZE,
                modified_at_unix_ms: if self.changed.load(Relaxed) { 2 } else { 1 },
                identity: Some("identity".into()),
                content_hash: None,
            })
        })
    }
    fn hash<'a>(&'a self, _: &'a PrivatePath) -> TransferFuture<'a, String> {
        Box::pin(async { Ok("synthetic-hash".into()) })
    }
    fn read<'a>(
        &'a self,
        _: &'a PrivatePath,
        offset: u64,
        len: usize,
    ) -> TransferFuture<'a, Vec<u8>> {
        Box::pin(async move {
            Ok((offset..offset + len as u64)
                .map(|byte| byte as u8)
                .collect())
        })
    }
}

type Gate = (oneshot::Sender<()>, oneshot::Receiver<()>);
type PartResponse = (String, u64, Option<UploadReceipt>);

pub struct UploadPeer {
    pub plan: UploadPlan,
    pub lost: AtomicBool,
    /// TRF-D06: the whole-file write panics the worker task instead of answering.
    pub panic_whole: AtomicBool,
    pub report_unknown: AtomicBool,
    pub reject_part: Mutex<Option<DomainError>>,
    pub probes: AtomicUsize,
    pub submissions: AtomicUsize,
    pub reconciles: AtomicUsize,
    pub offsets: Mutex<Vec<u64>>,
    pub operations: Mutex<Vec<OperationId>>,
    /// Operations whose create write left the peer (TRF-U01 evidence).
    pub created: Mutex<HashMap<String, String>>,
    gate: Mutex<Option<Gate>>,
}

impl UploadPeer {
    fn new(plan: UploadPlan) -> Self {
        Self {
            plan,
            lost: AtomicBool::new(false),
            panic_whole: AtomicBool::new(false),
            report_unknown: AtomicBool::new(false),
            reject_part: Mutex::new(None),
            probes: AtomicUsize::new(0),
            submissions: AtomicUsize::new(0),
            reconciles: AtomicUsize::new(0),
            offsets: Mutex::default(),
            operations: Mutex::default(),
            created: Mutex::default(),
            gate: Mutex::default(),
        }
    }

    pub fn gate_part(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (enter, entered) = oneshot::channel();
        let (release, wait) = oneshot::channel();
        *self.gate.lock().unwrap() = Some((enter, wait));
        (entered, release)
    }

    fn finish(&self, request: &UploadWrite<'_>) -> Result<UploadReceipt, DomainError> {
        self.submissions.fetch_add(1, Relaxed);
        self.operations
            .lock()
            .unwrap()
            .push(request.operation.clone());
        if self.lost.load(Relaxed) {
            return Err(DomainError::OutcomeUnknown);
        }
        Ok(receipt(request.operation))
    }
}

fn receipt(operation: &OperationId) -> UploadReceipt {
    UploadReceipt {
        remote_entry_id: EntryId(operation.0.clone()),
        final_name: "remote.bin".into(),
    }
}

impl UploadRemote for UploadPeer {
    fn probe_instant<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadPlan> {
        Box::pin(async move {
            assert_eq!(write.hash, "synthetic-hash");
            self.probes.fetch_add(1, Relaxed);
            // The create write left: name the entry it produced (TRF-U01).
            self.created.lock().unwrap().insert(
                write.operation.0.clone(),
                format!("task-{}", write.operation.0),
            );
            Ok(self.plan)
        })
    }
    fn commit_instant<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move { self.finish(write) })
    }
    fn upload_whole<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
        bytes: Vec<u8>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            if self.panic_whole.load(Relaxed) {
                panic!("synthetic provider panic");
            }
            assert_eq!(bytes, [0, 1, 2, 3, 4, 5]);
            self.finish(write)
        })
    }
    fn upload_part<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
        part: UploadPart<'a>,
    ) -> TransferFuture<'a, PartResponse> {
        Box::pin(async move {
            self.offsets.lock().unwrap().push(part.offset);
            let gate = self.gate.lock().unwrap().take();
            if let Some((enter, wait)) = gate {
                let _ = enter.send(());
                let _ = wait.await;
            }
            if part.offset > 0 {
                assert_eq!(part.session, Some("remote-checkpoint"));
                if let Some(error) = self.reject_part.lock().unwrap().take() {
                    return Err(error);
                }
            }
            let next = part.offset + part.bytes.len() as u64;
            Ok((
                "remote-checkpoint".into(),
                next,
                if part.last {
                    Some(self.finish(write)?)
                } else {
                    None
                },
            ))
        })
    }
    fn get_upload_result<'a>(
        &'a self,
        _: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async move {
            self.reconciles.fetch_add(1, Relaxed);
            let operations = self.operations.lock().unwrap();
            Ok(if self.report_unknown.load(Relaxed) {
                UploadResult::Unknown
            } else if operations.contains(operation) {
                UploadResult::Confirmed(receipt(operation))
            } else {
                UploadResult::Absent
            })
        })
    }
    /// TRF-U01: the references the create write produced for this operation.
    fn upload_remote_ref<'a>(
        &'a self,
        _: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, Option<UploadRemoteRef>> {
        Box::pin(async move {
            let task_id = self.created.lock().unwrap().get(&operation.0).cloned();
            Ok(task_id.map(|task_id| UploadRemoteRef {
                remote_file_id: Some(operation.0.clone()),
                task_id: Some(task_id),
                receipt: None,
            }))
        })
    }
    /// TRF-U02: the same answer as `get_upload_result`, proven by the id.
    fn get_upload_result_by_ref<'a>(
        &'a self,
        _: &'a AccountScope,
        remote: &'a UploadRemoteRef,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async move {
            self.reconciles.fetch_add(1, Relaxed);
            if self.report_unknown.load(Relaxed) {
                return Ok(UploadResult::Unknown);
            }
            let named = remote.remote_file_id.as_deref().unwrap_or_default();
            let operation = self
                .operations
                .lock()
                .unwrap()
                .iter()
                .find(|operation| operation.0 == named)
                .cloned();
            Ok(match operation {
                Some(operation) => UploadResult::Confirmed(receipt(&operation)),
                None => UploadResult::Absent,
            })
        })
    }
}

pub struct UploadFixture {
    fixture: Fixture,
    pub sid: String,
    pub store: Arc<UploadStore>,
    pub provider: Arc<UploadPeer>,
    pub source: Arc<UploadSource>,
    pub service: Arc<TransferService>,
}

impl UploadFixture {
    pub async fn new(plan: UploadPlan) -> Self {
        let fixture = Fixture::build(true, true, TestClock::auto(), 0);
        let sid = fixture.login("synthetic-a").await;
        let store = Arc::new(UploadStore::default());
        let provider = Arc::new(UploadPeer::new(plan));
        let source = Arc::new(UploadSource::default());
        let service = Self::service(&fixture, store.clone(), provider.clone(), source.clone());
        Self {
            fixture,
            sid,
            store,
            provider,
            source,
            service,
        }
    }

    pub async fn with_sources(
        plan: UploadPlan,
        source: Arc<dyn SourceGrants>,
        clock: Arc<TestClock>,
    ) -> Self {
        let fixture = Fixture::build(true, true, clock, 0);
        let sid = fixture.login("synthetic-a").await;
        let store = Arc::new(UploadStore::default());
        let provider = Arc::new(UploadPeer::new(plan));
        let service =
            Self::service_with_dyn_source(&fixture, store.clone(), provider.clone(), source);
        Self {
            fixture,
            sid,
            store,
            provider,
            source: Arc::new(UploadSource::default()),
            service,
        }
    }

    fn service(
        fixture: &Fixture,
        store: Arc<UploadStore>,
        remote: Arc<UploadPeer>,
        source: Arc<UploadSource>,
    ) -> Arc<TransferService> {
        Self::service_with_dyn_source(fixture, store, remote, source)
    }

    fn service_with_dyn_source(
        fixture: &Fixture,
        store: Arc<UploadStore>,
        remote: Arc<UploadPeer>,
        source: Arc<dyn SourceGrants>,
    ) -> Arc<TransferService> {
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
                &[
                    (LOGIN_OPERATION, AdapterKind::Fake),
                    (ENQUEUE_OPERATION, AdapterKind::Fake),
                    (UPLOAD_ENQUEUE_OPERATION, AdapterKind::Fake),
                    (UPLOAD_RESULT_OPERATION, AdapterKind::Fake),
                    ("transfer.upload.probe", AdapterKind::Fake),
                    ("transfer.upload.put", AdapterKind::Fake),
                    ("transfer.upload.complete", AdapterKind::Fake),
                ],
            )
            .unwrap(),
        );
        let drive = Arc::new(DriveService::new(
            capability.clone(),
            fixture.session.clone(),
            None,
        ));
        TransferService::with_uploads(
            capability,
            fixture.session.clone(),
            Some(fixture.remote.clone()),
            Some(store),
            Arc::new(fixture.fs.clone()),
            fixture.clock.clone(),
            0,
            Some(UploadAssembly {
                source,
                remote,
                drive,
                completion: Arc::new(UploadCompletionSlot::new()),
                cloud: None,
                trash: None,
            }),
            None,
        )
    }

    pub fn reopen(&mut self) {
        self.service = Self::service(
            &self.fixture,
            self.store.clone(),
            self.provider.clone(),
            self.source.clone(),
        );
    }

    pub async fn admit(
        &self,
        request_id: &str,
        ids: &[&str],
    ) -> Result<UploadAdmission, DomainError> {
        self.service
            .enqueue_upload(
                &self.sid,
                UploadInput {
                    request_id: request_id.into(),
                    grants: ids.iter().map(|id| SourceGrantId((*id).into())).collect(),
                    target: None,
                },
            )
            .await
    }

    pub async fn download(&self, request: &str) -> Result<TransferId, DomainError> {
        self.fixture
            .remote
            .add_file("local-test", "file.bin", EntryCategory::Other, 128);
        let result = self
            .service
            .enqueue_download(
                &self.sid,
                request,
                vec![EntryId("local-test".into())],
                self.fixture.destination(),
            )
            .await?;
        Ok(result.accepted_transfer_ids[0].clone())
    }

    pub fn gate_download(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        self.fixture.remote.gate_first_chunk()
    }

    pub async fn control(&self, id: &TransferId, action: ControlAction) -> u64 {
        self.service
            .control(&self.sid, action, vec![id.clone()])
            .await
            .unwrap()
            .skipped_count
    }

    pub async fn subscribe(&self) -> mpsc::Receiver<TransferEvent> {
        self.service.subscribe(&self.sid).await.unwrap()
    }
}

pub fn id(result: &UploadAdmission) -> TransferId {
    TransferId(result.items[0].upload_id.as_ref().unwrap().0.clone())
}

pub async fn wait_state(
    events: &mut mpsc::Receiver<TransferEvent>,
    task_id: &TransferId,
    state: TransferState,
) -> TransferTaskView {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let result = match events.recv().await.expect("open projection") {
                TransferEvent::Snapshot(snapshot) => snapshot
                    .tasks
                    .into_iter()
                    .find(|task| &task.transfer_id == task_id && task.state == state),
                TransferEvent::Delta {
                    update: TransferUpdate::Task(task),
                    ..
                } if &task.transfer_id == task_id && task.state == state => Some(task),
                _ => None,
            };
            if let Some(result) = result {
                return result;
            }
        }
    })
    .await
    .expect("task did not reach expected state")
}
