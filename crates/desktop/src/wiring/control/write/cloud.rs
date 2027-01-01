//! CLI `add` and `tasks list` commands (CLI-R8, CLI-R9, CLI-R12, CLI-R15, CLI-R17).
//! Validates links offline with `precheck_lines`, never logs or echoes a bad
//! line's text, issues cloud grants before calling `CloudService::create_tasks`,
//! and waits for `ControlWait::Done`/`Follow` via `CloudService::observe_terminal`
//! without polling of its own.

use std::{collections::HashSet, sync::Arc};

use mypikpak_core::{
    cloud::{
        CloudCreateInput, CloudCreateLine, CloudService, LineStatus, LinkInput, precheck_lines,
        state::MAX_CLOUD_LINES,
    },
    drive::{DriveService, resolve::ResolveError},
    search::SearchService,
};
use mypikpak_domain::{
    cloud::{CloudAdmission, CloudTaskId, CloudTaskKind, CloudTaskState},
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow,
        ControlWait, ItemRow, TaskRow,
    },
    error::DomainError,
    limits::CONTROL_LIST_DEFAULT_ROWS,
    settings::{NotificationKind, TerminalEvent},
    transfers::OperationId,
};
use tokio::sync::mpsc;

use crate::{
    platform::pickers::{CloudGrants, ResolvedCloudGrant},
    wiring::{
        AppState,
        control::{
            areas::Call,
            errors::{fixed_error, fixed_message, map_domain_error, to_control_error},
            read::{BoxFuture, EventSink, emit_rows_in_chunks, resolve_error_to_control},
        },
    },
};

const CLI_CLOUD_WINDOW: &str = "cli";

/// One page of cloud tasks and its optional continuation cursor.
pub type TaskPage = (Vec<TaskRow>, Option<String>);

/// Narrow service port for CLI offline tasks so tests run with stand-ins.
pub trait CloudContext: Send + Sync {
    /// Resolves the target drive folder live (CLI-R9).
    fn resolve_folder<'a>(
        &'a self,
        call: &'a Call<'a>,
        folder: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>, ResolveError>>;

    /// Submits validated lines through `CloudGrants` and `CloudService::create_tasks`.
    fn create_tasks<'a>(
        &'a self,
        call: &'a Call<'a>,
        request_id: String,
        target_folder_id: Option<String>,
        lines: Vec<(u32, CloudTaskKind, String)>,
    ) -> BoxFuture<'a, Result<Vec<CloudAdmission>, DomainError>>;

    /// Lists cloud tasks (one page per cursor).
    fn list_tasks<'a>(
        &'a self,
        call: &'a Call<'a>,
        cursor: Option<String>,
    ) -> BoxFuture<'a, Result<TaskPage, DomainError>>;

    /// Subscribes to terminal events from `CloudService::observe_terminal`.
    fn observe_terminal(&self) -> (Vec<TerminalEvent>, mpsc::UnboundedReceiver<TerminalEvent>);
}

/// Production `AppState` adapter for CLI offline tasks.
pub struct AppCloud {
    drive: Arc<DriveService>,
    search: Arc<SearchService>,
    cloud: Arc<CloudService>,
    cloud_grants: Arc<CloudGrants>,
}

impl AppCloud {
    // reuse-ignore: builds the cloud area adapter from AppState Arcs once at pipe start
    pub fn from_state(state: &AppState) -> Self {
        Self {
            drive: Arc::clone(&state.drive),
            search: Arc::clone(&state.search),
            cloud: Arc::clone(&state.cloud),
            cloud_grants: Arc::clone(&state.cloud_grants),
        }
    }
}

impl CloudContext for AppCloud {
    // reuse-ignore: delegates to common::resolve_folder_id and unwraps EntryId to String for CloudContext
    fn resolve_folder<'a>(
        &'a self,
        call: &'a Call<'a>,
        folder: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>, ResolveError>> {
        let fut =
            super::common::resolve_folder_id(&self.drive, &self.search, call.session_id, folder);
        Box::pin(async move { Ok(fut.await?.map(|id| id.0)) })
    }

