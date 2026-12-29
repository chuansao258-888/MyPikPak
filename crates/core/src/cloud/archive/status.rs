//! Extraction status polling and durable outcome recording.

use mypikpak_domain::{
    cloud::ArchiveExtractState, drive::EntryId, error::DomainError, transfers::OperationId,
};

use crate::ledger::{OperationKind, SubmissionStatus};

use crate::cloud::{ports::ExtractStatus, state::valid_token};

use crate::cloud::service::CloudService;

use crate::cloud::views::{ARCHIVE_STATUS_OPERATION, ExtractStatusView};

impl CloudService {
    pub async fn get_extract_status(
        &self,
        expected: &str,
        operation_id: &OperationId,
    ) -> Result<ExtractStatusView, DomainError> {
        if !valid_token(&operation_id.0) {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_archive(expected, ARCHIVE_STATUS_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.archive_remote()?;
        let account = self.account(expected, epoch)?;
        let mut row = Self::ledger_call(&ledger, {
            let (account, operation) = (account.clone(), operation_id.clone());
            move |store| store.get_operation(&account, &operation)
        })
        .await?
        .ok_or(DomainError::TaskNotFound)?;
        if row.kind != OperationKind::Extract {
            return Err(DomainError::TaskNotFound);
        }
        self.fence(expected, epoch)?;
        let status: Result<ExtractStatus, DomainError> =
            remote.get_extract_status(&account, operation_id).await;
        self.fence(expected, epoch)?;
        let status = match status {
            Ok(status) => status,
            Err(DomainError::TaskNotFound) => ExtractStatus {
                state: ArchiveExtractState::OutcomeUnknown,
                completed_count: 0,
                total_count: 0,
                result_folder_id: None,
                error_code: None,
                progress: None,
            },
            Err(error) => return Err(error),
        };
        let previous = row.status;
        let extract_id = row.extract_id.clone();
        let archive_id = row.key.clone();
        // The ledger records submission outcomes; a task that fails after the
        // provider accepted it stays confirmed here and reports failure in the view.
        let next_status = match status.state {
            ArchiveExtractState::Extracting | ArchiveExtractState::Completed => {
                Some(SubmissionStatus::Confirmed)
            }
            ArchiveExtractState::Failed
            | ArchiveExtractState::FailedWrongPassword
            | ArchiveExtractState::FailedCorrupted => Some(SubmissionStatus::Failed),
            ArchiveExtractState::OutcomeUnknown => Some(SubmissionStatus::OutcomeUnknown),
        };
        if let Some(status) = next_status
            && status != previous
            && matches!(
                previous,
                SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown
            )
        {
            row.status = status;
            row.updated_at = self.clock.now_ms();
            let attempt = row.attempts;
            let _ = Self::ledger_call(&ledger, move |store| {
                store.update_operation(&row, previous, attempt)
            })
            .await;
        }
        let refresh_archive_id = if status.state == ArchiveExtractState::Completed {
            let mut inner = crate::shared::sync::lock(&self.inner);
            let key = (account, operation_id.0.clone());
            if inner.completed_extract_refreshes.contains(&key) {
                None
            } else {
                if inner.completed_extract_refreshes.len() >= crate::limits::MAX_LEDGER {
                    inner.completed_extract_refreshes.pop_front();
                }
                inner.completed_extract_refreshes.push_back(key);
                Some(EntryId(archive_id))
            }
        } else {
            None
        };
        Ok(ExtractStatusView {
            state: status.state,
            completed_count: status.completed_count,
            total_count: status.total_count,
            extract_id,
            result_folder_id: status.result_folder_id,
            error_code: status.error_code,
            progress: status.progress,
            refresh_archive_id,
        })
    }
}
