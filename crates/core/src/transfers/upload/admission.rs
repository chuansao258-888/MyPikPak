use mypikpak_domain::{
    drive::EntryKind,
    error::DomainError,
    transfers::{UploadAdmission, UploadAdmissionItem, UploadCandidate, UploadTaskRecord},
};

use super::ports::UploadInput;
use crate::drive::DriveService;
use crate::transfers::state::{MAX_FOLDER_DEPTH, sanitize_segment, stable_code};

impl super::super::service::facade::TransferService {
    pub fn with_upload_session<T>(
        &self,
        expected: &str,
        epoch: u64,
        issue: impl FnOnce() -> Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        self.session
            .with_committed_account(expected, Some(epoch), |_, _| issue())
    }

    pub fn require_upload(&self, expected: &str, operation: &str) -> Result<u64, DomainError> {
        let epoch = self
            .session
            .with_committed_account(expected, None, |epoch, _| Ok(epoch))?;
        if self.upload.is_none() {
            return Err(DomainError::UnsupportedCapability);
        }
        self.capability.require_enabled(operation)?;
        Ok(epoch)
    }

    /// The admission itself lives in `folder_jobs::admit` (LUP L1); normal
    /// uploads behave exactly as before and get an empty `folders` answer.
    pub async fn enqueue_upload(
        &self,
        expected: &str,
        input: UploadInput,
    ) -> Result<UploadAdmission, DomainError> {
        self.enqueue_upload_with_folders(expected, input)
            .await
            .map(|outcome| outcome.admission)
    }
}

pub(super) fn count_admitted_folders(
    tasks: &[UploadTaskRecord],
    empty_directory_count: u32,
) -> usize {
    let mut dirs = std::collections::HashSet::new();
    for task in tasks {
        if task.relative_dir.is_empty() {
            continue;
        }
        let mut prefix = String::new();
        for segment in task.relative_dir.split('/') {
            if segment.is_empty() {
                continue;
            }
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(segment);
            dirs.insert(prefix.clone());
        }
    }
    dirs.len().saturating_add(empty_directory_count as usize)
}

pub(super) fn valid_relative(relative: &str) -> bool {
    relative.is_empty()
        || (relative.split('/').count() <= MAX_FOLDER_DEPTH
            && relative
                .split('/')
                .all(|segment| sanitize_segment(segment).as_deref() == Some(segment)))
}

pub(super) fn rejected(candidate: UploadCandidate, error: DomainError) -> UploadAdmissionItem {
    UploadAdmissionItem {
        candidate,
        upload_id: None,
        error_code: Some(stable_code(error).into()),
        empty_directory: false,
    }
}

pub(super) async fn target_label(
    drive: &DriveService,
    session: &str,
    target: Option<&mypikpak_domain::drive::EntryId>,
) -> Result<String, DomainError> {
    let Some(target) = target else {
        return Ok("根目录".into());
    };
    validate_target(&drive.get_entry(session, target).await?.entry)
}

pub(super) fn validate_target(
    entry: &mypikpak_domain::drive::DriveEntry,
) -> Result<String, DomainError> {
    if entry.kind != EntryKind::Folder {
        return Err(DomainError::InvalidInput);
    }
    sanitize_segment(&entry.name).ok_or(DomainError::DriveInvalidResponse)
}
