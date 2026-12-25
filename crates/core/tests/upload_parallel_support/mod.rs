#![allow(dead_code)]

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use bytes::Bytes;
use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::DriveService,
    session::LOGIN_OPERATION,
    transfers::{
        ENQUEUE_OPERATION, TransferService, UPLOAD_ENQUEUE_OPERATION, UPLOAD_RESULT_OPERATION,
        UploadAssembly, UploadCompletionSlot,
        ports::{
            MultipartDonePart, MultipartSessionInfo, ResolvedUpload, SourceGrants, StorageError,
            TransferFuture, TransferStore, UploadMultipartCheckpoint, UploadPart, UploadPlan,
            UploadRemote, UploadRemoteCleanup, UploadResult, UploadWrite,
        },
    },
};
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    session::AccountScope,
    transfers::{
        OperationId, PrivatePath, SourceFingerprint, SourceGrantId, TransferId, TransferState,
        UploadCandidate, UploadCandidateKind, UploadReceipt, UploadTaskRecord,
    },
};
use tokio::sync::{Notify, mpsc};

use super::upload_common::{Fixture, UploadStore};

pub struct SizedSource(pub u64);

impl SourceGrants for SizedSource {
    fn resolve(
        &self,
        _: &str,
        grant: &SourceGrantId,
    ) -> Result<(UploadCandidate, Vec<ResolvedUpload>, u32), DomainError> {
        let size = self.0;
        let name = format!("{}.bin", grant.0);
        Ok((
            UploadCandidate {
                source_grant_id: grant.clone(),
                display_name: name.clone(),
                relative_dir: String::new(),
                kind: UploadCandidateKind::File,
                file_count: 1,
                total_bytes: size,
            },
            vec![ResolvedUpload {
                path: PrivatePath(format!("/src/{name}")),
                fingerprint: SourceFingerprint {
                    size_bytes: size,
                    modified_at_unix_ms: 1,
                    identity: Some("id-1".into()),
                    content_hash: None,
                },
                name,
                relative_dir: String::new(),
            }],
            0,
        ))
    }
    fn consume(&self, _: &str, _: &[SourceGrantId]) {}
    fn fingerprint<'a>(&'a self, _: &'a PrivatePath) -> TransferFuture<'a, SourceFingerprint> {
        let size = self.0;
        Box::pin(async move {
            Ok(SourceFingerprint {
                size_bytes: size,
                modified_at_unix_ms: 1,
                identity: Some("id-1".into()),
                content_hash: None,
            })
        })
    }
    fn hash<'a>(&'a self, _: &'a PrivatePath) -> TransferFuture<'a, String> {
        Box::pin(async { Ok("0123456789ABCDEF0123456789ABCDEF01234567".into()) })
    }
    fn read<'a>(
        &'a self,
        _: &'a PrivatePath,
        _offset: u64,
        len: usize,
    ) -> TransferFuture<'a, Vec<u8>> {
        Box::pin(async move { Ok(vec![0_u8; len]) })
    }
}

#[derive(Default)]
pub struct CheckpointMemStore {
    inner: UploadStore,
    checkpoints: Mutex<HashMap<TransferId, UploadMultipartCheckpoint>>,
    save_delay_ms: AtomicU64,
}

impl CheckpointMemStore {
    /// Slows every `save_upload` commit, modelling a slow writer thread.
    pub fn delay_saves(&self, delay: Duration) {
        self.save_delay_ms.store(
            u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    fn wait_save_delay(&self) {
        let delay_ms = self
            .save_delay_ms
            .load(std::sync::atomic::Ordering::Relaxed);
        if delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(delay_ms));
        }
    }

    pub fn fail_cleanup_loads(&self, fail: bool) {
        self.inner.fail_cleanup_loads(fail);
    }

    pub fn fail_cleanup_marks(&self, fail: bool) {
        self.inner.fail_cleanup_marks(fail);
    }

    pub fn fail_upload_saves(&self, fail: bool) {
        self.inner.fail_upload_saves(fail);
    }
}

