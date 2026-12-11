use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use mypikpak_domain::{
    error::DomainError,
    session::AccountScope,
    transfers::{UploadReceipt, UploadTaskRecord},
};
use tokio::sync::{Semaphore, mpsc, oneshot};

use super::admission::target_label;
use super::ports::{
    UPLOAD_RESULT_OPERATION, UploadAssembly, UploadCheckpoint, UploadMultipartCheckpoint,
    UploadPart, UploadPlan, UploadResult, UploadTarget, UploadWrite,
};
use crate::{
    capability::CapabilityService,
    session::SessionService,
    transfers::{
        engine::core::WorkerReport,
        ports::TransferFuture,
        rate::RateLimiter,
        state::{
            OSS_PART_MAX_BYTES, UPLOAD_RETRY_BACKOFF_MS, sanitize_segment, transient_upload_error,
            valid_key,
        },
    },
};

pub(in crate::transfers) enum WorkerOutcome {
    Completed(UploadReceipt),
    Stopped,
    Failed(DomainError),
    SourceUnavailable,
}

pub(super) struct UploadFence {
    pub(super) session: Arc<SessionService>,
    pub(super) capability: Arc<CapabilityService>,
    pub(super) expected: String,
    pub(super) epoch: u64,
}

impl UploadFence {
    pub(super) async fn call<T>(
        &self,
        operation: &str,
        future: TransferFuture<'_, T>,
    ) -> Result<T, DomainError> {
        self.check()?;
        self.capability.require_enabled(operation)?;
        let result = future.await;
        self.check()?;
        result
    }

    pub(super) fn check(&self) -> Result<(), DomainError> {
        self.session
            .with_committed_account(&self.expected, Some(self.epoch), |_, _| Ok(()))
    }
}

pub(super) struct UploadWorker {
    pub(super) record: UploadTaskRecord,
    pub(super) assembly: UploadAssembly,
    pub(super) fence: UploadFence,
    pub(super) reports: mpsc::UnboundedSender<WorkerReport>,
    pub(super) stop: mpsc::Receiver<()>,
    pub(super) checkpoint: Option<UploadCheckpoint>,
    pub(super) multipart_checkpoint: Option<UploadMultipartCheckpoint>,
    pub(super) upload_connections: Arc<Semaphore>,
    pub(super) upload_byte_budget: Arc<Semaphore>,
    pub(super) rate: Arc<RateLimiter>,
}

impl UploadWorker {
    pub(super) async fn run(mut self) {
        let status = match self.execute().await {
            Ok(receipt) => WorkerOutcome::Completed(receipt),
            Err(DomainError::Cancelled) => WorkerOutcome::Stopped,
            Err(DomainError::SourceUnreadable) if self.record.needs_reprobe => {
                WorkerOutcome::SourceUnavailable
            }
            Err(error) => WorkerOutcome::Failed(error),
        };
        let _ = self.reports.send(WorkerReport::UploadSettled {
            id: self.record.transfer_id,
            attempt: self.record.attempt,
            status,
        });
    }

