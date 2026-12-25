//! Cloud-task submission: admission validation, ledger issue and remote create.

use std::{collections::HashSet, sync::Arc};

use mypikpak_domain::{
    cloud::{CloudAdmission, CloudTaskId, CloudTaskKind, CloudTaskPreview},
    error::DomainError,
};

use crate::ledger::{IssueOutcome, OperationKind, Submission, SubmissionStatus};

use crate::cloud::links::thunder_target;
use crate::cloud::ports;

use crate::cloud::service::CloudService;

use crate::cloud::state::{MAX_CLOUD_LINES, digest, valid_token};
use crate::cloud::views::{CLOUD_CREATE_OPERATION, CloudCreateInput, CloudCreateLine};

impl CloudService {
    pub async fn create_tasks(
        self: &Arc<Self>,
        expected: &str,
        input: CloudCreateInput,
    ) -> Result<Vec<CloudAdmission>, DomainError> {
        validate_create(&input)?;
        let epoch = self.require_cloud(expected, CLOUD_CREATE_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        let now = self.clock.now_ms();
        let mut admissions = Vec::with_capacity(input.lines.len());
        for line in input.lines {
            let request_digest = line_digest(&line, input.target_folder_id.as_deref());
            let text = match line.text {
                Some(text) => Some(
                    thunder_target(&text)
                        .map_err(|()| DomainError::InvalidInput)?
                        .unwrap_or(text),
                ),
                None => None,
            };
            let submission = Submission {
                account: account.clone(),
                operation_id: line.operation_id.clone(),
                kind: OperationKind::Cloud,
                request_id: input.request_id.clone(),
                key: line.index.to_string(),
                digest: request_digest,
                status: SubmissionStatus::Pending,
                attempts: 0,
                remote_ids: Vec::new(),
                extract_id: None,
                created_at: now,
                updated_at: now,
            };
            let issued = Self::ledger_call(&ledger, {
                let submission = submission.clone();
                move |store| store.issue_operation(&submission)
            })
            .await?;
            let mut row = match issued {
                IssueOutcome::Conflict => return Err(DomainError::RequestConflict),
                IssueOutcome::Replayed(existing) => {
                    admissions.push(replayed_admission(existing));
                    continue;
                }
                IssueOutcome::Inserted => submission,
            };
            self.fence(expected, epoch)?;
            let request = ports::CloudCreateRequest {
                operation: line.operation_id.clone(),
                kind: line.kind,
                text,
                torrent_display: line.torrent_display_name,
                target_folder_id: input.target_folder_id.clone(),
            };
            let outcome = remote.create_task(&account, request).await;
            // A reply arriving after a session switch commits nothing.
            self.fence(expected, epoch)?;
            match outcome {
                Ok(receipt) => {
                    row.status = SubmissionStatus::Confirmed;
                    row.remote_ids = vec![receipt.task_id.0.clone()];
                    row.updated_at = self.clock.now_ms();
                    self.commit_row(&ledger, row, SubmissionStatus::Pending, 0)
                        .await?;
                    admissions.push(CloudAdmission {
                        operation_id: line.operation_id,
                        task_id: Some(receipt.task_id),
                        error: None,
                        preview: receipt.preview,
                    });
                }
                Err(DomainError::OutcomeUnknown) => {
                    row.status = SubmissionStatus::OutcomeUnknown;
                    row.updated_at = self.clock.now_ms();
                    self.commit_row(&ledger, row, SubmissionStatus::Pending, 0)
                        .await?;
                    admissions.push(CloudAdmission {
                        operation_id: line.operation_id,
                        task_id: None,
                        error: Some(DomainError::OutcomeUnknown),
                        preview: CloudTaskPreview::default(),
                    });
                }
                Err(error) => {
                    row.status = SubmissionStatus::Failed;
                    row.updated_at = self.clock.now_ms();
                    self.commit_row(&ledger, row, SubmissionStatus::Pending, 0)
                        .await?;
                    admissions.push(CloudAdmission {
                        operation_id: line.operation_id,
                        task_id: None,
                        error: Some(error),
                        preview: CloudTaskPreview::default(),
                    });
                    // SPC-B03: the refusal proves nothing was written and the
                    // next line would meet the same one, so the rest is left
                    // unsent for the user to send again.
                    if error.is_quota_refusal() {
                        break;
                    }
                }
            }
        }
        let has_submitted = admissions.iter().any(|admission| {
            admission.task_id.is_some()
                || matches!(admission.error, Some(DomainError::OutcomeUnknown))
        });
        if has_submitted && self.has_subscribers(expected) {
            let _ = self.refresh(expected).await;
            self.maybe_start_loop(expected);
        }
        Ok(admissions)
    }
}
pub(in crate::cloud) fn replayed_admission(existing: Submission) -> CloudAdmission {
    let task_id = if existing.status == SubmissionStatus::Confirmed {
        existing.remote_ids.first().cloned().map(CloudTaskId)
    } else {
        None
    };
    let error = match existing.status {
        SubmissionStatus::Confirmed => None,
        SubmissionStatus::Failed => Some(DomainError::OutcomeUnknown),
        SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown => {
            Some(DomainError::OutcomeUnknown)
        }
    };
    CloudAdmission {
        operation_id: existing.operation_id,
        task_id,
        error,
        preview: CloudTaskPreview::default(),
    }
}

pub(in crate::cloud) fn validate_create(input: &CloudCreateInput) -> Result<(), DomainError> {
    if !valid_token(&input.request_id)
        || input.request_id.len() > 128
        || input.lines.is_empty()
        || input.lines.len() > MAX_CLOUD_LINES
        || input
            .target_folder_id
            .as_ref()
            .is_some_and(|id| !valid_token(id) || id.len() > 1024)
    {
        return Err(DomainError::InvalidInput);
    }
    let mut indices = HashSet::new();
    for line in &input.lines {
        if line.index >= MAX_CLOUD_LINES as u32
            || !indices.insert(line.index)
            || !valid_token(&line.operation_id.0)
            || line.operation_id.0.len() > 128
        {
            return Err(DomainError::InvalidInput);
        }
        match line.kind {
            CloudTaskKind::Torrent => return Err(DomainError::InvalidInput),
            CloudTaskKind::Url | CloudTaskKind::Magnet => {
                let Some(text) = line.text.as_ref() else {
                    return Err(DomainError::InvalidInput);
                };
                if text.trim().is_empty()
                    || text.chars().count() > crate::limits::CLOUD_LINK_MAX_CHARS
                    || text.chars().any(char::is_control)
                    || line.torrent_display_name.is_some()
                {
                    return Err(DomainError::InvalidInput);
                }
            }
        }
    }
    Ok(())
}

pub(in crate::cloud) fn line_digest(line: &CloudCreateLine, target: Option<&str>) -> String {
    let payload = match line.kind {
        CloudTaskKind::Torrent => format!(
            "torrent\u{1f}{}",
            line.torrent_display_name.as_deref().unwrap_or_default()
        ),
        CloudTaskKind::Url | CloudTaskKind::Magnet => format!(
            "link\u{1f}{}",
            line.text
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        ),
    };
    format!(
        "cloud:{}",
        digest(&[payload.as_str(), target.unwrap_or_default()])
    )
}

#[cfg(test)]
mod tests {
    use mypikpak_domain::transfers::OperationId;

