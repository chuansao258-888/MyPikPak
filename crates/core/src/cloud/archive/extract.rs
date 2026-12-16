//! Extract operation-id issuing, submission and selection digests.

use std::collections::HashSet;

use mypikpak_domain::{cloud::ArchiveExtractState, error::DomainError, transfers::OperationId};

use crate::ledger::{IssueOutcome, OperationKind, Submission, SubmissionStatus};

use crate::cloud::ports::{self};

use crate::cloud::service::CloudService;

use crate::cloud::state::{MAX_ARCHIVE_PATHS, digest, safe_entry_path, valid_token};
use crate::cloud::views::{
    ARCHIVE_EXTRACT_OPERATION, ArchiveIssueInput, ExtractInput, ExtractStart,
};

impl CloudService {
    pub async fn issue_operation_id(
        &self,
        expected: &str,
        input: ArchiveIssueInput,
    ) -> Result<OperationId, DomainError> {
        if !valid_token(&input.archive_file_id) || !valid_target(input.target_folder_id.as_deref())
        {
            return Err(DomainError::InvalidInput);
        }
        let paths = selection(&input.selected_paths)?;
        let epoch = self.require_archive(expected, ARCHIVE_EXTRACT_OPERATION)?;
        let ledger = self.ledger()?;
        let account = self.account(expected, epoch)?;
        let now = self.clock.now_ms();
        let request_digest = extract_digest(
            &input.archive_file_id,
            input.target_folder_id.as_deref(),
            &paths,
        );
        let id_bytes = now.to_le_bytes();
        let operation_id = crate::shared::ids::new_operation_id(
            &id_bytes,
            "extract",
            &[expected, &input.archive_file_id],
        );
        let submission = Submission {
            account,
            operation_id: operation_id.clone(),
            kind: OperationKind::Extract,
            request_id: format!(
                "archive-{}",
                crate::shared::ids::random_tag(&id_bytes, &[&operation_id.0])
            ),
            key: input.archive_file_id,
            digest: request_digest,
            status: SubmissionStatus::Pending,
            attempts: 0,
            remote_ids: Vec::new(),
            extract_id: None,
            created_at: now,
            updated_at: now,
        };
        match Self::ledger_call(&ledger, move |store| store.issue_operation(&submission)).await? {
            IssueOutcome::Inserted => Ok(operation_id),
            IssueOutcome::Replayed(_) | IssueOutcome::Conflict => Err(DomainError::RequestConflict),
        }
    }