impl TransferStore for CheckpointMemStore {
    fn load_segments(
        &self,
        id: &TransferId,
    ) -> Result<Vec<mypikpak_core::transfers::ports::SegmentCheckpoint>, StorageError> {
        self.inner.load_segments(id)
    }
    fn save_segments(
        &self,
        id: &TransferId,
        segments: &[mypikpak_core::transfers::ports::SegmentCheckpoint],
    ) -> Result<(), StorageError> {
        self.inner.save_segments(id, segments)
    }
    fn checkpoint_segment(
        &self,
        id: &TransferId,
        segment_index: u32,
        downloaded_bytes: u64,
        total_transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        self.inner
            .checkpoint_segment(id, segment_index, downloaded_bytes, total_transferred_bytes)
    }
    fn clear_segments(&self, id: &TransferId) -> Result<(), StorageError> {
        self.inner.clear_segments(id)
    }
    fn load_account(
        &self,
        account: &str,
    ) -> Result<Vec<mypikpak_domain::transfers::TransferTask>, StorageError> {
        self.inner.load_account(account)
    }
    fn save_task_state(
        &self,
        id: &TransferId,
        state: TransferState,
        error: Option<&str>,
        bytes: Option<u64>,
    ) -> Result<(), StorageError> {
        self.inner.save_task_state(id, state, error, bytes)
    }
    fn save_task_states(
        &self,
        rows: &[(TransferId, TransferState, Option<&str>, Option<u64>)],
    ) -> Result<(), StorageError> {
        self.inner.save_task_states(rows)
    }
    fn checkpoint_progress(&self, id: &TransferId, bytes: u64) -> Result<(), StorageError> {
        self.inner.checkpoint_progress(id, bytes)
    }
    fn record_staging(
        &self,
        id: &TransferId,
        file: &mypikpak_domain::transfers::StagingFile,
    ) -> Result<(), StorageError> {
        self.inner.record_staging(id, file)
    }
    fn record_commit_intent(
        &self,
        id: &TransferId,
        intent: &mypikpak_domain::transfers::CommitIntent,
    ) -> Result<(), StorageError> {
        self.inner.record_commit_intent(id, intent)
    }
    fn mark_completed(
        &self,
        id: &TransferId,
        file: &mypikpak_domain::transfers::FinalFile,
    ) -> Result<(), StorageError> {
        self.inner.mark_completed(id, file)
    }
    fn clear_staging(&self, id: &TransferId) -> Result<(), StorageError> {
        self.inner.clear_staging(id)
    }
    fn clear_commit(&self, id: &TransferId) -> Result<(), StorageError> {
        self.inner.clear_commit(id)
    }
    fn reset_progress(&self, id: &TransferId) -> Result<(), StorageError> {
        self.inner.reset_progress(id)
    }
    fn set_source_metadata(
        &self,
        id: &TransferId,
        identity: &str,
        bytes: u64,
    ) -> Result<(), StorageError> {
        self.inner.set_source_metadata(id, identity, bytes)
    }
    fn mark_removed(&self, id: &TransferId) -> Result<(), StorageError> {
        self.inner.mark_removed(id)
    }
    fn set_removal_intent(&self, id: &TransferId) -> Result<(), StorageError> {
        self.inner.set_removal_intent(id)
    }
    fn clear_intent(&self, id: &TransferId) -> Result<(), StorageError> {
        self.inner.clear_intent(id)
    }
    fn find_request(
        &self,
        account: &str,
        request: &str,
    ) -> Result<Option<mypikpak_domain::transfers::TransferRequestRecord>, StorageError> {
        self.inner.find_request(account, request)
    }
    fn insert_request_and_tasks(
        &self,
        header: &mypikpak_domain::transfers::TransferRequestRecord,
        tasks: &[mypikpak_domain::transfers::TransferTask],
    ) -> Result<mypikpak_core::transfers::ports::InsertOutcome, StorageError> {
        self.inner.insert_request_and_tasks(header, tasks)
    }
    fn load_uploads(&self, account: &str) -> Result<Vec<UploadTaskRecord>, StorageError> {
        self.inner.load_uploads(account)
    }
    fn replay_upload(
        &self,
        account: &str,
        request: &str,
    ) -> Result<mypikpak_domain::transfers::UploadAdmission, StorageError> {
        self.inner.replay_upload(account, request)
    }
    fn admit_upload(
        &self,
        header: &mypikpak_domain::transfers::TransferRequestRecord,
        result: &mypikpak_domain::transfers::UploadAdmission,
        tasks: &[UploadTaskRecord],
    ) -> Result<mypikpak_core::transfers::ports::InsertOutcome, StorageError> {
        self.inner.admit_upload(header, result, tasks)
    }
    fn save_upload(
        &self,
        record: &UploadTaskRecord,
        previous: TransferState,
        attempt: u64,
    ) -> Result<(), StorageError> {
        self.wait_save_delay();
        self.inner.save_upload(record, previous, attempt)
    }
    fn save_removed_upload(
        &self,
        record: &UploadTaskRecord,
        previous: TransferState,
        attempt: u64,
        cleanup: &UploadRemoteCleanup,
    ) -> Result<(), StorageError> {
        self.wait_save_delay();
        self.inner
            .save_removed_upload(record, previous, attempt, cleanup)
    }
    fn load_upload_multipart_checkpoint(
        &self,
        id: &TransferId,
    ) -> Result<Option<UploadMultipartCheckpoint>, StorageError> {
        Ok(self.checkpoints.lock().unwrap().get(id).cloned())
    }
    fn save_upload_multipart_session(
        &self,
        id: &TransferId,
        upload_id: &str,
        remote_file_id: &str,
        part_bytes: usize,
    ) -> Result<(), StorageError> {
        self.checkpoints.lock().unwrap().insert(
            id.clone(),
            UploadMultipartCheckpoint {
                transfer_id: id.clone(),
                upload_id: upload_id.to_owned(),
                remote_file_id: remote_file_id.to_owned(),
                part_bytes,
                done_parts: Vec::new(),
            },
        );
        Ok(())
    }
    fn record_upload_multipart_part(
        &self,
        id: &TransferId,
        part_number: u32,
        etag: &str,
        _total_transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        let mut map = self.checkpoints.lock().unwrap();
        if let Some(cp) = map.get_mut(id)
            && !cp.done_parts.iter().any(|p| p.part_number == part_number)
        {
            cp.done_parts.push(MultipartDonePart {
                part_number,
                etag: etag.to_owned(),
            });
            cp.done_parts.sort_by_key(|p| p.part_number);
        }
        Ok(())
    }
    fn clear_upload_multipart_checkpoint(&self, id: &TransferId) -> Result<(), StorageError> {
        self.checkpoints.lock().unwrap().remove(id);
        Ok(())
    }
    fn mark_upload_cleanup_task_sent(&self, id: &TransferId) -> Result<(), StorageError> {
        self.inner.mark_upload_cleanup_task_sent(id)
    }
    fn bump_unanswered_upload_cleanup(&self, id: &TransferId) -> Result<(), StorageError> {
        self.inner.bump_unanswered_upload_cleanup(id)
    }
    fn clear_upload_remote_cleanup(&self, id: &TransferId) -> Result<(), StorageError> {
        self.inner.clear_upload_remote_cleanup(id)
    }
    fn load_upload_remote_cleanups(
        &self,
        account: &str,
    ) -> Result<Vec<UploadRemoteCleanup>, StorageError> {
        self.inner.load_upload_remote_cleanups(account)
    }
}