    // reuse-ignore: CLI control handler/adapter for create_tasks; distinct from validate_create
    fn create_tasks<'a>(
        &'a self,
        call: &'a Call<'a>,
        request_id: String,
        target_folder_id: Option<String>,
        lines: Vec<(u32, CloudTaskKind, String)>,
    ) -> BoxFuture<'a, Result<Vec<CloudAdmission>, DomainError>> {
        let cloud = Arc::clone(&self.cloud);
        let grants = Arc::clone(&self.cloud_grants);
        let session_id = call.session_id.to_owned();
        Box::pin(async move {
            let mut core_lines = Vec::with_capacity(lines.len());
            for (index, kind, raw_text) in lines {
                let token = match kind {
                    CloudTaskKind::Magnet => {
                        grants.issue_magnet(CLI_CLOUD_WINDOW, &session_id, raw_text)
                    }
                    CloudTaskKind::Url => {
                        grants.issue_link(CLI_CLOUD_WINDOW, &session_id, kind, raw_text)
                    }
                    CloudTaskKind::Torrent => return Err(DomainError::InvalidInput),
                };
                let resolved_text = match grants.resolve(&token, CLI_CLOUD_WINDOW, &session_id)? {
                    ResolvedCloudGrant::Magnet { text } | ResolvedCloudGrant::Link { text, .. } => {
                        text
                    }
                    ResolvedCloudGrant::Torrent { .. } => return Err(DomainError::InvalidInput),
                };
                core_lines.push(CloudCreateLine {
                    index,
                    kind,
                    text: Some(resolved_text),
                    torrent_display_name: None,
                    operation_id: OperationId(format!("{request_id}-{index}")),
                });
            }
            cloud
                .create_tasks(
                    &session_id,
                    CloudCreateInput {
                        request_id,
                        target_folder_id,
                        lines: core_lines,
                    },
                )
                .await
        })
    }

    fn list_tasks<'a>(
        &'a self,
        call: &'a Call<'a>,
        cursor: Option<String>,
    ) -> BoxFuture<'a, Result<(Vec<TaskRow>, Option<String>), DomainError>> {
        let cloud = Arc::clone(&self.cloud);
        let session_id = call.session_id.to_owned();
        Box::pin(async move {
            let listing = cloud.list_tasks(&session_id, cursor.as_deref()).await?;
            let rows = listing
                .tasks
                .into_iter()
                .map(|task| TaskRow {
                    id: task.task_id.0,
                    name: task.file_name,
                    state: task.state,
                    size_bytes: task.size_bytes,
                    progress_permille: task.progress_permille,
                    error_code: task.error_code,
                    entry_id: task.file_id,
                })
                .collect();
            Ok((rows, listing.next_cursor))
        })
    }

    fn observe_terminal(&self) -> (Vec<TerminalEvent>, mpsc::UnboundedReceiver<TerminalEvent>) {
        self.cloud.observe_terminal()
    }
}

