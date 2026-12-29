use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::cloud::ports::{
    ArchiveListRequest, ArchivePage, ArchiveRemote, CloudFuture, ExtractReceipt, ExtractRequest,
    ExtractStatus,
};
use mypikpak_core::sync;
use mypikpak_domain::{
    cloud::{ArchiveEntry, ArchiveExtractState},
    error::DomainError,
    session::AccountScope,
    transfers::OperationId,
};

use super::fixtures::{ARCHIVE_PAGE_WIDTH, FAKE_ARCHIVE_PASSWORD, archive_records};
use super::scenarios::ArchiveScenario;
use super::state::{ExtractProgress, FakeArchive};

impl FakeArchive {
    fn password_check(
        &self,
        encrypted: bool,
        password: Option<&mypikpak_domain::cloud::SecretPassword>,
    ) -> Result<(), DomainError> {
        if !encrypted && self.scenario != ArchiveScenario::WrongPassword {
            return Ok(());
        }
        let Some(password) = password else {
            return Err(DomainError::ArchivePasswordRequired);
        };
        if self.scenario == ArchiveScenario::WrongPassword
            || password.expose() != FAKE_ARCHIVE_PASSWORD
        {
            return Err(DomainError::ArchivePasswordIncorrect);
        }
        Ok(())
    }

    pub(super) fn list_entries(
        &self,
        account: &str,
        request: ArchiveListRequest,
    ) -> Result<ArchivePage, DomainError> {
        self.lists.fetch_add(1, Relaxed);
        let records: Vec<_> = archive_records()
            .filter(|record| {
                record.account == account && record.archive_id == request.archive_file_id
            })
            .collect();
        let first = records.first().ok_or(DomainError::DriveNotFound)?;
        if self.scenario == ArchiveScenario::UnsupportedFormat {
            return Err(DomainError::ArchiveUnsupported);
        }
        self.password_check(first.encrypted, request.password.as_ref())?;
        let parent = if request.inner_path.is_empty() {
            "__root__"
        } else {
            request.inner_path.as_str()
        };
        if !records.iter().any(|record| record.parent == parent) {
            return Err(DomainError::DriveNotFound);
        }
        let entries: Vec<ArchiveEntry> = records
            .iter()
            .filter(|record| record.parent == parent)
            .map(|record| ArchiveEntry {
                path: record.path.into(),
                is_directory: record.directory,
                size_bytes: record.size,
                modified_at_unix_ms: None,
            })
            .collect();
        let offset = request
            .cursor
            .as_deref()
            .map(|value| {
                value
                    .parse::<usize>()
                    .map_err(|_| DomainError::InvalidInput)
            })
            .transpose()?
            .unwrap_or(0);
        let end = offset.saturating_add(ARCHIVE_PAGE_WIDTH);
        let next_cursor = (end < entries.len()).then(|| end.to_string());
        Ok(ArchivePage {
            archive_name: first.archive_name.into(),
            encrypted: first.encrypted,
            uses_default_destination: false,
            entries: entries
                .into_iter()
                .skip(offset)
                .take(ARCHIVE_PAGE_WIDTH)
                .collect(),
            next_cursor,
        })
    }

    pub(super) fn start_extract(
        &self,
        account: &str,
        request: ExtractRequest,
    ) -> Result<ExtractReceipt, DomainError> {
        self.extracts.fetch_add(1, Relaxed);
        let records: Vec<_> = archive_records()
            .filter(|record| {
                record.account == account && record.archive_id == request.archive_file_id
            })
            .collect();
        let first = records.first().ok_or(DomainError::DriveNotFound)?;
        if self.scenario == ArchiveScenario::UnsupportedFormat {
            return Err(DomainError::ArchiveUnsupported);
        }
        self.password_check(first.encrypted, request.password.as_ref())?;
        // Fake archives never use a default destination, so one is required.
        if request.target_folder_id.is_none() {
            return Err(DomainError::RequestConflict);
        }
        if request.selected_paths.is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let total =
            u32::try_from(request.selected_paths.len()).map_err(|_| DomainError::InvalidInput)?;
        let mut state = sync::lock(&self.state);
        state
            .extracts
            .entry(request.operation.0.clone())
            .or_insert(ExtractProgress { total, polls: 0 });
        if self.scenario == ArchiveScenario::TimeoutBeforeExtractId {
            return Err(DomainError::OutcomeUnknown);
        }
        Ok(ExtractReceipt {
            extract_id: format!("extract-{}", request.operation.0),
        })
    }
}

impl ArchiveRemote for FakeArchive {
    fn list_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        request: ArchiveListRequest,
    ) -> CloudFuture<'a, ArchivePage> {
        Box::pin(async move { self.list_entries(account, request) })
    }

    fn start_extract<'a>(
        &'a self,
        account: &'a AccountScope,
        request: ExtractRequest,
    ) -> CloudFuture<'a, ExtractReceipt> {
        Box::pin(async move { self.start_extract(account, request) })
    }

    fn get_extract_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, ExtractStatus> {
        Box::pin(async move {
            self.statuses.fetch_add(1, Relaxed);
            let mut state = sync::lock(&self.state);
            let progress = state
                .extracts
                .get_mut(&operation.0)
                .ok_or(DomainError::TaskNotFound)?;
            progress.polls += 1;
            let (state, completed_count) = if self.scenario == ArchiveScenario::ExtractCorrupted {
                (ArchiveExtractState::FailedCorrupted, 0)
            } else if progress.polls >= 2 || self.scenario == ArchiveScenario::ExtractCompleted {
                (ArchiveExtractState::Completed, progress.total)
            } else {
                (ArchiveExtractState::Extracting, progress.total / 2)
            };
            let result_folder_id = (state == ArchiveExtractState::Completed)
                .then(|| format!("extract-folder-{}", operation.0));
            let percent = (progress.total > 0).then(|| {
                ((u64::from(completed_count) * 100) / u64::from(progress.total)).min(100) as u8
            });
            Ok(ExtractStatus {
                state,
                completed_count,
                total_count: progress.total,
                result_folder_id,
                error_code: None,
                progress: percent,
            })
        })
    }
}
