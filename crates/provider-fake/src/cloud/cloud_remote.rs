use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::cloud::ports::{
    CloudClearRequest, CloudClearScope, CloudCreateRequest, CloudFuture, CloudListRequest,
    CloudListScope, CloudPage, CloudReceipt, CloudRemote, CloudTaskResult, ResourceStatus,
};
use mypikpak_core::sync;
use mypikpak_domain::{
    cloud::{
        CloudTaskId, CloudTaskKind, CloudTaskPreview, CloudTaskRecord, CloudTaskState,
        TarPackReceipt, TarPackRequest, TarTaskSnapshot, TarTaskState,
    },
    error::DomainError,
    session::AccountScope,
    settings::SecretText,
    transfers::OperationId,
};

use super::fixtures::{CLOUD_PAGE_WIDTH, DISAPPEARING_TASK, fixture_tasks, record_of};
use super::scenarios::CloudScenario;
use super::state::FakeCloud;

impl FakeCloud {
    fn page(tasks: &[CloudTaskRecord], cursor: Option<&str>) -> Result<CloudPage, DomainError> {
        let offset = cursor
            .map(|value| {
                value
                    .parse::<usize>()
                    .map_err(|_| DomainError::InvalidInput)
            })
            .transpose()?
            .unwrap_or(0);
        let end = offset.saturating_add(CLOUD_PAGE_WIDTH);
        let next_cursor = (end < tasks.len()).then(|| end.to_string());
        Ok(CloudPage {
            tasks: tasks
                .iter()
                .skip(offset)
                .take(CLOUD_PAGE_WIDTH)
                .cloned()
                .collect(),
            next_cursor,
        })
    }

    fn cycle_page(&self, cursor: Option<&str>) -> Result<CloudPage, DomainError> {
        let all: Vec<CloudTaskRecord> = fixture_tasks()
            .filter(|record| record.state.is_active())
            .map(|record| record_of(&record))
            .collect();
        let first = all.first().cloned();
        let tasks = first.into_iter().collect();
        let next = match (self.scenario, cursor) {
            (CloudScenario::ListDuplicateToken, None) => "dup",
            (CloudScenario::ListDuplicateToken, Some("dup")) => "dup",
            (CloudScenario::ListCircularToken, None) => "a",
            (CloudScenario::ListCircularToken, Some("a")) => "b",
            (CloudScenario::ListCircularToken, Some("b")) => "a",
            _ => return Err(DomainError::InvalidInput),
        };
        Ok(CloudPage {
            tasks,
            next_cursor: Some(next.into()),
        })
    }

    pub(super) fn list(
        &self,
        account: &str,
        request: CloudListRequest,
    ) -> Result<CloudPage, DomainError> {
        self.lists.fetch_add(1, Relaxed);
        sync::lock(&self.list_filters).push(request.scope.phase_filter().map(str::to_owned));
        if matches!(
            self.scenario,
            CloudScenario::ListDuplicateToken | CloudScenario::ListCircularToken
        ) {
            return self.cycle_page(request.cursor.as_deref());
        }
        let mut state = sync::lock(&self.state);
        let disappearing = matches!(
            self.scenario,
            CloudScenario::ActiveDisappearsCompleted | CloudScenario::ActiveDisappearsUnknown
        );
        let vanished = disappearing && state.active_seen;
        let mut tasks: Vec<CloudTaskRecord> = fixture_tasks()
            .filter(|record| record.account == account)
            .filter(|record| !(vanished && record.task_id == DISAPPEARING_TASK))
            .map(|record| record_of(&record))
            .collect();
        tasks.extend(state.created.values().cloned());
        if vanished && self.scenario == CloudScenario::ActiveDisappearsCompleted {
            let record = fixture_tasks()
                .find(|record| record.account == account && record.task_id == DISAPPEARING_TASK)
                .ok_or(DomainError::TaskNotFound)?;
            let mut completed = record_of(&record);
            completed.state = CloudTaskState::Completed;
            completed.progress_permille = 1000;
            tasks.push(completed);
        }
        if !matches!(request.scope, CloudListScope::Completed) {
            state.active_seen = true;
        }
        tasks.retain(|task| match request.scope {
            CloudListScope::Active => task.state.is_active(),
            CloudListScope::Completed => !task.state.is_active(),
            CloudListScope::All => true,
        });
        tasks.sort_by(|a, b| a.task_id.0.cmp(&b.task_id.0));
        Self::page(&tasks, request.cursor.as_deref())
    }

