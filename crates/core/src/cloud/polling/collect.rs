//! One shared polling tick: provider collection and publish of the result.

use std::collections::{HashMap, HashSet};

use std::sync::Arc;

use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskRecord, CloudTaskState, TarTaskSnapshot, TarTaskState},
    error::DomainError,
    session::AccountScope,
    transfers::OperationId,
};
use tokio::{sync::Semaphore, task::JoinSet};

use crate::ledger::{OperationKind, SubmissionStatus};

use crate::cloud::ports::{CloudListRequest, CloudListScope};

use crate::cloud::runtime::{Collected, send_snapshot};
use crate::cloud::service::CloudService;

use crate::cloud::state::{
    MAX_LIST_PAGES, POLL_INTERVAL_MS, TAR_STATUS_CONCURRENCY, count_resolved, display_label,
    stable_code, view_of,
};
use crate::cloud::views::{CloudTaskView, TAR_STATUS_OPERATION};

impl CloudService {
    pub(in crate::cloud) async fn collect(
        &self,
        expected: &str,
        epoch: u64,
    ) -> Result<Collected, DomainError> {
        let remote = self.cloud_remote()?;
        let account = self.account(expected, epoch)?;
        let mut active_records = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen = HashSet::new();
        let mut finished = false;
        for _ in 0..MAX_LIST_PAGES {
            self.fence(expected, epoch)?;
            let page = remote
                .list_tasks(
                    &account,
                    CloudListRequest {
                        scope: CloudListScope::Active,
                        cursor: cursor.clone(),
                    },
                )
                .await?;
            self.fence(expected, epoch)?;
            active_records.extend(page.tasks);
            match page.next_cursor {
                None => {
                    finished = true;
                    break;
                }
                Some(token) => {
                    if !seen.insert(token.clone()) {
                        return Err(DomainError::PaginationLimit);
                    }
                    cursor = Some(token);
                }
            }
        }
        if !finished {
            return Err(DomainError::PaginationLimit);
        }
        let (previous_active, previous_unresolved, previous_tar) = {
            let inner = crate::shared::sync::lock(&self.inner);
            match inner
                .runtime
                .as_ref()
                .filter(|runtime| runtime.session_id == expected)
            {
                Some(runtime) => (
                    runtime.active.clone(),
                    runtime.unresolved.clone(),
                    runtime.tar_tasks.clone(),
                ),
                None => (Vec::new(), Vec::new(), Vec::new()),
            }
        };
        let fresh: HashMap<CloudTaskId, CloudTaskRecord> = active_records
            .into_iter()
            .map(|record| (record.task_id.clone(), record))
            .collect();
        let mut resolved_completed = 0;
        let mut resolved_failed = 0;
        let mut newly_terminal = Vec::new();
        let mut unresolved = Vec::new();
        let mut lookup = Vec::new();
        let mut candidates: Vec<CloudTaskView> = previous_active
            .into_iter()
            .filter(|task| !fresh.contains_key(&task.task_id))
            .collect();
        candidates.extend(
            previous_unresolved
                .into_iter()
                .filter(|task| !fresh.contains_key(&task.task_id)),
        );
        let mut seen_candidates = HashSet::new();
        for task in candidates {
            if !seen_candidates.insert(task.task_id.clone()) {
                continue;
            }
            self.fence(expected, epoch)?;
            let probed = remote.get_task(&account, &task.task_id).await;
            self.fence(expected, epoch)?;
            match probed {
                Ok(record) if record.state.is_active() => {
                    unresolved.push(task);
                    let _ = record;
                }
                Ok(record) => {
                    count_resolved(&record.state, &mut resolved_completed, &mut resolved_failed);
                    match record.state {
                        CloudTaskState::Completed => newly_terminal.push((
                            task.task_id.0.clone(),
                            mypikpak_domain::settings::NotificationKind::TaskCompleted,
                        )),
                        CloudTaskState::Failed => newly_terminal.push((
                            task.task_id.0.clone(),
                            mypikpak_domain::settings::NotificationKind::TaskFailed,
                        )),
                        _ => {}
                    }
                }
                Err(DomainError::TaskNotFound) => lookup.push(task),
                Err(error) => {
                    let mut task = task;
                    task.error_code = Some(stable_code(error).into());
                    unresolved.push(task);
                }
            }
        }
        if !lookup.is_empty() {
            let found = self
                .completed_lookup(expected, epoch, &account, &lookup)
                .await;
            for task in lookup {
                match found.get(&task.task_id) {
                    Some(state) => {
                        count_resolved(state, &mut resolved_completed, &mut resolved_failed);
                        match state {
                            CloudTaskState::Completed => newly_terminal.push((
                                task.task_id.0.clone(),
                                mypikpak_domain::settings::NotificationKind::TaskCompleted,
                            )),
                            CloudTaskState::Failed => newly_terminal.push((
                                task.task_id.0.clone(),
                                mypikpak_domain::settings::NotificationKind::TaskFailed,
                            )),
                            _ => {}
                        }
                    }
                    None => {
                        let mut task = task;
                        task.state = CloudTaskState::OutcomeUnknown;
                        task.error_code = Some("task_not_found".into());
                        unresolved.push(task);
                    }
                }
            }
        }
        let mut active: Vec<CloudTaskView> = fresh
            .values()
            .filter(|record| record.state.is_active())
            .cloned()
            .map(view_of)
            .collect();
        active.sort_by(|a, b| a.task_id.0.cmp(&b.task_id.0));
        unresolved.retain(|task| !fresh.contains_key(&task.task_id));
        unresolved.sort_by(|a, b| a.task_id.0.cmp(&b.task_id.0));
        let tar_allowed = self
            .capability
            .require_enabled(TAR_STATUS_OPERATION)
            .is_ok();
        let mut tar_slots = vec![None; previous_tar.len()];
        let mut join_set = JoinSet::new();
        let semaphore = Arc::new(Semaphore::new(TAR_STATUS_CONCURRENCY));
        for (index, task) in previous_tar.into_iter().enumerate() {
            if matches!(task.state, TarTaskState::Confirmed | TarTaskState::Failed) || !tar_allowed
            {
                tar_slots[index] = Some(task);
                continue;
            }
            let semaphore = Arc::clone(&semaphore);
            let remote = Arc::clone(&remote);
            let account = account.clone();
            crate::shared::tasks::join_spawn(&mut join_set, async move {
                let _permit = semaphore.acquire_owned().await.ok();
                let res = remote.get_tar_status(&account, &task.operation_id).await;
                (index, task, res)
            });
        }
        while let Some(joined) = join_set.join_next().await {
            let Ok((index, task, res)) = joined else {
                continue;
            };
            let next = match res {
                Ok(raw) if raw.operation_id == task.operation_id => {
                    if matches!(raw.state, TarTaskState::Confirmed | TarTaskState::Failed) {
                        self.persist_tar_terminal(&account, &task.operation_id, raw.state)
                            .await?;
                    }
                    TarTaskSnapshot {
                        operation_id: task.operation_id,
                        state: raw.state,
                        file_name: raw
                            .file_name
                            .as_deref()
                            .and_then(display_label)
                            .or(task.file_name),
                        origin_label: raw.origin_label.as_deref().and_then(display_label),
                        error_code: raw
                            .error_code
                            .as_deref()
                            .filter(|code| matches!(*code, "tar_rejected" | "tar_pack_failed"))
                            .map(str::to_owned)
                            .or_else(|| raw.error_code.map(|_| "tar_pack_failed".into())),
                    }
                }
                Ok(_) => TarTaskSnapshot {
                    state: TarTaskState::OutcomeUnknown,
                    error_code: Some("tar_pack_failed".into()),
                    ..task
                },
                Err(_) => task,
            };
            tar_slots[index] = Some(next);
        }
        let tar_tasks: Vec<TarTaskSnapshot> = tar_slots.into_iter().flatten().collect();
        Ok(Collected {
            active,
            unresolved,
            resolved_completed,
            resolved_failed,
            tar_tasks,
            newly_terminal,
        })
    }