pub struct ParallelFakeRemote {
    part_bytes: usize,
    pub in_flight: AtomicUsize,
    pub max_in_flight: AtomicUsize,
    pub in_flight_bytes: AtomicUsize,
    pub max_in_flight_bytes: AtomicUsize,
    pub init_calls: AtomicUsize,
    pub abort_calls: AtomicUsize,
    pub resumed_calls: AtomicUsize,
    pub uploaded_parts: Mutex<Vec<u32>>,
    pub fail_part_two_remaining: AtomicUsize,
    pub reject_first_complete: AtomicBool,
    pub hold_parts: Option<(mpsc::UnboundedSender<u32>, Arc<Notify>)>,
}

impl ParallelFakeRemote {
    pub fn new(part_bytes: usize) -> Self {
        Self {
            part_bytes,
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
            in_flight_bytes: AtomicUsize::new(0),
            max_in_flight_bytes: AtomicUsize::new(0),
            init_calls: AtomicUsize::new(0),
            abort_calls: AtomicUsize::new(0),
            resumed_calls: AtomicUsize::new(0),
            uploaded_parts: Mutex::new(Vec::new()),
            fail_part_two_remaining: AtomicUsize::new(0),
            reject_first_complete: AtomicBool::new(false),
            hold_parts: None,
        }
    }
}

impl UploadRemote for ParallelFakeRemote {
    /// LUP-B22: these tests start with an open gate, as after a first file.
    fn bind_pace(&self, pace: std::sync::Arc<mypikpak_core::transfers::UploadPace>) {
        let earlier = mypikpak_domain::transfers::OperationId("earlier".into());
        if pace.admit(&earlier) {
            pace.report(&earlier, mypikpak_core::transfers::UploadAnswer::Stored);
            pace.end(&earlier, true);
        }
    }

    fn find_landed_upload<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, Option<UploadReceipt>> {
        Box::pin(async move {
            let _ = write;
            Ok(None)
        })
    }