    async fn execute(&mut self) -> Result<UploadReceipt, DomainError> {
        // Clone the immutable inputs so stop/checkpoint state stays independently mutable.
        let record = self.record.clone();
        let remote = self.assembly.remote.clone();
        let source = self.assembly.source.clone();
        self.check_stop()?;
        self.verify().await?;
        target_label(
            &self.assembly.drive,
            &self.fence.expected,
            record.target.as_ref(),
        )
        .await?;
        self.check_stop()?;
        let cancel = Arc::new(AtomicBool::new(false));
        let reports = self.reports.clone();
        let id = record.transfer_id.clone();
        let attempt = record.attempt;
        let on_progress: Arc<dyn Fn(u64) + Send + Sync> = Arc::new(move |bytes| {
            let _ = reports.send(WorkerReport::HashProgress {
                id: id.clone(),
                attempt,
                bytes: Some(bytes),
            });
        });
        let mut hash_fut =
            source.hash_with_control(&record.source, Arc::clone(&cancel), on_progress);
        let hash = tokio::select! {
            res = &mut hash_fut => res?,
            _ = self.stop.recv() => {
                cancel.store(true, Ordering::Release);
                let _ = hash_fut.await;
                return Err(DomainError::Cancelled);
            }
        };
        // TRF-U03: the hashing phase is over; the row shows confirmed bytes.
        let _ = self.reports.send(self.hash_report(None));
        self.verify().await?;
        let target = UploadTarget {
            folder: record.target,
            folder_group: format!("{}\u{1f}{}", record.request_id, record.grant_id.0),
            relative_dir: record.relative_dir,
            name: record.name,
        };
        let write = UploadWrite {
            operation: &record.operation,
            target: &target,
            size: record.fingerprint.size_bytes,
            hash: &hash,
        };
        let account = &record.account;
        let plan = if let Some(checkpoint) = &self.checkpoint {
            UploadPlan::Parts {
                part_bytes: checkpoint.part_bytes,
            }
        } else if let Some(mp_cp) = &self.multipart_checkpoint
            && remote.supports_parallel_parts()
        {
            match self
                .fence
                .call(
                    "transfer.upload.probe",
                    remote.resume_multipart(account, &write, mp_cp),
                )
                .await
            {
                Ok(plan) => plan,
                Err(DomainError::CheckpointRejected) => {
                    self.multipart_checkpoint = None;
                    self.probe_create(account, &write).await?
                }
                Err(error) => return Err(error),
            }
        } else {
            if record.needs_reprobe {
                if remote.has_live_session(account, &record.operation) {
                    // PV-26: a live in-memory session still answers for the
                    // previous attempt, and its probe is not a write.
                    match self
                        .fence
                        .call(
                            UPLOAD_RESULT_OPERATION,
                            remote.get_upload_result(account, &record.operation),
                        )
                        .await?
                    {
                        UploadResult::Confirmed(receipt) => return validate_receipt(receipt),
                        UploadResult::Unknown => return Err(DomainError::OutcomeUnknown),
                        UploadResult::Failed { .. } | UploadResult::Absent => {}
                    }
                } else if let Some(receipt) = self.resolve_previous_attempt(account).await? {
                    return Ok(receipt);
                }
            }
            self.probe_create(account, &write).await?
        };
        self.check_stop()?;
        match plan {
            UploadPlan::InstantHit => self.commit_instant_receipt(account, &write).await,
            UploadPlan::Whole => self.run_whole(account, &write).await,
            UploadPlan::Parts { part_bytes } => self.run_parts(account, &write, part_bytes).await,
        }
    }

    async fn commit_instant_receipt(
        &mut self,
        account: &AccountScope,
        write: &UploadWrite<'_>,
    ) -> Result<UploadReceipt, DomainError> {
        let remote = self.assembly.remote.clone();
        self.verify().await?;
        self.check_stop()?;
        validate_receipt(
            self.fence
                .call(
                    "transfer.upload.complete",
                    remote.commit_instant(account, write),
                )
                .await?,
        )
    }

