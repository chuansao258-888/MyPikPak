use mypikpak_domain::{error::DomainError, session::AccountScope, transfers::UploadReceipt};
use tokio::sync::oneshot;

use super::pace::UploadAnswer;
use super::ports::{
    UPLOAD_RESULT_OPERATION, UploadPlan, UploadRemoteRef, UploadResult, UploadWrite,
};
use super::runner::{UploadWorker, validate_receipt};
use crate::transfers::engine::core::WorkerReport;

impl UploadWorker {
    /// TRF-U01: sends an acked worker report; the engine's answer is the
    /// durability proof, so a lost ack stops the worker before it touches
    /// the network.
    async fn persist(
        &mut self,
        report: WorkerReport,
        ack: oneshot::Receiver<bool>,
    ) -> Result<(), DomainError> {
        let reports = self.reports.clone();
        reports.send(report).map_err(|_| DomainError::Cancelled)?;
        let accepted = ack.await.map_err(|_| DomainError::Cancelled)?;
        self.check_stop()?;
        if !accepted {
            return Err(DomainError::StorageFailed);
        }
        Ok(())
    }

    fn intent_report(&self, reply: oneshot::Sender<bool>) -> WorkerReport {
        WorkerReport::UploadCreateIntent {
            id: self.record.transfer_id.clone(),
            attempt: self.record.attempt,
            reply,
        }
    }

    fn refs_report(&self, remote: UploadRemoteRef, reply: oneshot::Sender<bool>) -> WorkerReport {
        WorkerReport::UploadRemoteRefs {
            id: self.record.transfer_id.clone(),
            attempt: self.record.attempt,
            remote: Box::new(remote),
            reply,
        }
    }

    /// TRF-U01: the create write is only allowed once `create_issued` is
    /// durable; the references it produced are persisted as soon as it lands.
    /// A live in-memory session answers the probe without a write (PV-21).
    pub(super) async fn probe_create(
        &mut self,
        account: &AccountScope,
        write: &UploadWrite<'_>,
    ) -> Result<UploadPlan, DomainError> {
        let remote = self.assembly.remote.clone();
        if remote.has_live_session(account, &self.record.operation) {
            return self
                .fence
                .call(
                    "transfer.upload.probe",
                    remote.probe_instant(account, write),
                )
                .await;
        }
        // LUP-B20: no intent for a create that would get no pass.
        self.pace.check(&self.record.operation)?;
        let (reply, ack) = oneshot::channel();
        let intent = self.intent_report(reply);
        self.persist(intent, ack).await?;
        let plan = self
            .fence
            .call(
                "transfer.upload.probe",
                remote.probe_instant(account, write),
            )
            .await?;
        self.store_remote_refs(account).await?;
        Ok(plan)
    }

    /// TRF-U01: persists the references of the create that just landed, also
    /// the one of a resume: a later removal has to find its server task.
    pub(super) async fn store_remote_refs(
        &mut self,
        account: &AccountScope,
    ) -> Result<(), DomainError> {
        let remote = self.assembly.remote.clone();
        let reference = remote
            .upload_remote_ref(account, &self.record.operation)
            .await?;
        self.fence.check()?;
        if let Some(reference) = reference {
            let (reply, ack) = oneshot::channel();
            let refs = self.refs_report(reference, reply);
            self.persist(refs, ack).await?;
        }
        Ok(())
    }

    /// TRF-U02 steps 2 to 5: resolve the previous attempt before any new
    /// create. `Ok(Some(receipt))` completes the task, `Ok(None)` allows a
    /// fresh probe. A create without references needs a read of its target.
    pub(super) async fn resolve_previous_attempt(
        &mut self,
        account: &AccountScope,
        write: &UploadWrite<'_>,
    ) -> Result<Option<UploadReceipt>, DomainError> {
        if !self.record.create_issued {
            return Ok(None);
        }
        if let Some(receipt) = self.record.receipt.clone() {
            return validate_receipt(receipt).map(Some);
        }
        let remote = self.assembly.remote.clone();
        if self.record.remote_file_id.is_none() && self.record.remote_task_id.is_none() {
            return self
                .fence
                .call(
                    UPLOAD_RESULT_OPERATION,
                    remote.find_landed_upload(account, write),
                )
                .await
                .inspect_err(|error| self.note_read(*error))?
                .map(validate_receipt)
                .transpose();
        }
        let reference = UploadRemoteRef {
            remote_file_id: self.record.remote_file_id.clone(),
            task_id: self.record.remote_task_id.clone(),
            receipt: None,
        };
        let outcome = self
            .fence
            .call(
                UPLOAD_RESULT_OPERATION,
                remote.get_upload_result_by_ref(account, &self.record.operation, &reference),
            )
            .await
            .inspect_err(|error| self.note_read(*error))?;
        match outcome {
            UploadResult::Confirmed(receipt) => validate_receipt(receipt).map(Some),
            UploadResult::Absent => Ok(None),
            UploadResult::Unknown | UploadResult::Failed { .. } => Err(DomainError::OutcomeUnknown),
        }
    }

    /// LUP-B24: a read before the first step of the upload failed; the gate
    /// counts it like a step.
    pub(super) fn note_read(&self, error: DomainError) {
        let _ = self
            .pace
            .report_read(&self.record.operation, UploadAnswer::of(error));
    }

    /// TRF-U03: hashing bytes are a view projection, never upload bytes.
    pub(super) fn hash_report(&self, bytes: Option<u64>) -> WorkerReport {
        WorkerReport::HashProgress {
            id: self.record.transfer_id.clone(),
            attempt: self.record.attempt,
            bytes,
        }
    }
}