    pub(in crate::cloud) async fn persist_tar_terminal(
        &self,
        account: &AccountScope,
        operation_id: &OperationId,
        state: TarTaskState,
    ) -> Result<(), DomainError> {
        let ledger = self.ledger()?;
        let account = account.clone();
        let operation_id = operation_id.clone();
        let Some(mut row) = Self::ledger_call(&ledger, move |store| {
            store.get_operation(&account, &operation_id)
        })
        .await?
        else {
            return Err(DomainError::TarOperationNotFound);
        };
        if row.kind != OperationKind::Cloud || row.key != "tar:pack" {
            return Err(DomainError::TarOperationNamespaceMismatch);
        }
        let previous = row.status;
        if matches!(
            previous,
            SubmissionStatus::Pending | SubmissionStatus::OutcomeUnknown
        ) {
            row.status = if state == TarTaskState::Confirmed {
                SubmissionStatus::Confirmed
            } else {
                SubmissionStatus::Failed
            };
            row.updated_at = self.clock.now_ms();
            self.commit_row(&ledger, row, previous, 0).await?;
        }
        Ok(())
    }

    pub(in crate::cloud) async fn completed_lookup(
        &self,
        expected: &str,
        epoch: u64,
        account: &AccountScope,
        wanted: &[CloudTaskView],
    ) -> HashMap<CloudTaskId, CloudTaskState> {
        let Ok(remote) = self.cloud_remote() else {
            return HashMap::new();
        };
        let mut found = HashMap::new();
        let mut cursor: Option<String> = None;
        let mut seen = HashSet::new();
        for _ in 0..MAX_LIST_PAGES {
            if self.fence(expected, epoch).is_err() {
                break;
            }
            let page = match remote
                .list_tasks(
                    account,
                    CloudListRequest {
                        scope: CloudListScope::Completed,
                        cursor: cursor.clone(),
                    },
                )
                .await
            {
                Ok(page) => page,
                Err(_) => break,
            };
            if self.fence(expected, epoch).is_err() {
                break;
            }
            for record in page.tasks {
                if wanted.iter().any(|task| task.task_id == record.task_id) {
                    found.insert(record.task_id.clone(), record.state);
                }
            }
            match page.next_cursor {
                None => break,
                Some(token) => {
                    if !seen.insert(token.clone()) {
                        break;
                    }
                    cursor = Some(token);
                }
            }
        }
        found
    }