    use super::*;

    #[test]
    fn line_digest_ignores_nothing_private() {
        let line = CloudCreateLine {
            index: 0,
            kind: CloudTaskKind::Url,
            text: Some("https://example.com/a.bin".into()),
            torrent_display_name: None,
            operation_id: OperationId("op-1".into()),
        };
        let digest = line_digest(&line, None);
        assert!(digest.starts_with("cloud:"));
        assert!(!digest.contains("example"));
    }

    #[test]
    fn validate_create_uses_unified_link_cap() {
        let make = |len: usize| {
            let base = "https://example.com/";
            let text = format!("{base}{}", "a".repeat(len - base.len()));
            CloudCreateInput {
                request_id: "req-1".into(),
                target_folder_id: None,
                lines: vec![CloudCreateLine {
                    index: 0,
                    kind: CloudTaskKind::Url,
                    text: Some(text),
                    torrent_display_name: None,
                    operation_id: OperationId("op-1".into()),
                }],
            }
        };
        assert!(validate_create(&make(crate::limits::CLOUD_LINK_MAX_CHARS)).is_ok());
        assert!(matches!(
            validate_create(&make(crate::limits::CLOUD_LINK_MAX_CHARS + 1)),
            Err(DomainError::InvalidInput)
        ));
    }
}