    /// TRF-U05 (a)/(g): single-PUT upload retried in-worker on transient
    /// failures (1/2/4/8 s). A re-PUT is only reached after the provider
    /// failed to confirm a landed upload via its task query; a burned (403)
    /// session gets exactly one fresh probe per run.
    async fn run_whole(
        &mut self,
        account: &AccountScope,
        write: &UploadWrite<'_>,
    ) -> Result<UploadReceipt, DomainError> {
        let remote = self.assembly.remote.clone();
        let len = usize::try_from(write.size).map_err(|_| DomainError::UploadLimitExceeded)?;
        if len > 8 * 1024 * 1024 {
            return Err(DomainError::DriveInvalidResponse);
        }
        let bytes = self.read_checked(0, len).await?;
        self.fence
            .capability
            .require_enabled("transfer.upload.put")?;
        let mut backoffs = UPLOAD_RETRY_BACKOFF_MS.iter();
        let mut reprobed = false;
        loop {
            self.acquire_rate(len as u64).await?;
            match self
                .fence
                .call(
                    "transfer.upload.complete",
                    remote.upload_whole(account, write, bytes.clone()),
                )
                .await
            {
                Ok(receipt) => return validate_receipt(receipt),
                // TRF-U06 (I-06): `drive_timeout` is transient for uploads; a
                // whole PUT that still timed out after the backoff budget is
                // reported as the retryable network failure.
                Err(error) if transient_upload_error(&error) => {
                    let Some(wait) = backoffs.next().copied() else {
                        return Err(if error == DomainError::DriveTimeout {
                            DomainError::NetworkFailed
                        } else {
                            error
                        });
                    };
                    self.check_stop()?;
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(wait)) => {}
                        _ = self.stop.recv() => return Err(DomainError::Cancelled),
                    }
                }
                Err(DomainError::CheckpointRejected) if !reprobed => {
                    reprobed = true;
                    backoffs = UPLOAD_RETRY_BACKOFF_MS.iter();
                    match self.probe_create(account, write).await? {
                        UploadPlan::Whole => continue,
                        UploadPlan::InstantHit => {
                            return self.commit_instant_receipt(account, write).await;
                        }
                        UploadPlan::Parts { part_bytes } => {
                            return self.run_parts(account, write, part_bytes).await;
                        }
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn run_parts(
        &mut self,
        account: &AccountScope,
        write: &UploadWrite<'_>,
        part_bytes: usize,
    ) -> Result<UploadReceipt, DomainError> {
        let remote = self.assembly.remote.clone();
        if part_bytes == 0 || part_bytes as u64 > OSS_PART_MAX_BYTES || write.size == 0 {
            return Err(DomainError::DriveInvalidResponse);
        }
        if remote.supports_parallel_parts() {
            return self.run_parallel_multipart(write, part_bytes).await;
        }
        let mut offset = self
            .checkpoint
            .as_ref()
            .map_or(0, |value| value.next_offset);
        while offset < write.size {
            let len = (write.size - offset).min(part_bytes as u64) as usize;
            self.acquire_rate(len as u64).await?;
            let bytes = self.read_checked(offset, len).await?;
            let end = offset + len as u64;
            if end == write.size {
                self.fence
                    .capability
                    .require_enabled("transfer.upload.complete")?;
            }
            let part_number = u32::try_from(offset / (part_bytes as u64) + 1)
                .map_err(|_| DomainError::UploadLimitExceeded)?;
            let part = UploadPart {
                offset,
                bytes: Bytes::from(bytes),
                last: end == write.size,
                session: self.checkpoint.as_ref().map(|item| item.session.as_str()),
                part_number: Some(part_number),
            };
            let (session, next_offset, receipt) = self
                .fence
                .call(
                    "transfer.upload.put",
                    remote.upload_part(account, write, part),
                )
                .await?;
            if end == write.size {
                return validate_receipt(receipt.ok_or(DomainError::OutcomeUnknown)?);
            }
            if end != next_offset || session.is_empty() || receipt.is_some() {
                return Err(DomainError::CheckpointRejected);
            }
            let checkpoint = UploadCheckpoint {
                next_offset,
                session,
                part_bytes,
            };
            let (reply, ack) = oneshot::channel();
            self.reports
                .send(WorkerReport::UploadCheckpoint {
                    id: self.record.transfer_id.clone(),
                    attempt: self.record.attempt,
                    checkpoint: checkpoint.clone(),
                    reply,
                })
                .map_err(|_| DomainError::Cancelled)?;
            if ack.await != Ok(true) {
                return Err(DomainError::Cancelled);
            }
            self.checkpoint = Some(checkpoint);
            offset = next_offset;
        }
        Err(DomainError::CheckpointRejected)
    }

    pub(super) fn check_stop(&mut self) -> Result<(), DomainError> {
        self.fence.check()?;
        if self.stop.try_recv().is_ok() {
            return Err(DomainError::Cancelled);
        }
        Ok(())
    }
}

pub(super) fn validate_receipt(receipt: UploadReceipt) -> Result<UploadReceipt, DomainError> {
    if !valid_key(&receipt.remote_entry_id.0)
        || sanitize_segment(&receipt.final_name).as_deref() != Some(receipt.final_name.as_str())
    {
        return Err(DomainError::OutcomeUnknown);
    }
    Ok(receipt)
}