    pub(in crate::cloud) fn publish(
        &self,
        expected: &str,
        epoch: u64,
        generation: u64,
        result: Result<Collected, DomainError>,
    ) -> Result<(), DomainError> {
        let mut inner = crate::shared::sync::lock(&self.inner);
        let mut pending_terminal = Vec::new();
        let mut active_ids = Vec::new();
        let mut result_error = None;
        {
            let Some(runtime) = inner.runtime.as_mut().filter(|runtime| {
                runtime.session_id == expected
                    && runtime.epoch == epoch
                    && runtime.generation == generation
            }) else {
                return Ok(());
            };
            match result {
                Ok(collected) => {
                    runtime.unavailable = false;
                    active_ids.extend(
                        collected
                            .active
                            .iter()
                            .chain(collected.unresolved.iter())
                            .map(|t| t.task_id.0.clone()),
                    );
                    runtime.total_bytes = collected
                        .active
                        .iter()
                        .filter_map(|task| task.size_bytes)
                        .sum();
                    runtime.transferred_bytes = collected
                        .active
                        .iter()
                        .filter_map(|task| {
                            task.size_bytes.map(|size| {
                                size.saturating_mul(u64::from(task.progress_permille)) / 1000
                            })
                        })
                        .sum();
                    runtime.active = collected.active;
                    runtime.unresolved = collected.unresolved;
                    runtime.tar_tasks = collected.tar_tasks;
                    pending_terminal = collected.newly_terminal;
                    runtime.completed_count = runtime
                        .completed_count
                        .saturating_add(collected.resolved_completed);
                    runtime.failed_count = runtime
                        .failed_count
                        .saturating_add(collected.resolved_failed);
                }
                Err(error) => {
                    if error == DomainError::SessionChanged {
                        return Ok(());
                    }
                    runtime.unavailable = true;
                    result_error = Some(error);
                }
            }
            runtime.revision += 1;
            let snapshot = runtime.snapshot();
            send_snapshot(runtime, snapshot);
        }
        for active_id in active_ids {
            inner.last_notified_terminal.remove(&active_id);
        }
        for (task_id, kind) in pending_terminal {
            crate::cloud::runtime::emit_terminal(&mut inner, task_id, kind);
        }
        result_error.map_or(Ok(()), Err)
    }

