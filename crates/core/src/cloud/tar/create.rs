//! Tar packing and unpacking with a durable commit gate.

use std::sync::Arc;

use mypikpak_domain::{
    cloud::{TarAction, TarPackRequest, TarStop, TarTaskSnapshot, TarTaskState},
    error::DomainError,
    transfers::OperationId,
};

use crate::ledger::{IssueOutcome, OperationKind, Submission, SubmissionStatus};

use crate::cloud::{
    runtime::{emit_snapshot, runtime_locked},
    state::{MAX_TAR_ENTRIES, digest, tar_file_name, valid_request_id, valid_token},
};

use crate::cloud::service::CloudService;

use crate::cloud::tar::{capability, failure_code, ledger_key, status::tar_state};

use crate::cloud::views::{
    CLOUD_LIST_OPERATION, TAR_STATUS_OPERATION, TarCreateInput, TarCreateResult,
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
        let action = input.request.action;
        let epoch = self.require_cloud(expected, capability(action))?;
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
            key: ledger_key(action).into(),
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
                // The lock proves that a pending unpack has no run left to finish it.
                let state = if action == TarAction::Unpack
                    && existing.status == SubmissionStatus::Pending
                {
                    TarTaskState::OutcomeUnknown
                } else {
                    tar_state(existing.status)
                };
                return Ok(TarCreateResult {
                    operation_id: existing.operation_id,
                    state,
                    replayed: true,
                    error_code: None,
                    converted_ids: Vec::new(),
                    stopped_id: None,
                });
            }
            IssueOutcome::Inserted => row,
        };
        self.fence(expected, epoch)?;
        // Only a pack is a task to follow: the poll reads the name the server
        // chose. An unpack is over when the last answer is there.
        if action == TarAction::Pack {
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
            action,
            entry_ids: ids,
            origin_folder_id: input.request.origin_folder_id,
            file_name,
        };
        let stop = match remote
            .create_tar_pack(&account, &request, &operation_id)
            .await
        {
            Ok(receipt) => receipt.stopped,
            Err(error) => Some(TarStop {
                converted: 0,
                error,
            }),
        };
        let mut converted_ids = request.entry_ids;
        let stopped_id = stop.and_then(|stop| {
            let mut rest = converted_ids.split_off(stop.converted.min(converted_ids.len()));
            (!rest.is_empty()).then(|| rest.swap_remove(0))
        });
        let (state, status) = match stop.map(|stop| stop.error) {
            None if action == TarAction::Pack => (TarTaskState::Pending, SubmissionStatus::Pending),
            None => (TarTaskState::Confirmed, SubmissionStatus::Confirmed),
            Some(DomainError::OutcomeUnknown) => (
                TarTaskState::OutcomeUnknown,
                SubmissionStatus::OutcomeUnknown,
            ),
            Some(_) => (TarTaskState::Failed, SubmissionStatus::Failed),
        };
        let error_code = stop
            .filter(|_| state == TarTaskState::Failed)
            .map(|stop| failure_code(action, stop.error).to_owned());
        if status != SubmissionStatus::Pending {
            self.fence(expected, epoch)?;
            let mut next = row;
            next.status = status;
            next.updated_at = self.clock.now_ms();
            self.commit_row(&ledger, next, SubmissionStatus::Pending, 0)
                .await?;
        }
        if state == TarTaskState::Failed {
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
                    task.error_code = error_code.clone();
                }
                emit_snapshot(runtime);
            }
        } else if action == TarAction::Pack && self.has_subscribers(expected) {
            let _ = self.refresh(expected).await;
            self.maybe_start_loop(expected);
        }
        Ok(TarCreateResult {
            operation_id,
            state,
            replayed: false,
            error_code,
            converted_ids,
            stopped_id,
        })
    }
}