/// Dispatches `Add` and `TasksList`; any other variant answers `UnknownRequest`.
// reuse-ignore: CLI control handler/adapter for run; distinct from run
pub async fn run(
    ctx: &dyn CloudContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    match request {
        ControlRequest::Add {
            write,
            links,
            folder,
            wait,
        } => {
            run_add(
                ctx,
                call,
                write.request_id.clone(),
                write.dry_run,
                links,
                folder.as_deref(),
                *wait,
                sink,
            )
            .await
        }
        ControlRequest::TasksList { state, limit } => {
            run_tasks_list(ctx, call, *state, *limit, sink).await
        }
        _ => (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
// reuse-ignore: CLI control handler/adapter for run_add; distinct from run_star
async fn run_add(
    ctx: &dyn CloudContext,
    call: &Call<'_>,
    request_id: String,
    dry_run: bool,
    links: &[String],
    folder: Option<&str>,
    wait: ControlWait,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    if links.is_empty() {
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Usage,
                "At least one link or magnet is required.",
                "Pass one or more links or `-` to read from stdin.",
            )),
            0,
        );
    }
    if links.len() > MAX_CLOUD_LINES {
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Usage,
                format!("Too many links (limit {MAX_CLOUD_LINES})."),
                "Split the links into smaller batches.",
            )),
            0,
        );
    }

    let target = match folder {
        Some(path) => match ctx.resolve_folder(call, path).await {
            Ok(id) => id,
            Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
        },
        None => None,
    };

    let inputs: Vec<LinkInput> = links
        .iter()
        .enumerate()
        .map(|(index, text)| LinkInput {
            index: index as u32,
            text: text.clone(),
        })
        .collect();
    let checks = precheck_lines(&inputs, &[]);

    let mut rows = Vec::with_capacity(checks.len());
    let mut valid_lines = Vec::new();
    let mut failed_count = 0usize;
    for (check, raw) in checks.iter().zip(links.iter()) {
        let line_label = format!("line {}", check.index + 1);
        match check.status {
            LineStatus::ValidUrl | LineStatus::ValidMagnet => {
                let kind = check.kind.unwrap_or(CloudTaskKind::Url);
                if dry_run {
                    rows.push(ControlRow::Item(ItemRow {
                        item: line_label,
                        code: None,
                        message: Some(format!("Would add ({}).", check.display_hint)),
                    }));
                }
                valid_lines.push((check.index, kind, raw.trim().to_owned()));
            }
            LineStatus::Empty => {
                failed_count += 1;
                rows.push(ControlRow::Item(ItemRow {
                    item: line_label,
                    code: Some(ControlErrorCode::Usage),
                    message: Some("Empty line.".to_owned()),
                }));
            }
            LineStatus::Duplicate => {
                failed_count += 1;
                rows.push(ControlRow::Item(ItemRow {
                    item: line_label,
                    code: Some(ControlErrorCode::Usage),
                    message: Some("Duplicate link in the same command.".to_owned()),
                }));
            }
            LineStatus::InvalidFormat | LineStatus::Unsupported | LineStatus::TorrentPath => {
                failed_count += 1;
                rows.push(ControlRow::Item(ItemRow {
                    item: line_label,
                    code: Some(ControlErrorCode::Usage),
                    message: Some("Unsupported or invalid link format.".to_owned()),
                }));
            }
        }
    }

    if dry_run {
        let sent = emit_rows_in_chunks(rows, sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: sent,
                dry_run: true,
            }),
            sent,
        );
    }

    if valid_lines.is_empty() {
        let sent = emit_rows_in_chunks(rows, sink).await;
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Usage,
                "No valid links to add.",
                "Fix the reported line numbers and try again.",
            )),
            sent,
        );
    }

    // Subscribe before creating tasks so a task that ends in between is never missed (F12).
    let subscription = (!matches!(wait, ControlWait::Queued)).then(|| ctx.observe_terminal());

    let admissions = match ctx
        .create_tasks(call, request_id, target, valid_lines)
        .await
    {
        Ok(admissions) => admissions,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };

    let mut admitted_ids: Vec<CloudTaskId> = Vec::new();
    let mut unknown_receipts: Vec<String> = Vec::new();
    for admission in &admissions {
        match (&admission.task_id, admission.error) {
            (Some(task_id), None) => {
                admitted_ids.push(task_id.clone());
                rows.push(ControlRow::Task(TaskRow {
                    id: task_id.0.clone(),
                    name: admission.preview.file_name.clone().unwrap_or_default(),
                    state: CloudTaskState::Queued,
                    size_bytes: admission.preview.file_size,
                    progress_permille: 0,
                    error_code: None,
                    entry_id: None,
                }));
            }
            (_, Some(DomainError::OutcomeUnknown)) => {
                failed_count += 1;
                unknown_receipts.push(admission.operation_id.0.clone());
                rows.push(ControlRow::Item(ItemRow {
                    item: admission.operation_id.0.clone(),
                    code: Some(ControlErrorCode::OutcomeUnknown),
                    message: Some(
                        "The outcome is unknown; check offline tasks before trying again."
                            .to_owned(),
                    ),
                }));
            }
            (_, Some(error)) => {
                failed_count += 1;
                let code = map_domain_error(error);
                rows.push(ControlRow::Item(ItemRow {
                    item: admission.operation_id.0.clone(),
                    code: Some(code),
                    message: Some(fixed_message(code).0.to_owned()),
                }));
            }
            (None, None) => {
                failed_count += 1;
                unknown_receipts.push(admission.operation_id.0.clone());
            }
        }
    }

    if !matches!(wait, ControlWait::Queued) && !admitted_ids.is_empty() {
        let _ = emit_rows_in_chunks(rows, sink).await;
        let (baseline, rx) = subscription.unwrap_or_else(|| ctx.observe_terminal());
        return wait_for_cloud_tasks(
            ctx,
            call,
            &admitted_ids,
            wait,
            failed_count > 0,
            baseline,
            rx,
            sink,
        )
        .await;
    }

    let sent = emit_rows_in_chunks(rows, sink).await;
    if !unknown_receipts.is_empty() && admitted_ids.is_empty() {
        let mut error = fixed_error(ControlErrorCode::OutcomeUnknown);
        error.details = unknown_receipts;
        return (ControlOutcome::Error(error), sent);
    }
    if failed_count > 0 && !admitted_ids.is_empty() {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::PartFailed)),
            sent,
        );
    }
    if failed_count > 0 {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Failed)),
            sent,
        );
    }
    (
        ControlOutcome::Data(ControlData::Written {
            rows: sent,
            dry_run: false,
        }),
        sent,
    )
}

