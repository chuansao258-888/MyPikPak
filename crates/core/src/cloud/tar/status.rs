//! Tar status reads and terminal-state persistence.

use mypikpak_domain::{
    cloud::{TarAction, TarTaskSnapshot, TarTaskState},
    error::DomainError,
    transfers::OperationId,
};

use crate::ledger::{OperationKind, SubmissionStatus};

use crate::cloud::state::display_label;

use crate::cloud::service::CloudService;

use crate::cloud::views::TAR_STATUS_OPERATION;

use super::ledger_key;

impl CloudService {
    pub async fn get_tar_status(
        &self,
        expected: &str,
        operation_id: &OperationId,
    ) -> Result<TarTaskSnapshot, DomainError> {
        let epoch = self.require_cloud(expected, TAR_STATUS_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        let mut row = Self::ledger_call(&ledger, {
            let account = account.clone();
            let operation_id = operation_id.clone();
            move |store| store.get_operation(&account, &operation_id)
        })
        .await?
        .ok_or(DomainError::TarOperationNotFound)?;
        let is_tar = [TarAction::Pack, TarAction::Unpack]
            .iter()
            .any(|action| row.key == ledger_key(*action));
        if row.kind != OperationKind::Cloud || !is_tar {
            return Err(DomainError::TarOperationNamespaceMismatch);
        }
        // An explicit read must never overtake a create while its receipt is
        // being classified and durably recorded. The ledger row's own recorded
        // state is the authoritative answer and, importantly, performs no
        // provider read.
        let Ok(_gate) = self.tar_commit_lock.try_lock() else {
            return Ok(TarTaskSnapshot {
                operation_id: operation_id.clone(),
                state: tar_state(row.status),
                file_name: None,
                origin_label: None,
                error_code: None,
            });
        };
        let raw = remote.get_tar_status(&account, operation_id).await?;
        if raw.operation_id != *operation_id {
            return Err(DomainError::TarOperationNamespaceMismatch);
        }
        let previous = row.status;
        if matches!(raw.state, TarTaskState::Confirmed | TarTaskState::Failed)
            && matches!(
                previous,
                SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown
            )
        {
            row.status = if raw.state == TarTaskState::Confirmed {
                SubmissionStatus::Confirmed
            } else {
                SubmissionStatus::Failed
            };
            row.updated_at = self.clock.now_ms();
            self.commit_row(&ledger, row, previous, 0).await?;
        }
        Ok(TarTaskSnapshot {
            operation_id: operation_id.clone(),
            state: raw.state,
            file_name: raw.file_name.as_deref().and_then(display_label),
            origin_label: raw.origin_label.as_deref().and_then(display_label),
            error_code: raw
                .error_code
                .as_deref()
                .filter(|code| matches!(*code, "tar_rejected" | "tar_pack_failed"))
                .map(str::to_owned)
                .or_else(|| raw.error_code.as_ref().map(|_| "tar_pack_failed".into())),
        })
    }
}

pub(in crate::cloud) fn tar_state(status: SubmissionStatus) -> TarTaskState {
    match status {
        SubmissionStatus::Pending => TarTaskState::Pending,
        SubmissionStatus::Confirmed => TarTaskState::Confirmed,
        SubmissionStatus::Failed => TarTaskState::Failed,
        SubmissionStatus::OutcomeUnknown => TarTaskState::OutcomeUnknown,
    }
}
