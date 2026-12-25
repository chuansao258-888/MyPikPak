use mypikpak_domain::{
    error::DomainError,
    transfers::{OperationId, TransferId, TransferState, UploadTaskRecord},
};

use super::ports::UPLOAD_RESULT_OPERATION;
use super::ports::UploadResult;
use super::runner::validate_receipt;
use crate::transfers::engine::core::Engine;
use crate::transfers::{
    engine::core::EngineCommand, state::valid_key, store_call::store_call, views::TransferUpdate,
};

impl super::super::service::facade::TransferService {
    pub async fn reconcile_upload(
        &self,
        expected: &str,
        id: TransferId,
    ) -> Result<(UploadTaskRecord, UploadResult), DomainError> {
        if !valid_key(&id.0) {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_upload(expected, UPLOAD_RESULT_OPERATION)?;
        self.store()?;
        let record = self
            .request(|reply| EngineCommand::ReconcileUpload {
                expected: expected.into(),
                id: id.clone(),
                outcome: None,
                reply,
            })
            .await?;
        if let Some(receipt) = record.receipt.clone() {
            return Ok((record, UploadResult::Confirmed(receipt)));
        }
        let remote = &self
            .upload
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?
            .remote;
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        let outcome = remote
            .get_upload_result(&record.account, &record.operation)
            .await;
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| Ok(()))?;
        let outcome = match outcome? {
            UploadResult::Absent => UploadResult::Failed { retryable: true },
            UploadResult::Confirmed(receipt) => UploadResult::Confirmed(validate_receipt(receipt)?),
            result => result,
        };
        let record = self
            .request(|reply| EngineCommand::ReconcileUpload {
                expected: expected.into(),
                id,
                outcome: Some((record.attempt, record.operation, outcome.clone())),
                reply,
            })
            .await?;
        Ok((record, outcome))
    }
}

impl Engine {
    pub(in crate::transfers) async fn reconcile_upload(
        &mut self,
        expected: &str,
        id: TransferId,
        outcome: Option<(u64, OperationId, UploadResult)>,
    ) -> Result<UploadTaskRecord, DomainError> {
        self.ensure_session(expected).await?;
        self.apply_upload_reconcile(&id, outcome).await
    }

    /// TRF-U05 (f): engine-side apply without a session round-trip; the
    /// scheduled command already carries the epoch it was armed under.
    pub(in crate::transfers) async fn apply_upload_reconcile(
        &mut self,
        id: &TransferId,
        outcome: Option<(u64, OperationId, UploadResult)>,
    ) -> Result<UploadTaskRecord, DomainError> {
        let mut current = self
            .tasks
            .get(id)
            .and_then(|runtime| runtime.upload.clone())
            .ok_or(DomainError::TransferNotFound)?;
        if current.state == TransferState::Completed {
            return Ok(current);
        }
        if current.error.as_deref() != Some("outcome_unknown") {
            return Err(DomainError::InvalidInput);
        }
        if let Some((attempt, operation, outcome)) = outcome {
            if current.attempt != attempt || current.operation != operation {
                return Err(DomainError::RequestConflict);
            }
            let prev_bytes = current.bytes;
            let mut confirmed_bytes = None;
            match outcome {
                UploadResult::Confirmed(receipt) => {
                    current.state = TransferState::Completed;
                    current.receipt = Some(receipt);
                    current.bytes = current.fingerprint.size_bytes;
                    current.error = None;
                    current.needs_reprobe = false;
                    confirmed_bytes = Some(current.bytes);
                }
                UploadResult::Failed { retryable } => {
                    current.error = Some(
                        if retryable {
                            "network_failed"
                        } else {
                            "file_failed"
                        }
                        .into(),
                    );
                    current.bytes = 0;
                }
                UploadResult::Unknown | UploadResult::Absent => return Ok(current),
            }
            self.save_upload(current).await?;
            if let Some(final_bytes) = confirmed_bytes {
                super::diag::record_upload_bytes(final_bytes.saturating_sub(prev_bytes));
                super::diag::record_upload_done();
            }
            self.update_counts();
            let Some(runtime) = self.tasks.get_mut(id) else {
                return Err(DomainError::TransferNotFound);
            };
            runtime.upload_checkpoint = None;
            if runtime.task.state == TransferState::Completed {
                let _ = store_call(&self.store, {
                    let id = id.clone();
                    move |store| store.clear_upload_multipart_checkpoint(&id)
                })
                .await;
            }
            let Some(result) = runtime.upload.clone() else {
                return Err(DomainError::TransferNotFound);
            };
            let view = runtime.view();
            self.emit(TransferUpdate::Task(view));
            return Ok(result);
        }
        Ok(current)
    }
}