    pub(super) fn task(
        &self,
        account: &str,
        task: &CloudTaskId,
    ) -> Result<CloudTaskRecord, DomainError> {
        self.gets.fetch_add(1, Relaxed);
        if let Some(task) = sync::lock(&self.state).created.get(&task.0).cloned() {
            return Ok(task);
        }
        if let Some(upload) = self.upload_task(account, task) {
            return Ok(upload);
        }
        let record = fixture_tasks()
            .find(|record| record.account == account && record.task_id == task.0)
            .ok_or(DomainError::TaskNotFound)?;
        match self.scenario {
            CloudScenario::ActiveDisappearsUnknown if task.0 == DISAPPEARING_TASK => {
                Err(DomainError::TaskNotFound)
            }
            CloudScenario::ActiveDisappearsCompleted if task.0 == DISAPPEARING_TASK => {
                let mut completed = record_of(&record);
                completed.state = CloudTaskState::Completed;
                completed.progress_permille = 1000;
                Ok(completed)
            }
            _ => Ok(record_of(&record)),
        }
    }

    fn lost_receipt(&self) -> bool {
        matches!(
            self.scenario,
            CloudScenario::CreateLostReceipt
                | CloudScenario::ReconcileConfirmed
                | CloudScenario::ReconcileUnknown
        )
    }

    pub(super) fn create(&self, request: CloudCreateRequest) -> Result<CloudReceipt, DomainError> {
        self.creates.fetch_add(1, Relaxed);
        match request.kind {
            CloudTaskKind::Torrent => {
                if request.text.is_some()
                    || request
                        .torrent_display
                        .as_deref()
                        .is_none_or(|name| name.trim().is_empty())
                {
                    return Err(DomainError::InvalidInput);
                }
            }
            CloudTaskKind::Url | CloudTaskKind::Magnet => {
                if request.torrent_display.is_some()
                    || request
                        .text
                        .as_deref()
                        .is_none_or(|text| text.trim().is_empty())
                {
                    return Err(DomainError::InvalidInput);
                }
            }
        }
        if self.scenario == CloudScenario::RejectLines
            && request
                .text
                .as_deref()
                .is_some_and(|text| text.to_ascii_lowercase().contains("reject"))
        {
            return Err(DomainError::InvalidInput);
        }
        if self.scenario == CloudScenario::ReconcileFailed {
            return Err(DomainError::OutcomeUnknown);
        }
        let mut state = sync::lock(&self.state);
        if let Some(task) = state.created.get(&request.operation.0) {
            let task_id = task.task_id.clone();
            let preview = self.preview_of(task);
            if self.lost_receipt() {
                return Err(DomainError::OutcomeUnknown);
            }
            return Ok(CloudReceipt { task_id, preview });
        }
        state.next += 1;
        let index = state.next;
        let file_name = match request.kind {
            CloudTaskKind::Torrent => request.torrent_display.unwrap_or_default(),
            CloudTaskKind::Url => format!("cloud-link-{index}.bin"),
            CloudTaskKind::Magnet => format!("cloud-magnet-{index}.bin"),
        };
        let task = CloudTaskRecord {
            task_id: CloudTaskId(format!("cloud-task-{index}")),
            kind: request.kind,
            state: CloudTaskState::Queued,
            file_name,
            size_bytes: Some(index * 1024),
            progress_permille: 0,
            created_at_unix_ms: None,
            error_code: None,
        };
        state.created.insert(request.operation.0, task.clone());
        if self.lost_receipt() {
            return Err(DomainError::OutcomeUnknown);
        }
        let preview = self.preview_of(&task);
        Ok(CloudReceipt {
            task_id: task.task_id,
            preview,
        })
    }

    /// CLIP-3b: only the preview scenario answers with preview metadata, so
    /// every other fake path keeps proving the plain receipt shape.
    fn preview_of(&self, task: &CloudTaskRecord) -> CloudTaskPreview {
        if self.scenario != CloudScenario::CreatePreview {
            return CloudTaskPreview::default();
        }
        CloudTaskPreview {
            file_name: Some(task.file_name.clone()),
            file_size: task.size_bytes,
            thumbnail_url: Some(SecretText::new(format!(
                "https://thumbnail.invalid/fake/{}.jpg?sig=secret",
                task.task_id.0
            ))),
        }
    }

    pub(super) fn result(&self, operation: &OperationId) -> Result<CloudTaskResult, DomainError> {
        self.reconciles.fetch_add(1, Relaxed);
        match self.scenario {
            CloudScenario::ReconcileUnknown => Ok(CloudTaskResult::Unknown),
            CloudScenario::ReconcileFailed => Ok(CloudTaskResult::Absent),
            _ => {
                let state = sync::lock(&self.state);
                Ok(match state.created.get(&operation.0) {
                    Some(task) => CloudTaskResult::Confirmed(CloudReceipt {
                        preview: self.preview_of(task),
                        task_id: task.task_id.clone(),
                    }),
                    None => CloudTaskResult::Absent,
                })
            }
        }
    }

