//! Task listing, pending-submission projection and task-record removal.

use std::sync::Arc;

use mypikpak_domain::{cloud::CloudTaskId, error::DomainError};

use crate::cloud::{
    ports::{CloudListRequest, CloudListScope, CloudPage},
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
    ) -> Result<(), DomainError> {
        if !valid_token(&task_id.0) {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_cloud(expected, CLOUD_REMOVE_OPERATION)?;
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        self.fence(expected, epoch)?;
        // Removes the remote task record only; cloud files are never deleted.
        remote.remove_task_record(&account, task_id).await?;
        self.fence(expected, epoch)?;
        let mut inner = self.inner.lock().unwrap();
        if let Some(runtime) = inner
            .runtime
            .as_mut()
            .filter(|runtime| runtime.session_id == expected)
        {
            runtime.active.retain(|task| &task.task_id != task_id);
            runtime.unresolved.retain(|task| &task.task_id != task_id);
            emit_snapshot(runtime);
        }
        Ok(())
    }
}