    fn probe_instant<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadPlan> {
        Box::pin(async move {
            Ok(UploadPlan::Parts {
                part_bytes: self.part_bytes,
            })
        })
    }

    fn commit_instant<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async { Err(DomainError::InvalidInput) })
    }

    fn upload_whole<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a UploadWrite<'a>,
        _: Vec<u8>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async { Err(DomainError::InvalidInput) })
    }

    fn upload_part<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a UploadWrite<'a>,
        _: UploadPart<'a>,
    ) -> TransferFuture<'a, (String, u64, Option<UploadReceipt>)> {
        Box::pin(async { Err(DomainError::InvalidInput) })
    }

    fn get_upload_result<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a OperationId,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async { Ok(UploadResult::Unknown) })
    }

    fn supports_parallel_parts(&self) -> bool {
        true
    }

    fn resume_multipart<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a UploadWrite<'a>,
        cp: &'a UploadMultipartCheckpoint,
    ) -> TransferFuture<'a, UploadPlan> {
        Box::pin(async move {
            self.resumed_calls.fetch_add(1, SeqCst);
            Ok(UploadPlan::Parts {
                part_bytes: cp.part_bytes,
            })
        })
    }

    fn init_multipart<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, MultipartSessionInfo> {
        Box::pin(async move {
            let n = self.init_calls.fetch_add(1, SeqCst) + 1;
            Ok(MultipartSessionInfo {
                session: format!("sess-{n}"),
                upload_id: format!("uid-{n}"),
                remote_file_id: format!("rf-{}", write.operation.0),
            })
        })
    }

    fn put_multipart_part<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a UploadWrite<'a>,
        _: &'a str,
        part_number: u32,
        bytes: Bytes,
    ) -> TransferFuture<'a, MultipartDonePart> {
        Box::pin(async move {
            let cur = self.in_flight.fetch_add(1, SeqCst) + 1;
            self.max_in_flight.fetch_max(cur, SeqCst);
            let cur_b = self.in_flight_bytes.fetch_add(bytes.len(), SeqCst) + bytes.len();
            self.max_in_flight_bytes.fetch_max(cur_b, SeqCst);

            if let Some((tx, notify)) = &self.hold_parts {
                let _ = tx.send(part_number);
                notify.notified().await;
            } else {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }

            self.in_flight.fetch_sub(1, SeqCst);
            self.in_flight_bytes.fetch_sub(bytes.len(), SeqCst);

            if part_number == 2
                && self
                    .fail_part_two_remaining
                    .try_update(SeqCst, SeqCst, |v| v.checked_sub(1))
                    .is_ok()
            {
                return Err(DomainError::NetworkFailed);
            }
            self.uploaded_parts.lock().unwrap().push(part_number);
            Ok(MultipartDonePart {
                part_number,
                etag: format!("\"etag-{part_number}\""),
            })
        })
    }

    fn complete_multipart<'a>(
        &'a self,
        _: &'a AccountScope,
        write: &'a UploadWrite<'a>,
        _: &'a str,
        parts: &'a [MultipartDonePart],
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            if self.reject_first_complete.swap(false, SeqCst) {
                return Err(DomainError::CheckpointRejected);
            }
            let nums: Vec<u32> = parts.iter().map(|p| p.part_number).collect();
            let mut sorted = nums.clone();
            sorted.sort_unstable();
            assert_eq!(nums, sorted, "parts must arrive in ascending order");
            Ok(UploadReceipt {
                remote_entry_id: EntryId(write.operation.0.clone()),
                final_name: write.target.name.clone(),
            })
        })
    }

    fn abort_multipart<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a UploadWrite<'a>,
        _: &'a str,
    ) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            self.abort_calls.fetch_add(1, SeqCst);
            Ok(())
        })
    }
}

pub async fn make_service(
    store: Arc<dyn TransferStore>,
    remote: Arc<dyn UploadRemote>,
    file_size: u64,
) -> (Fixture, String, Arc<TransferService>) {
    let fixture = Fixture::new();
    let sid = fixture.login("synthetic-a").await;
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
    let service = TransferService::with_uploads(
        capability,
        fixture.session.clone(),
        Some(fixture.remote.clone()),
        Some(store),
        Arc::new(fixture.fs.clone()),
        fixture.clock.clone(),
        0,
        Some(UploadAssembly {
            source: Arc::new(SizedSource(file_size)),
            remote,
            drive,
            completion: Arc::new(UploadCompletionSlot::new()),
            cloud: None,
            trash: None,
        }),
        None,
    );
    (fixture, sid, service)
}