    pub async fn start_extract(
        &self,
        expected: &str,
        input: ExtractInput,
    ) -> Result<ExtractStart, DomainError> {
        if !valid_token(&input.operation_id.0)
            || !valid_token(&input.archive_file_id)
            || !valid_target(input.target_folder_id.as_deref())
        {
            return Err(DomainError::InvalidInput);
        }
        let paths = selection(&input.selected_paths)?;
        let request_digest = extract_digest(
            &input.archive_file_id,
            input.target_folder_id.as_deref(),
            &paths,
        );
        let epoch = self.require_archive(expected, ARCHIVE_EXTRACT_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.archive_remote()?;
        let account = self.account(expected, epoch)?;
        // Serializes submit decisions in-process: a duplicate call re-reads the
        // row after the first call has recorded its provider outcome.
        let _submit = self.extract_lock.lock().await;
        let row = Self::ledger_call(&ledger, {
            let (account, operation) = (account.clone(), input.operation_id.clone());
            move |store| store.get_operation(&account, &operation)
        })
        .await?
        .ok_or(DomainError::TaskNotFound)?;
        if row.kind != OperationKind::Extract
            || row.key != input.archive_file_id
            || row.digest != request_digest
        {
            return Err(DomainError::RequestConflict);
        }
        let start = |row: &Submission, state: ArchiveExtractState, extract_id: Option<String>| {
            ExtractStart {
                operation_id: row.operation_id.clone(),
                extract_id,
                state,
            }
        };
        match row.status {
            SubmissionStatus::Confirmed => {
                return Ok(start(
                    &row,
                    ArchiveExtractState::Extracting,
                    row.extract_id.clone(),
                ));
            }
            SubmissionStatus::OutcomeUnknown => {
                return Ok(start(
                    &row,
                    ArchiveExtractState::OutcomeUnknown,
                    row.extract_id.clone(),
                ));
            }
            SubmissionStatus::Failed => {
                return Ok(start(&row, ArchiveExtractState::FailedCorrupted, None));
            }
            SubmissionStatus::Pending => {}
        }
        self.fence(expected, epoch)?;
        let request = ports::ExtractRequest {
            operation: row.operation_id.clone(),
            archive_file_id: input.archive_file_id,
            target_folder_id: input.target_folder_id,
            selected_paths: paths,
            password: input.password,
        };
        let result = remote.start_extract(&account, request).await;
        // Late replies after a session switch stay pending for reconciliation.
        self.fence(expected, epoch)?;
        match result {
            Ok(receipt) => {
                let mut next = row.clone();
                next.status = SubmissionStatus::Confirmed;
                next.extract_id = Some(receipt.extract_id.clone());
                next.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, next, SubmissionStatus::Pending, 0)
                    .await?;
                Ok(ExtractStart {
                    operation_id: row.operation_id,
                    extract_id: Some(receipt.extract_id),
                    state: ArchiveExtractState::Extracting,
                })
            }
            Err(DomainError::OutcomeUnknown) => {
                let mut next = row.clone();
                next.status = SubmissionStatus::OutcomeUnknown;
                next.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, next, SubmissionStatus::Pending, 0)
                    .await?;
                Ok(ExtractStart {
                    operation_id: row.operation_id,
                    extract_id: None,
                    state: ArchiveExtractState::OutcomeUnknown,
                })
            }
            // Explicit rejection had no side effect; the row stays pending so
            // the user may retry the same operation with a corrected password.
            Err(error) => Err(error),
        }
    }
}
pub(in crate::cloud) fn selection(paths: &[String]) -> Result<Vec<String>, DomainError> {
    if paths.is_empty() || paths.len() > MAX_ARCHIVE_PATHS {
        return Err(DomainError::InvalidInput);
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let safe = safe_entry_path(path).ok_or(DomainError::InvalidInput)?;
        if safe != *path {
            return Err(DomainError::InvalidInput);
        }
        if seen.insert(safe.clone()) {
            out.push(safe);
        }
    }
    Ok(out)
}

fn valid_target(target: Option<&str>) -> bool {
    target.is_none_or(valid_token)
}

/// The default destination has its own prefix: the joined selection shares
/// the digest separator, so omitting the target part alone could collide.
pub(in crate::cloud) fn extract_digest(
    archive: &str,
    target: Option<&str>,
    paths: &[String],
) -> String {
    let mut sorted: Vec<&str> = paths.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    let joined = sorted.join("\u{1f}");
    match target {
        Some(target) => format!("extract:{}", digest(&[archive, target, &joined])),
        None => format!("extract-default:{}", digest(&[archive, &joined])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_rejects_traversal_and_duplicates() {
        assert!(selection(&["a/../b".into()]).is_err());
        assert!(selection(&["/abs".into()]).is_err());
        assert!(selection(&["a\\\\b".into()]).is_err());
        let paths = selection(&["a/b".into(), "a/b".into(), "c".into()]).unwrap();
        assert_eq!(paths, vec!["a/b".to_string(), "c".to_string()]);
    }

    #[test]
    fn digest_binds_destination_and_keeps_the_targeted_form() {
        let paths: Vec<String> = vec!["a".into(), "b".into()];
        assert_eq!(
            extract_digest("zip", Some("dir"), &paths),
            format!("extract:{}", digest(&["zip", "dir", "a\u{1f}b"]))
        );
        assert_ne!(
            extract_digest("zip", None, &paths),
            extract_digest("zip", Some("a"), &["b".to_string()])
        );
    }
}