#[allow(clippy::too_many_arguments)]
// reuse-ignore: CLI control handler/adapter for wait_for_cloud_tasks; distinct from for_transfers
async fn wait_for_cloud_tasks(
    ctx: &dyn CloudContext,
    call: &Call<'_>,
    ids: &[CloudTaskId],
    wait: ControlWait,
    prior_failures: bool,
    baseline: Vec<TerminalEvent>,
    mut rx: mpsc::UnboundedReceiver<TerminalEvent>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let mut pending: HashSet<String> = ids.iter().map(|id| id.0.clone()).collect();
    let mut any_failed = prior_failures;
    let mut terminal_count = 0u64;

    for event in baseline {
        if pending.remove(&event.task_id) {
            terminal_count += 1;
            if event.kind == NotificationKind::TaskFailed {
                any_failed = true;
            }
        }
    }

    // End wait also when the task list already shows a pending task ended (F12).
    if !pending.is_empty() {
        let mut cursor: Option<String> = None;
        loop {
            let Ok((page, next_cursor)) = ctx.list_tasks(call, cursor).await else {
                break;
            };
            for row in page {
                if pending.contains(&row.id)
                    && matches!(
                        row.state,
                        CloudTaskState::Completed | CloudTaskState::Failed
                    )
                {
                    pending.remove(&row.id);
                    terminal_count += 1;
                    if row.state == CloudTaskState::Failed {
                        any_failed = true;
                    }
                }
            }
            if pending.is_empty() || next_cursor.is_none() {
                break;
            }
            cursor = next_cursor;
        }
    }

    while !pending.is_empty() {
        tokio::select! {
            _ = sink.closed() => {
                return (ControlOutcome::Error(fixed_error(ControlErrorCode::WaitTimeout)), terminal_count);
            }
            maybe_event = rx.recv() => {
                let Some(event) = maybe_event else {
                    return (ControlOutcome::Error(fixed_error(ControlErrorCode::OutcomeUnknown)), terminal_count);
                };
                if pending.remove(&event.task_id) {
                    terminal_count += 1;
                    if event.kind == NotificationKind::TaskFailed {
                        any_failed = true;
                    }
                    if matches!(wait, ControlWait::Follow) {
                        let _ = sink.send_changed(ControlRow::Task(TaskRow {
                            id: event.task_id,
                            name: String::new(),
                            state: if event.kind == NotificationKind::TaskCompleted {
                                CloudTaskState::Completed
                            } else {
                                CloudTaskState::Failed
                            },
                            size_bytes: None,
                            progress_permille: if event.kind == NotificationKind::TaskCompleted {
                                1000
                            } else {
                                0
                            },
                            error_code: None,
                            entry_id: None,
                        })).await;
                    }
                }
            }
        }
    }

    // Fetch final rows so completed tasks carry `entry_id` (CLI-R17).
    let wanted: HashSet<String> = ids.iter().map(|id| id.0.clone()).collect();
    let mut final_rows = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let Ok((page, next_cursor)) = ctx.list_tasks(call, cursor).await else {
            break;
        };
        for row in page {
            if wanted.contains(&row.id) {
                if row.state == CloudTaskState::Failed {
                    any_failed = true;
                }
                final_rows.push(ControlRow::Task(row));
            }
        }
        if next_cursor.is_none() || final_rows.len() >= wanted.len() {
            break;
        }
        cursor = next_cursor;
    }

    let sent = if final_rows.is_empty() {
        terminal_count
    } else {
        emit_rows_in_chunks(final_rows, sink).await
    };

    if any_failed {
        (
            ControlOutcome::Error(fixed_error(ControlErrorCode::PartFailed)),
            sent,
        )
    } else {
        (
            ControlOutcome::Data(ControlData::Written {
                rows: sent,
                dry_run: false,
            }),
            sent,
        )
    }
}

