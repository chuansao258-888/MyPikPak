//! Reconciliation of uncertain cloud submissions against the ledger and remote.

use mypikpak_domain::{cloud::CloudTaskId, error::DomainError, transfers::OperationId};

use crate::ledger::{OperationKind, SubmissionStatus};

use crate::cloud::{
    ports::CloudTaskResult,
    state::valid_token,
    views::{CLOUD_STATUS_OPERATION, *},
};

use crate::cloud::service::CloudService;

impl CloudService {
    pub async fn reconcile_submission(
        &self,
        expected: &str,
        operation_id: &OperationId,
    ) -> Result<CloudReconcile, DomainError> {
        if !valid_token(&operation_id.0) {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_cloud(expected, CLOUD_STATUS_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        let mut row = Self::ledger_call(&ledger, {
            let (account, operation) = (account.clone(), operation_id.clone());
            move |store| store.get_operation(&account, &operation)
        })
        .await?
        .ok_or(DomainError::TaskNotFound)?;
        if row.kind != OperationKind::Cloud {
            return Err(DomainError::TaskNotFound);
        }
        let known = |outcome: ReconcileOutcome, operation_id: &OperationId| CloudReconcile {
            operation_id: operation_id.clone(),
            outcome,
        };
        match row.status {
            SubmissionStatus::Confirmed => {
                let task = row
                    .remote_ids
                    .first()
                    .cloned()
                    .ok_or(DomainError::TaskNotFound)?;
                return Ok(known(
                    ReconcileOutcome::Confirmed(CloudTaskId(task)),
                    operation_id,
                ));
            }
            SubmissionStatus::Failed => {
                return Ok(known(ReconcileOutcome::Failed, operation_id));
            }
            SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown => {}
        }
        self.fence(expected, epoch)?;
        let result = remote.get_task_result(&account, operation_id).await;
        self.fence(expected, epoch)?;
        let previous = row.status;
        match result? {
            CloudTaskResult::Confirmed(receipt) => {
                row.status = SubmissionStatus::Confirmed;
                row.remote_ids = vec![receipt.task_id.0.clone()];
                row.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, row, previous, 0).await?;
                Ok(known(
                    ReconcileOutcome::Confirmed(receipt.task_id),
                    operation_id,
                ))
            }
            CloudTaskResult::Failed { .. } | CloudTaskResult::Absent => {
                row.status = SubmissionStatus::Failed;
                row.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, row, previous, 0).await?;
                Ok(known(ReconcileOutcome::Failed, operation_id))
            }
            CloudTaskResult::Unknown => {
                if previous == SubmissionStatus::Pending {
                    row.status = SubmissionStatus::OutcomeUnknown;
                    row.updated_at = self.clock.now_ms();
                    self.commit_row(&ledger, row, previous, 0).await?;
                }
                Ok(known(ReconcileOutcome::Unknown, operation_id))
            }
        }
    }
}
