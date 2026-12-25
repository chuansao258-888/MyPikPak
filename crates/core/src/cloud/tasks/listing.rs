//! Task listing, pending-submission projection and task-record removal.

use std::sync::Arc;

use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskState},
    error::DomainError,
};

use crate::cloud::{
    ports::{CloudClearRequest, CloudClearScope, CloudListRequest, CloudListScope, CloudPage},
    state::{valid_token, view_of},
    views::{CLOUD_LIST_OPERATION, CLOUD_REMOVE_OPERATION, *},
};

use crate::ledger::OperationKind;

use crate::cloud::runtime::emit_snapshot;
use crate::cloud::service::CloudService;

impl CloudService {
    pub async fn list_tasks(
        self: &Arc<Self>,
        expected: &str,
        cursor: Option<&str>,
    ) -> Result<CloudListing, DomainError> {
        if cursor.is_some_and(|value| !valid_token(value) || value.len() > 512) {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_cloud(expected, CLOUD_LIST_OPERATION)?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        self.fence(expected, epoch)?;
        let page: CloudPage = remote
            .list_tasks(
                &account,
                CloudListRequest {
                    scope: CloudListScope::All,
                    cursor: cursor.map(str::to_string),
                },
            )
            .await?;
        self.fence(expected, epoch)?;
        let pending = self.pending_submissions(&account).await?;
        if cursor.is_none() && self.has_subscribers(expected) {
            let _ = self.refresh(expected).await;
            self.maybe_start_loop(expected);
        }
        Ok(CloudListing {
            tasks: page.tasks.into_iter().map(view_of).collect(),
            next_cursor: page.next_cursor,
            pending,
        })
    }

    async fn pending_submissions(
        &self,
        account: &str,
    ) -> Result<Vec<PendingSubmission>, DomainError> {
        let Some(ledger) = self.ledger.clone() else {
            return Ok(Vec::new());
        };
        let account = account.to_string();
        let rows = Self::ledger_call(&ledger, move |store| {
            store.list_unresolved(&account, OperationKind::Cloud)
        })
        .await?;
        Ok(rows
            .into_iter()
            .filter(|row| !row.key.starts_with("tar:"))
            .map(|row| PendingSubmission {
                line_index: row.key.parse().unwrap_or(0),
                operation_id: row.operation_id,
            })
            .collect())
    }

    pub async fn remove_task(
        &self,
        expected: &str,
        task_id: &CloudTaskId,
        delete_files: bool,
    ) -> Result<(), DomainError> {
        if !valid_token(&task_id.0) {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_cloud(expected, CLOUD_REMOVE_OPERATION)?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        self.fence(expected, epoch)?;
        // BUB-2c: `delete_files` is the user's explicit「同时删除云盘文件」
        // choice; the default (false) keeps the record-only behaviour.
        remote
            .remove_task_record(&account, task_id, delete_files)
            .await?;
        self.fence(expected, epoch)?;
        let mut inner = crate::shared::sync::lock(&self.inner);
        if let Some(runtime) = crate::cloud::runtime::session_runtime(&mut inner, expected) {
            runtime.active.retain(|task| &task.task_id != task_id);
            runtime.unresolved.retain(|task| &task.task_id != task_id);
            let ended = runtime
                .finished
                .iter()
                .position(|task| &task.task_id == task_id)
                .map(|index| runtime.finished.remove(index).state);
            match ended {
                Some(CloudTaskState::Completed) => {
                    runtime.completed_count = runtime.completed_count.saturating_sub(1);
                }
                Some(_) => runtime.failed_count = runtime.failed_count.saturating_sub(1),
                None => {}
            }
            emit_snapshot(runtime);
        }
        Ok(())
    }

    /// BUB-2d: CLD-07 bulk clear, then the same-fenced local projection drops.
    pub async fn clear_tasks(
        &self,
        expected: &str,
        scope: CloudClearScope,
        delete_files: bool,
    ) -> Result<u32, DomainError> {
        let epoch = self.require_cloud(expected, CLOUD_REMOVE_OPERATION)?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        self.fence(expected, epoch)?;
        let cleared = remote
            .clear_tasks(
                &account,
                CloudClearRequest {
                    scope,
                    delete_files,
                },
            )
            .await?;
        self.fence(expected, epoch)?;
        let mut inner = crate::shared::sync::lock(&self.inner);
        if let Some(runtime) = crate::cloud::runtime::session_runtime(&mut inner, expected) {
            match scope {
                // The active phase list carries PHASE_TYPE_ERROR, so the
                // failed tally is the active scope's to reset (CLD-07).
                CloudClearScope::Active => {
                    runtime.active.clear();
                    runtime.unresolved.clear();
                    runtime.failed_count = 0;
                    runtime
                        .finished
                        .retain(|task| task.state == CloudTaskState::Completed);
                }
                CloudClearScope::Completed => {
                    runtime.completed_count = 0;
                    runtime
                        .finished
                        .retain(|task| task.state != CloudTaskState::Completed);
                }
                CloudClearScope::All => {
                    runtime.active.clear();
                    runtime.unresolved.clear();
                    runtime.finished.clear();
                    runtime.completed_count = 0;
                    runtime.failed_count = 0;
                }
            }
            emit_snapshot(runtime);
        }
        Ok(cleared)
    }
}