// reuse-ignore: CLI control handler/adapter for run_tasks_list; distinct from run
async fn run_tasks_list(
    ctx: &dyn CloudContext,
    call: &Call<'_>,
    state: Option<CloudTaskState>,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let max_rows = limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let mut collected = Vec::new();
    let mut cursor: Option<String> = None;
    let mut more = false;

    loop {
        let (page, next_cursor) = match ctx.list_tasks(call, cursor).await {
            Ok(result) => result,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        for row in page {
            if state.is_some_and(|wanted| row.state != wanted) {
                continue;
            }
            if collected.len() >= max_rows {
                more = true;
                break;
            }
            collected.push(ControlRow::Task(row));
        }
        if more || next_cursor.is_none() {
            break;
        }
        cursor = next_cursor;
    }

    let sent = emit_rows_in_chunks(collected, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed { rows: sent, more }),
        sent,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiring::control::{AnswerStore, ControlGauge, read::NoopSink};
    use mypikpak_core::tasks::{TaskRegistry, TaskScope};
    use mypikpak_domain::{
        cloud::CloudTaskPreview, control::ControlWrite, settings::TerminalSource,
    };
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    use super::super::common::CollectingSink;

    struct StandInCloud {
        create_calls: AtomicUsize,
        tasks: Mutex<Vec<TaskRow>>,
        terminal_tx: Mutex<Option<mpsc::UnboundedSender<TerminalEvent>>>,
        baseline: Mutex<Vec<TerminalEvent>>,
    }

    impl StandInCloud {
        fn new() -> Self {
            Self {
                create_calls: AtomicUsize::new(0),
                tasks: Mutex::new(Vec::new()),
                terminal_tx: Mutex::new(None),
                baseline: Mutex::new(Vec::new()),
            }
        }
    }

    impl CloudContext for StandInCloud {
        fn resolve_folder<'a>(
            &'a self,
            _call: &'a Call<'a>,
            _folder: &'a str,
        ) -> BoxFuture<'a, Result<Option<String>, ResolveError>> {
            Box::pin(async { Ok(None) })
        }

        fn create_tasks<'a>(
            &'a self,
            _call: &'a Call<'a>,
            _request_id: String,
            _target_folder_id: Option<String>,
            lines: Vec<(u32, CloudTaskKind, String)>,
        ) -> BoxFuture<'a, Result<Vec<CloudAdmission>, DomainError>> {
            self.create_calls.fetch_add(1, Ordering::AcqRel);
            let admissions = lines
                .into_iter()
                .map(|(index, _, _)| CloudAdmission {
                    operation_id: OperationId(format!("op-{index}")),
                    task_id: Some(CloudTaskId(format!("task-{index}"))),
                    error: None,
                    preview: CloudTaskPreview::default(),
                })
                .collect();
            Box::pin(async move { Ok(admissions) })
        }

        fn list_tasks<'a>(
            &'a self,
            _call: &'a Call<'a>,
            _cursor: Option<String>,
        ) -> BoxFuture<'a, Result<(Vec<TaskRow>, Option<String>), DomainError>> {
            let tasks = self.tasks.lock().unwrap().clone();
            Box::pin(async move { Ok((tasks, None)) })
        }

        fn observe_terminal(&self) -> (Vec<TerminalEvent>, mpsc::UnboundedReceiver<TerminalEvent>) {
            let (tx, rx) = mpsc::unbounded_channel();
            *self.terminal_tx.lock().unwrap() = Some(tx);
            let baseline = self.baseline.lock().unwrap().clone();
            (baseline, rx)
        }
    }

    #[tokio::test]
    async fn cli_add_a_bad_line_is_told_by_its_number() {
        let ctx = StandInCloud::new();
        let call = Call {
            session_id: "s-1",
            account_scope: "acct-1",
        };
        let secret_bad_line = "not-a-valid-secret-token-xyz";
        let request = ControlRequest::Add {
            write: ControlWrite {
                request_id: "req-add-bad".into(),
                dry_run: false,
            },
            links: vec![
                "https://example.com/file.bin".into(),
                secret_bad_line.into(),
            ],
            folder: None,
            wait: ControlWait::Queued,
        };
        let mut sink = CollectingSink::new();
        let (outcome, _) = run(&ctx, &call, &request, &mut sink).await;
        match outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::PartFailed);
            }
            ControlOutcome::Data(_) => panic!("expected part_failed"),
        }
        let bad_row = sink
            .rows
            .iter()
            .find_map(|row| match row {
                ControlRow::Item(item) if item.code == Some(ControlErrorCode::Usage) => Some(item),
                _ => None,
            })
            .expect("bad line item row");
        assert_eq!(bad_row.item, "line 2");
        assert!(!bad_row.item.contains(secret_bad_line));
        assert!(
            !bad_row
                .message
                .as_deref()
                .unwrap_or_default()
                .contains(secret_bad_line)
        );
    }

    #[tokio::test]
    async fn cli_add_the_same_request_twice_makes_one_task() {
        let ctx = Arc::new(StandInCloud::new());
        let store = AnswerStore::with_limits(std::time::Duration::from_secs(60), 16);
        let registry = TaskRegistry::new();
        let gauge = ControlGauge::new();
        let request = ControlRequest::Add {
            write: ControlWrite {
                request_id: "req-add-once".into(),
                dry_run: false,
            },
            links: vec!["magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into()],
            folder: None,
            wait: ControlWait::Queued,
        };

        let ctx_a = Arc::clone(&ctx);
        let req_a = request.clone();
        let mut sink_a = NoopSink;
        let first = store
            .execute_write(
                Some("acct-1".into()),
                "req-add-once".into(),
                req_a.clone(),
                &registry,
                TaskScope::named("test.add.once"),
                &gauge,
                &mut sink_a,
                move |mut sink| async move {
                    let call = Call {
                        session_id: "s-1",
                        account_scope: "acct-1",
                    };
                    let (outcome, _) = run(ctx_a.as_ref(), &call, &req_a, &mut sink).await;
                    mypikpak_domain::control::ControlReply {
                        account: Some("acct-1".into()),
                        outcome,
                    }
                },
            )
            .await;

        let ctx_b = Arc::clone(&ctx);
        let req_b = request.clone();
        let mut sink_b = NoopSink;
        let second = store
            .execute_write(
                Some("acct-1".into()),
                "req-add-once".into(),
                req_b.clone(),
                &registry,
                TaskScope::named("test.add.once"),
                &gauge,
                &mut sink_b,
                move |mut sink| async move {
                    let call = Call {
                        session_id: "s-1",
                        account_scope: "acct-1",
                    };
                    let (outcome, _) = run(ctx_b.as_ref(), &call, &req_b, &mut sink).await;
                    mypikpak_domain::control::ControlReply {
                        account: Some("acct-1".into()),
                        outcome,
                    }
                },
            )
            .await;

        assert_eq!(first, second);
        assert_eq!(ctx.create_calls.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn cli_r17_the_finished_row_names_the_drive_item() {
        let ctx = StandInCloud::new();
        ctx.baseline.lock().unwrap().push(TerminalEvent {
            task_id: "task-0".into(),
            kind: NotificationKind::TaskCompleted,
            revision: 1,
            source: TerminalSource::Cloud,
            files_done: 1,
            files_failed: 0,
        });
        ctx.tasks.lock().unwrap().push(TaskRow {
            id: "task-0".into(),
            name: "movie.mkv".into(),
            state: CloudTaskState::Completed,
            size_bytes: Some(1024),
            progress_permille: 1000,
            error_code: None,
            entry_id: Some("entry-drive-42".into()),
        });
        let call = Call {
            session_id: "s-1",
            account_scope: "acct-1",
        };
        let request = ControlRequest::Add {
            write: ControlWrite {
                request_id: "req-add-done".into(),
                dry_run: false,
            },
            links: vec!["https://example.com/movie.mkv".into()],
            folder: None,
            wait: ControlWait::Done,
        };
        let mut sink = CollectingSink::new();
        let (outcome, _) = run(&ctx, &call, &request, &mut sink).await;
        assert!(matches!(
            outcome,
            ControlOutcome::Data(ControlData::Written { dry_run: false, .. })
        ));
        let finished = sink
            .rows
            .iter()
            .find_map(|row| match row {
                ControlRow::Task(task) if task.state == CloudTaskState::Completed => Some(task),
                _ => None,
            })
            .expect("completed task row");
        assert_eq!(finished.entry_id.as_deref(), Some("entry-drive-42"));
    }
}
