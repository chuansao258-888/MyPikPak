use std::{future::Future, pin::Pin, sync::Arc};

use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    session::AccountScope,
    transfers::{
        CommitIntent, DownloadSource, DownloadSourceToken, DownloadStream, FileIdentity, FinalFile,
        FolderPage, PrivatePath, StagingFile, TransferId, TransferRequestRecord, TransferState,
        TransferTask, UploadAdmission, UploadTaskRecord,
    },
};

pub type TransferFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;

/// One redacted diagnostic line per call, the same shape the search and
/// thumbnail services take (BRW-B19b): the shell owns the destination and the
/// transfer layer never names a path, id list or URL in it.
pub type DiagSink = Arc<dyn Fn(String) + Send + Sync>;

pub trait TransferRemote: Send + Sync {
    fn resolve_source<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> TransferFuture<'a, DownloadSource>;
    fn open_stream<'a>(
        &'a self,
        account: &'a AccountScope,
        token: &'a DownloadSourceToken,
        offset: u64,
        max_len: u64,
    ) -> TransferFuture<'a, DownloadStream>;
    fn list_folder_children<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
        cursor: Option<&'a str>,
    ) -> TransferFuture<'a, FolderPage>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageError {
    Failed,
    MigrationFailed,
}

#[derive(Clone, Debug)]
pub enum InsertOutcome {
    Inserted,
    Replayed(TransferRequestRecord),
    Conflict,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentCheckpoint {
    pub segment_index: u32,
    pub start_offset: u64,
    pub end_offset: u64,
    pub downloaded_bytes: u64,
}

/// LC-35: a removed unfinished upload whose server task or placeholder still
/// needs cleanup. Mirrors the TRF-D02 deferred staging cleanup.
/// `task_delete_sent` is set before the server task is deleted; only then does
/// a missing task mean that the placeholder is still ours to look at.
/// `unanswered_starts` counts the starts of the app whose retry got no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadRemoteCleanup {
    pub transfer_id: TransferId,
    pub account: AccountScope,
    pub remote_task_id: String,
    pub remote_file_id: String,
    pub task_delete_sent: bool,
    pub unanswered_starts: u32,
}