    pub(super) fn remove(
        &self,
        account: &str,
        task: &CloudTaskId,
        delete_files: bool,
    ) -> Result<(), DomainError> {
        self.removes.fetch_add(1, Relaxed);
        sync::lock(&self.remove_records).push((task.0.clone(), delete_files));
        if self.scenario == CloudScenario::RemoveRejected {
            return Err(DomainError::NetworkFailed);
        }
        if self.remove_upload_task(account, task) {
            return Ok(());
        }
        let mut state = sync::lock(&self.state);
        let created = state
            .created
            .iter()
            .find(|(_, record)| record.task_id == *task)
            .map(|(operation, _)| operation.clone());
        if let Some(operation) = created {
            state.created.remove(&operation);
            return Ok(());
        }
        if fixture_tasks().any(|record| record.account == account && record.task_id == task.0) {
            return Ok(());
        }
        Err(DomainError::TaskNotFound)
    }

    /// BUB-2d: clears every task whose state the scope's phase list covers.
    pub(super) fn clear(
        &self,
        account: &str,
        scope: CloudClearScope,
        delete_files: bool,
    ) -> Result<u32, DomainError> {
        let phases: Vec<String> = scope
            .phases()
            .iter()
            .map(|phase| (*phase).to_owned())
            .collect();
        sync::lock(&self.clear_records).push((phases.clone(), delete_files));
        let wants_completed = scope.phases().contains(&"PHASE_TYPE_COMPLETE");
        let wants_error = scope.phases().contains(&"PHASE_TYPE_ERROR");
        let mut state = sync::lock(&self.state);
        let mut cleared = 0_u32;
        state.created.retain(|_, record| {
            let drop = match record.state {
                CloudTaskState::Completed => wants_completed,
                CloudTaskState::Failed => wants_error,
                _ => wants_completed || wants_error,
            };
            if drop {
                cleared += 1;
            }
            !drop
        });
        let fixture_cleared = fixture_tasks()
            .filter(|record| {
                record.account == account
                    && ((wants_completed && record.state == CloudTaskState::Completed)
                        || (wants_error && record.state == CloudTaskState::Failed))
            })
            .count();
        Ok(cleared + fixture_cleared as u32)
    }
}

impl CloudRemote for FakeCloud {
    fn create_tar_pack<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: &'a TarPackRequest,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarPackReceipt> {
        Box::pin(async move {
            self.creates.fetch_add(1, Relaxed);
            let mut state = sync::lock(&self.state);
            state
                .tar
                .entry(operation.0.clone())
                .or_insert(TarTaskSnapshot {
                    operation_id: operation.clone(),
                    state: TarTaskState::Pending,
                    file_name: (!request.file_name.is_empty()).then(|| request.file_name.clone()),
                    origin_label: request.origin_folder_id.clone(),
                    error_code: None,
                });
            Ok(TarPackReceipt {
                remote_task_id: None,
            })
        })
    }
    fn get_tar_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, TarTaskSnapshot> {
        Box::pin(async move {
            self.gets.fetch_add(1, Relaxed);
            let mut state = sync::lock(&self.state);
            let task = state
                .tar
                .get_mut(&operation.0)
                .ok_or(DomainError::TaskNotFound)?;
            task.state = match task.state {
                TarTaskState::Pending => TarTaskState::Running,
                TarTaskState::Running => TarTaskState::Confirmed,
                value => value,
            };
            Ok(task.clone())
        })
    }
    fn create_task<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: CloudCreateRequest,
    ) -> CloudFuture<'a, CloudReceipt> {
        Box::pin(async move { self.create(request) })
    }

    fn list_tasks<'a>(
        &'a self,
        account: &'a AccountScope,
        request: CloudListRequest,
    ) -> CloudFuture<'a, CloudPage> {
        Box::pin(async move { self.list(account, request) })
    }

    fn get_task<'a>(
        &'a self,
        account: &'a AccountScope,
        task: &'a CloudTaskId,
    ) -> CloudFuture<'a, CloudTaskRecord> {
        Box::pin(async move { self.task(account, task) })
    }

    fn get_task_result<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, CloudTaskResult> {
        Box::pin(async move { self.result(operation) })
    }

    fn remove_task_record<'a>(
        &'a self,
        account: &'a AccountScope,
        task: &'a CloudTaskId,
        delete_files: bool,
    ) -> CloudFuture<'a, ()> {
        Box::pin(async move { self.remove(account, task, delete_files) })
    }

    fn clear_tasks<'a>(
        &'a self,
        account: &'a AccountScope,
        clear: CloudClearRequest,
    ) -> CloudFuture<'a, u32> {
        Box::pin(async move { self.clear(account, clear.scope, clear.delete_files) })
    }

    fn resource_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        _link: &'a str,
    ) -> CloudFuture<'a, ResourceStatus> {
        Box::pin(async move { Ok(*sync::lock(&self.resource_status)) })
    }
}
