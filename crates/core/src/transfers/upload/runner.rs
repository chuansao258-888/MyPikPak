use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_domain::{
    error::DomainError,
    transfers::{UploadReceipt, UploadTaskRecord},
};
use tokio::sync::{mpsc, oneshot};

use super::admission::target_label;
use super::ports::{
    UPLOAD_RESULT_OPERATION, UploadAssembly, UploadCheckpoint, UploadPart, UploadPlan,
    UploadResult, UploadTarget, UploadWrite,
};
use crate::{
    capability::CapabilityService,
    session::SessionService,
    transfers::{
        engine::core::WorkerReport,
        ports::TransferFuture,
        state::{sanitize_segment, valid_key},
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
            let _ = reports.send(WorkerReport::Progress {
                id: id.clone(),
                attempt,
                bytes,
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
        let plan = match &self.checkpoint {
            Some(checkpoint) => UploadPlan::Parts {
                part_bytes: checkpoint.part_bytes,
            },
            None => {
                let plan = self
                    .fence
                    .call(
                        "transfer.upload.probe",
                        remote.probe_instant(account, &write),
                    )
                    .await?;
                if record.needs_reprobe {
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
                }
                plan
            }
        };
        self.check_stop()?;
        match plan {
            UploadPlan::InstantHit => {
                self.verify().await?;
                self.check_stop()?;
                validate_receipt(
                    self.fence
                        .call(
                            "transfer.upload.complete",
                            remote.commit_instant(account, &write),
                        )
                        .await?,
                )
            }
            UploadPlan::Whole => {
                let len =
                    usize::try_from(write.size).map_err(|_| DomainError::UploadLimitExceeded)?;
                if len > 8 * 1024 * 1024 {
                    return Err(DomainError::DriveInvalidResponse);
                }
                let bytes = self.read_checked(0, len).await?;
                self.fence
                    .capability
                    .require_enabled("transfer.upload.put")?;
                validate_receipt(
                    self.fence
                        .call(
                            "transfer.upload.complete",
                            remote.upload_whole(account, &write, bytes),
                        )
                        .await?,
                )
            }
            UploadPlan::Parts { part_bytes } => {
                if part_bytes == 0 || part_bytes > 8 * 1024 * 1024 || write.size == 0 {
                    return Err(DomainError::DriveInvalidResponse);
                }
                let mut offset = self
                    .checkpoint
                    .as_ref()
                    .map_or(0, |value| value.next_offset);
                while offset < write.size {
                    let len = (write.size - offset).min(part_bytes as u64) as usize;
                    let bytes = self.read_checked(offset, len).await?;
                    let end = offset + len as u64;
                    if end == write.size {
                        self.fence
                            .capability
                            .require_enabled("transfer.upload.complete")?;
                    }
                    let part = UploadPart {
                        offset,
                        bytes,
                        last: end == write.size,
                        session: self.checkpoint.as_ref().map(|item| item.session.as_str()),
                    };
                    let (session, next_offset, receipt) = self
                        .fence
                        .call(
                            "transfer.upload.put",
                            remote.upload_part(account, &write, part),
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
                            id: record.transfer_id.clone(),
                            attempt: record.attempt,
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
        }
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