/// Synchronous store port; implementations serialize writes internally and are
/// called through `tokio::task::spawn_blocking` by the service.
pub trait TransferStore: Send + Sync {
    fn load_segments(&self, _id: &TransferId) -> Result<Vec<SegmentCheckpoint>, StorageError> {
        Ok(Vec::new())
    }
    fn save_segments(
        &self,
        _id: &TransferId,
        _segments: &[SegmentCheckpoint],
    ) -> Result<(), StorageError> {
        Ok(())
    }
    fn checkpoint_segment(
        &self,
        _id: &TransferId,
        _segment_index: u32,
        _downloaded_bytes: u64,
        _total_transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        Ok(())
    }
    fn clear_segments(&self, _id: &TransferId) -> Result<(), StorageError> {
        Ok(())
    }
    fn upload_outcome(
        &self,
        account: &str,
        request_id: &str,
    ) -> Result<mypikpak_domain::library::UploadOutcome, StorageError> {
        use mypikpak_domain::library::UploadOutcome;
        Ok(self
            .find_upload(account, request_id)?
            .unwrap_or(UploadOutcome::Pending))
    }
    /// SAI-R6: `None` when the queue has no upload task with this request id;
    /// `Some(UploadOutcome::Pending)` while it is still under way.
    fn find_upload(
        &self,
        account: &str,
        request_id: &str,
    ) -> Result<Option<mypikpak_domain::library::UploadOutcome>, StorageError> {
        use mypikpak_domain::library::UploadOutcome;
        Ok(self
            .load_uploads(account)?
            .into_iter()
            .find(|r| r.request_id == request_id)
            .map(|r| {
                UploadOutcome::from_state(
                    r.state,
                    r.receipt.map(|v| (v.remote_entry_id.0, v.final_name)),
                    r.error,
                )
            }))
    }
    fn load_uploads(&self, _account: &str) -> Result<Vec<UploadTaskRecord>, StorageError> {
        Ok(Vec::new())
    }
    fn load_upload_multipart_checkpoint(
        &self,
        _id: &TransferId,
    ) -> Result<Option<UploadMultipartCheckpoint>, StorageError> {
        Ok(None)
    }
    fn save_upload_multipart_session(
        &self,
        _id: &TransferId,
        _upload_id: &str,
        _remote_file_id: &str,
        _part_bytes: usize,
    ) -> Result<(), StorageError> {
        Ok(())
    }
    fn record_upload_multipart_part(
        &self,
        _id: &TransferId,
        _part_number: u32,
        _etag: &str,
        _total_transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        Ok(())
    }
    fn clear_upload_multipart_checkpoint(&self, _id: &TransferId) -> Result<(), StorageError> {
        Ok(())
    }
    fn replay_upload(
        &self,
        _account: &str,
        _request: &str,
    ) -> Result<UploadAdmission, StorageError> {
        Err(StorageError::Failed)
    }
    fn admit_upload(
        &self,
        _header: &TransferRequestRecord,
        _result: &UploadAdmission,
        _tasks: &[UploadTaskRecord],
    ) -> Result<InsertOutcome, StorageError> {
        Err(StorageError::Failed)
    }
    /// Mutates the task and its ledger row in the same transaction.
    fn save_upload(
        &self,
        _record: &UploadTaskRecord,
        _previous: TransferState,
        _attempt: u64,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn find_request(
        &self,
        account: &str,
        request_id: &str,
    ) -> Result<Option<TransferRequestRecord>, StorageError>;
    fn insert_request_and_tasks(
        &self,
        request: &TransferRequestRecord,
        tasks: &[TransferTask],
    ) -> Result<InsertOutcome, StorageError>;
    fn load_account(&self, account: &str) -> Result<Vec<TransferTask>, StorageError>;
    fn save_task_state(
        &self,
        id: &TransferId,
        state: TransferState,
        error_code: Option<&str>,
        transferred_bytes: Option<u64>,
    ) -> Result<(), StorageError>;
    fn save_task_states(
        &self,
        rows: &[(TransferId, TransferState, Option<&str>, Option<u64>)],
    ) -> Result<(), StorageError>;
    fn checkpoint_progress(
        &self,
        id: &TransferId,
        transferred_bytes: u64,
    ) -> Result<(), StorageError>;
    fn record_staging(&self, id: &TransferId, staging: &StagingFile) -> Result<(), StorageError>;
    fn record_commit_intent(
        &self,
        id: &TransferId,
        intent: &CommitIntent,
    ) -> Result<(), StorageError>;
    fn mark_completed(&self, id: &TransferId, final_file: &FinalFile) -> Result<(), StorageError>;
    fn clear_staging(&self, id: &TransferId) -> Result<(), StorageError>;
    fn clear_commit(&self, id: &TransferId) -> Result<(), StorageError>;
    fn reset_progress(&self, id: &TransferId) -> Result<(), StorageError>;
    fn set_source_metadata(
        &self,
        id: &TransferId,
        identity: &str,
        bytes: u64,
    ) -> Result<(), StorageError>;
    fn mark_removed(&self, id: &TransferId) -> Result<(), StorageError>;
    /// TRF-D02: the staging file could not be deleted yet; keep its path, owner
    /// and identity on the row and retry the cleanup at startup.
    fn mark_staging_cleanup_pending(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// TRF-D02: removed tombstone that still owns a staging file to delete.
    fn mark_removed_pending_cleanup(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// TRF-D02: staging files awaiting cleanup, addressed by their recorded
    /// identity; every row is one whose deletion failed earlier.
    fn load_staging_cleanups(&self) -> Result<Vec<(TransferId, StagingFile)>, StorageError> {
        Ok(Vec::new())
    }
    /// LC-35: `save_upload` for a removed upload that still owns a server task
    /// and placeholder. Row and marker are one transaction: the row loses the
    /// remote ids only when the marker has them.
    fn save_removed_upload(
        &self,
        _record: &UploadTaskRecord,
        _previous: TransferState,
        _attempt: u64,
        _cleanup: &UploadRemoteCleanup,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// LC-35: the delete of the server task is about to be sent.
    fn mark_upload_cleanup_task_sent(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// LC-35: the retry of one start got no answer; the cleanup stays open.
    fn bump_unanswered_upload_cleanup(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// LC-35: the cleanup is done, refused or given up.
    fn clear_upload_remote_cleanup(&self, _id: &TransferId) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// LC-35: open upload cleanups for an account, retried once per session.
    fn load_upload_remote_cleanups(
        &self,
        _account: &str,
    ) -> Result<Vec<UploadRemoteCleanup>, StorageError> {
        Ok(Vec::new())
    }
    fn set_removal_intent(&self, id: &TransferId) -> Result<(), StorageError>;
    fn clear_intent(&self, id: &TransferId) -> Result<(), StorageError>;

    // ---- LUP L1 folder jobs ----
    fn load_upload_folder_jobs(
        &self,
        _account: &str,
    ) -> Result<Vec<mypikpak_domain::transfers::UploadFolderJobRecord>, StorageError> {
        Ok(Vec::new())
    }
    /// Open (non-failed, non-removed) job tasks for restart, each with its job
    /// id. Failed job rows stay in the store and never re-enter the engine
    /// (LUP-B15).
    fn load_upload_folder_job_tasks(
        &self,
        _account: &str,
    ) -> Result<Vec<(String, UploadTaskRecord)>, StorageError> {
        Ok(Vec::new())
    }
    fn count_loose_uploads_in_drop(
        &self,
        account: &str,
        request: &str,
    ) -> Result<u64, StorageError> {
        let admission = self.replay_upload(account, request)?;
        Ok(admission
            .items
            .iter()
            .filter(|item| item.upload_id.is_some())
            .count() as u64)
    }

    fn load_upload_folder_failure_counts(
        &self,
        account: &str,
    ) -> Result<std::collections::HashMap<String, u64>, StorageError> {
        self.load_upload_folder_jobs(account)?
            .into_iter()
            .map(|job| {
                let count = self.count_upload_folder_failures(account, &job.job_id)?;
                Ok((job.job_id, count))
            })
            .collect()
    }

    // reuse-ignore: default batch port for non-SQL stores; SQL uses one transaction across all folder tasks
    fn reset_upload_folder_tasks(
        &self,
        account: &str,
    ) -> Result<Vec<(String, UploadTaskRecord)>, StorageError> {
        let jobs: std::collections::HashMap<_, _> = self
            .load_upload_folder_jobs(account)?
            .into_iter()
            .map(|job| (job.job_id, job.state.feedable()))
            .collect();
        let mut tasks = self.load_upload_folder_job_tasks(account)?;
        for (job, record) in &mut tasks {
            let previous = record.state;
            if matches!(
                previous,
                TransferState::Running | TransferState::Pausing | TransferState::Paused
            ) {
                record.needs_reprobe = true;
                record.state = if jobs.get(job) == Some(&true) {
                    TransferState::Queued
                } else {
                    TransferState::Paused
                };
                record.error = (record.state == TransferState::Paused).then(|| "restarted".into());
                self.save_upload(record, previous, record.attempt)?;
            }
        }
        Ok(tasks)
    }

    fn load_upload_folder_failed_tasks(
        &self,
        _account: &str,
        _job_id: &str,
    ) -> Result<Vec<UploadTaskRecord>, StorageError> {
        Ok(Vec::new())
    }
    /// One transaction: the request header, the job rows and any normal
    /// (non-job) tasks of the same drop. A job whose source root and target
    /// match a live job is not inserted again (LUP-B19); it comes back in
    /// `existing`.
    fn insert_upload_folder_jobs(
        &self,
        _header: &TransferRequestRecord,
        _jobs: &[mypikpak_domain::transfers::UploadFolderJobRecord],
        _result: &UploadAdmission,
        _tasks: &[UploadTaskRecord],
    ) -> Result<FolderAdmission, StorageError> {
        Err(StorageError::Failed)
    }
    fn replay_upload_folder_jobs(
        &self,
        _account: &str,
        _request: &str,
    ) -> Result<Vec<mypikpak_domain::transfers::UploadFolderJobRecord>, StorageError> {
        Ok(Vec::new())
    }
    /// LUP-B11: the tasks of one portion, their ledger rows and the job cursor
    /// in ONE transaction; skipped files (LUP-B14) advance the same cursor.
    // reuse-ignore: the store port for one portion; handle_portion_ready is the engine step that calls it
    fn write_upload_folder_portion(
        &self,
        _account: &str,
        _job_id: &str,
        _cursor: Option<&str>,
        _skipped_files: u64,
        _skipped_bytes: u64,
        _tasks: &[UploadTaskRecord],
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// LUP-B12: ONE call, ONE transaction: counts up, task row, ledger row and
    /// multipart checkpoint of the finished file deleted.
    fn complete_upload_folder_file(
        &self,
        _account: &str,
        _job_id: &str,
        _id: &TransferId,
        _bytes: u64,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// A cancelled job file leaves no row; its server-side cleanup marker (if
    /// any) is written in the same transaction (TRF-U01 / LUP-B16).
    fn remove_upload_folder_file(
        &self,
        _record: &UploadTaskRecord,
        _previous: TransferState,
        _attempt: u64,
        _cleanup: Option<&UploadRemoteCleanup>,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn remove_upload_folder_waiting(
        &self,
        files: &[FolderFileRemoval],
    ) -> Result<(), StorageError> {
        for file in files {
            self.remove_upload_folder_file(
                &file.record,
                file.previous,
                file.record.attempt,
                file.cleanup.as_ref(),
            )?;
        }
        Ok(())
    }
    /// LUP-B16/F8: only the state columns of one job.
    fn set_upload_folder_job_state(
        &self,
        _account: &str,
        _job_id: &str,
        _state: mypikpak_domain::transfers::UploadFolderJobState,
        _reason: Option<&str>,
        _completed_at: Option<u64>,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// LUP-B1A/F11b: the job and every task row of it point at the new target.
    fn set_upload_folder_job_target(
        &self,
        _account: &str,
        _job_id: &str,
        _target: Option<&EntryId>,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// The background count finished (LUP-B10): totals set, `counting` becomes
    /// `running` unless the job was paused or stopped meanwhile.
    fn record_upload_folder_scan(
        &self,
        _account: &str,
        _job_id: &str,
        _files_total: u64,
        _bytes_total: u64,
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// LUP-B15: the failed-file number comes from the rows, never a counter.
    fn count_upload_folder_failures(
        &self,
        _account: &str,
        _job_id: &str,
    ) -> Result<u64, StorageError> {
        Ok(0)
    }
    fn read_upload_folder_failures(
        &self,
        _account: &str,
        _job_id: &str,
        _cursor: Option<&str>,
        _limit: u32,
    ) -> Result<Vec<UploadFolderFailure>, StorageError> {
        Ok(Vec::new())
    }
    fn load_upload_folder_pending(
        &self,
        _account: &str,
        _job: &str,
        _limit: usize,
    ) -> Result<Vec<String>, StorageError> {
        Err(StorageError::Failed)
    }
    fn admit_upload_folder_pending(
        &self,
        _account: &str,
        _job: &str,
        _paths: &[String],
        _tasks: &[UploadTaskRecord],
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn mark_upload_folder_resend(
        &self,
        _account: &str,
        _job: &str,
        _paths: &[String],
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    fn mark_upload_folder_retry(&self, _account: &str, _job: &str) -> Result<bool, StorageError> {
        Err(StorageError::Failed)
    }
    fn finish_upload_folder_comparison(
        &self,
        _job: &mypikpak_domain::transfers::UploadFolderJobRecord,
        _missing: &[(String, String)],
    ) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
    /// Delete the job and every row that belongs to it (tasks, ledger rows,
    /// multipart checkpoints). Running files are settled by the engine first.
    fn remove_upload_folder_job(&self, _account: &str, _job_id: &str) -> Result<(), StorageError> {
        Err(StorageError::Failed)
    }
}

#[derive(Clone)]
pub struct FolderFileRemoval {
    pub record: UploadTaskRecord,
    pub previous: TransferState,
    pub cleanup: Option<UploadRemoteCleanup>,
}

/// LUP-B19: the jobs a folder admission inserted, plus the live jobs it
/// refused to duplicate.
#[derive(Clone, Debug)]
pub struct FolderAdmission {
    pub outcome: InsertOutcome,
    pub inserted: Vec<mypikpak_domain::transfers::UploadFolderJobRecord>,
    pub existing: Vec<mypikpak_domain::transfers::UploadFolderJobRecord>,
}

/// One page row of `transfer_upload_folder_failures` (wire contract §9).
/// `item_key` is the page cursor and never goes on the wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadFolderFailure {
    pub task_id: TransferId,
    pub relative_path: String,
    pub reason: Option<String>,
    pub item_key: String,
}

pub use super::upload::{
    FolderCount, FolderDirEntry, FolderJobSource, FolderPortion, FolderPortionFile, ListingStamp,
    MultipartDonePart, MultipartSessionInfo, ResolvedUpload, SourceGrants, UploadCheckpoint,
    UploadMultipartCheckpoint, UploadPart, UploadPlan, UploadRemote, UploadRemoteRef, UploadResult,
    UploadTarget, UploadTargetListing, UploadWrite,
};

#[derive(Clone, Debug)]
pub struct PreparedCommit {
    pub source_path: PrivatePath,
    pub source_identity: Option<FileIdentity>,
    pub cross_volume: bool,
}

#[derive(Clone, Debug)]
pub enum CommitOutcome {
    Committed(FinalFile),
    NameTaken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteOutcome {
    Deleted,
    Missing,
    IdentityMismatch,
}

impl DeleteOutcome {
    /// TRF-D02: nothing this task owned is left on disk.
    pub fn is_gone(self) -> bool {
        matches!(self, Self::Deleted | Self::Missing)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealOutcome {
    Revealed,
    MissingOrReplaced,
}

#[derive(Clone, Debug)]
pub enum CandidateState {
    Missing,
    Present {
        path: PrivatePath,
        identity: Option<FileIdentity>,
    },
}

pub trait StagingWriter: Send {
    fn append<'a>(&'a mut self, bytes: &'a [u8]) -> TransferFuture<'a, ()>;
    fn sync_data<'a>(&'a mut self) -> TransferFuture<'a, Option<FileIdentity>>;
    fn close(self: Box<Self>) -> TransferFuture<'static, ()>;
}

pub trait SegmentedWriter: Send + Sync {
    fn write_at<'a>(&'a self, offset: u64, bytes: &'a [u8]) -> TransferFuture<'a, ()>;
    fn sync_data<'a>(&'a self) -> TransferFuture<'a, Option<FileIdentity>>;
    fn close(self: Arc<Self>) -> TransferFuture<'static, ()>;
}

pub trait TransferFileSystem: Send + Sync {
    fn create_staging<'a>(
        &'a self,
        id: &'a TransferId,
        owner: &'a str,
    ) -> TransferFuture<'a, StagingFile>;
    fn staging_size<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, Option<u64>>;
    fn file_identity<'a>(
        &'a self,
        path: &'a PrivatePath,
    ) -> TransferFuture<'a, Option<FileIdentity>>;
    fn open_append<'a>(
        &'a self,
        path: &'a PrivatePath,
        offset: u64,
    ) -> TransferFuture<'a, Box<dyn StagingWriter>>;
    fn open_segmented<'a>(
        &'a self,
        _path: &'a PrivatePath,
        _total_size: u64,
    ) -> TransferFuture<'a, Arc<dyn SegmentedWriter>> {
        Box::pin(async { Err(DomainError::FileFailed) })
    }
    fn prepare_commit<'a>(
        &'a self,
        staging: &'a StagingFile,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
        owner: &'a str,
    ) -> TransferFuture<'a, PreparedCommit>;
    fn finalize_commit<'a>(
        &'a self,
        prepared: &'a PreparedCommit,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
        candidate: &'a str,
    ) -> TransferFuture<'a, CommitOutcome>;
    fn discard_prepared<'a>(&'a self, prepared: &'a PreparedCommit) -> TransferFuture<'a, ()>;
    fn discard_orphan_prepared<'a>(
        &'a self,
        destination: &'a PrivatePath,
        id: &'a TransferId,
        owner: &'a str,
    ) -> TransferFuture<'a, ()>;
    /// Delete the staging file this task owns. `Ok(Deleted)` and `Ok(Missing)`
    /// mean nothing of ours is left; `Ok(IdentityMismatch)` never deletes a file
    /// whose identity differs and `Err` is a retryable failure (TRF-D02).
    fn delete_owned_staging<'a>(
        &'a self,
        staging: &'a StagingFile,
    ) -> TransferFuture<'a, DeleteOutcome>;
    fn delete_completed<'a>(&'a self, file: &'a FinalFile) -> TransferFuture<'a, DeleteOutcome>;
    fn create_directory<'a>(
        &'a self,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
    ) -> TransferFuture<'a, ()>;
    fn inspect_candidate<'a>(
        &'a self,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
        candidate: &'a str,
    ) -> TransferFuture<'a, CandidateState>;
    fn reveal<'a>(&'a self, file: &'a FinalFile) -> TransferFuture<'a, RevealOutcome>;
}

pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
    /// Timestamp for persisted records and the user-facing completion time.
    fn unix_ms(&self) -> u64 {
        self.now_ms()
    }
    /// Dropping the returned future cancels the wait.
    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> TransferFuture<'a, ()>;
}

pub use crate::limits::UPLOAD_JOB_TASK_CAP;
