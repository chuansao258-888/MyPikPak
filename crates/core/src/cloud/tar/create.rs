//! Tar pack creation with a durable commit gate.

use std::sync::Arc;

use mypikpak_domain::{
    cloud::{TarPackReceipt, TarPackRequest, TarTaskSnapshot, TarTaskState},
    error::DomainError,
    transfers::OperationId,
};

use crate::ledger::{IssueOutcome, OperationKind, Submission, SubmissionStatus};

use crate::cloud::{
    runtime::{emit_snapshot, runtime_locked},
    state::{MAX_TAR_ENTRIES, digest, tar_file_name, valid_request_id, valid_token},
};

use crate::cloud::service::CloudService;

use crate::cloud::tar::status::tar_state;

use crate::cloud::views::{
    CLOUD_LIST_OPERATION, TAR_CREATE_OPERATION, TAR_STATUS_OPERATION, TarCreateInput,
    TarCreateResult,
};

impl CloudService {
    /// Tar is deliberately kept in the cloud ledger namespace but out of cloud-task counters.
    /// This private gate owns the PR-28 commit boundary: it covers the ledger call and the
    /// subsequent session fence rather than reusing the session read lock.
    pub async fn create_tar_pack(
        self: &Arc<Self>,
        expected: &str,
        input: TarCreateInput,
    ) -> Result<TarCreateResult, DomainError> {
        let mut ids = input.request.entry_ids;
        ids.sort();
        ids.dedup();
        if !valid_request_id(&input.request_id)
            || ids.is_empty()
            || ids.len() > MAX_TAR_ENTRIES
            || ids.iter().any(|id| !valid_token(id))
            || input
                .request
                .origin_folder_id
                .as_ref()
                .is_some_and(|id| !valid_token(id))
        {
            return Err(DomainError::InvalidInput);
        }
        // LC-5: DRV-11 takes no name, the server names the archive. An empty name
        // says exactly that; every other name keeps its rules.
        let file_name = if input.request.file_name.is_empty() {
            String::new()
        } else {
            tar_file_name(&input.request.file_name).ok_or(DomainError::TarNameInvalid)?
        };
        let epoch = self.require_cloud(expected, TAR_CREATE_OPERATION)?;
        self.capability.require_enabled(TAR_STATUS_OPERATION)?;
        self.capability.require_enabled(CLOUD_LIST_OPERATION)?;
        let ledger = self.ledger()?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        // The operation id is the ledger key for request-idempotency.  It must
        // be stable for a replay so the ledger can return the original row or
        // reject a same-request-id different intent as a conflict.
        let operation_id = OperationId(digest(&["tar-operation:1", expected, &input.request_id]));
        let now = self.clock.now_ms();
        let row = Submission {
            account: account.clone(),
            operation_id: operation_id.clone(),
            kind: OperationKind::Cloud,
            request_id: input.request_id,
            key: "tar:pack".into(),
            digest: digest(&[
                "tar:1",
                input.request.origin_folder_id.as_deref().unwrap_or(""),
                &ids.join("\u{1f}"),
                &file_name,
            ]),
            status: SubmissionStatus::Pending,
            attempts: 0,
            remote_ids: vec![],
            extract_id: None,
            created_at: now,
            updated_at: now,
        };
        let _gate = self.tar_commit_lock.lock().await;
        // The gate serializes the durable issue/commit boundary.  Re-checking after
        // acquiring it prevents a writer queued behind an account change from
        // creating an old-account ledger row.
        self.fence(expected, epoch)?;
        let issued = Self::ledger_call(&ledger, {
            let row = row.clone();
            move |store| store.issue_operation(&row)
        })
        .await?;
        let row = match issued {
            IssueOutcome::Conflict => return Err(DomainError::RequestConflict),
            IssueOutcome::Replayed(existing) => {
                return Ok(TarCreateResult {
                    operation_id: existing.operation_id,
                    state: tar_state(existing.status),
                    replayed: true,
                    error_code: None,
                });
            }
            IssueOutcome::Inserted => row,
        };
        self.fence(expected, epoch)?;
        {
            let mut inner = crate::shared::sync::lock(&self.inner);
            let runtime = runtime_locked(&mut inner, expected, epoch);
            runtime.tar_tasks.push(TarTaskSnapshot {
                operation_id: operation_id.clone(),
                state: TarTaskState::Pending,
                file_name: (!file_name.is_empty()).then(|| file_name.clone()),
                origin_label: None,
                error_code: None,
            });
            emit_snapshot(runtime);
        }
        let request = TarPackRequest {
            entry_ids: ids,
            origin_folder_id: input.request.origin_folder_id,
            file_name,
        };
        let result = match remote
            .create_tar_pack(&account, &request, &operation_id)
            .await
        {
            Ok(TarPackReceipt { .. }) => Ok(TarCreateResult {
                operation_id,
                state: TarTaskState::Pending,
                replayed: false,
                error_code: None,
            }),
            Err(DomainError::OutcomeUnknown) => {
                self.fence(expected, epoch)?;
                let mut next = row;
                next.status = SubmissionStatus::OutcomeUnknown;
                next.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, next, SubmissionStatus::Pending, 0)
                    .await?;
                Ok(TarCreateResult {
                    operation_id,
                    state: TarTaskState::OutcomeUnknown,
                    replayed: false,
                    error_code: None,
                })
            }
            Err(_) => {
                self.fence(expected, epoch)?;
                let mut next = row;
                next.status = SubmissionStatus::Failed;
                next.updated_at = self.clock.now_ms();
                self.commit_row(&ledger, next, SubmissionStatus::Pending, 0)
                    .await?;
                let mut inner = crate::shared::sync::lock(&self.inner);
                if let Some(runtime) = inner
                    .runtime
                    .as_mut()
                    .filter(|runtime| runtime.session_id == expected && runtime.epoch == epoch)
                {
                    if let Some(task) = runtime
                        .tar_tasks
                        .iter_mut()
                        .find(|task| task.operation_id == operation_id)
                    {
                        task.state = TarTaskState::Failed;
                        task.error_code = Some("tar_pack_failed".into());
                    }
                    emit_snapshot(runtime);
                }
                return Ok(TarCreateResult {
                    operation_id,
                    state: TarTaskState::Failed,
                    replayed: false,
                    error_code: Some("tar_pack_failed".into()),
                });
            }
        };
        if result.is_ok() && self.has_subscribers(expected) {
            let _ = self.refresh(expected).await;
            self.maybe_start_loop(expected);
        }
        result
    }
}