    pub(in crate::cloud) fn spawn_loop(self: &Arc<Self>, expected: String) {
        let service = self.clone();
        self.tasks.spawn_poller(
            "cloud.poll",
            crate::shared::tasks::TaskScope::named(format!("cloud-poll:{expected}")),
            crate::shared::tasks::PollSpec::new(0),
            move |_poll| {
                let service = service.clone();
                let expected = expected.clone();
                async move {
                    let (generation, deadline) = {
                        let mut inner = crate::shared::sync::lock(&service.inner);
                        let window_active = inner.window_active;
                        let Some(runtime) = inner
                            .runtime
                            .as_mut()
                            .filter(|runtime| runtime.session_id == expected)
                        else {
                            return crate::shared::tasks::PollTick::Stop;
                        };
                        if !window_active
                            || !runtime.polling
                            || runtime.subscribers.is_empty()
                            || !runtime.has_non_terminal()
                        {
                            runtime.loop_running = false;
                            return crate::shared::tasks::PollTick::Stop;
                        }
                        (runtime.generation, runtime.next_tick_ms)
                    };
                    if service.clock.sleep_until(deadline).await.is_err() {
                        service.stop_poll_loop(&expected);
                        return crate::shared::tasks::PollTick::Stop;
                    }
                    {
                        // The window may have blurred while asleep; a skipped
                        // tick must not cost a request (PERF-F09).
                        let mut inner = crate::shared::sync::lock(&service.inner);
                        let window_active = inner.window_active;
                        let Some(runtime) = inner
                            .runtime
                            .as_mut()
                            .filter(|runtime| runtime.session_id == expected)
                        else {
                            return crate::shared::tasks::PollTick::Stop;
                        };
                        if !window_active
                            || !runtime.polling
                            || runtime.subscribers.is_empty()
                            || !runtime.has_non_terminal()
                        {
                            runtime.loop_running = false;
                            return crate::shared::tasks::PollTick::Stop;
                        }
                    }
                    if matches!(
                        service.refresh(&expected).await,
                        Err(DomainError::SessionChanged)
                    ) {
                        service.stop_poll_loop(&expected);
                        return crate::shared::tasks::PollTick::Stop;
                    }
                    {
                        let mut inner = crate::shared::sync::lock(&service.inner);
                        let window_active = inner.window_active;
                        let Some(runtime) = inner.runtime.as_mut().filter(|runtime| {
                            runtime.session_id == expected && runtime.generation == generation
                        }) else {
                            return crate::shared::tasks::PollTick::Stop;
                        };
                        if !window_active
                            || !runtime.polling
                            || runtime.subscribers.is_empty()
                            || !runtime.has_non_terminal()
                        {
                            runtime.loop_running = false;
                            return crate::shared::tasks::PollTick::Stop;
                        }
                        runtime.next_tick_ms =
                            service.clock.now_ms().saturating_add(POLL_INTERVAL_MS);
                    }
                    tokio::task::yield_now().await;
                    crate::shared::tasks::PollTick::Idle
                }
            },
        );
    }

    fn stop_poll_loop(&self, expected: &str) {
        let mut inner = crate::shared::sync::lock(&self.inner);
        if let Some(runtime) = inner
            .runtime
            .as_mut()
            .filter(|runtime| runtime.session_id == expected)
        {
            runtime.loop_running = false;
        }
    }
}
