//! CLI-R18 organize commands: `OrganizePlan`, `OrganizeRun`, `OrganizeStatus`,
//! `OrganizeStop`, `OrganizeResume`, `OrganizeUndo`.
//! Calls the same `LibraryService` organize methods as `commands/library/organize.rs`
//! (CLI-R13). Enforces B1, CLI-R8, and Ruling 1.

use std::sync::Arc;

use mypikpak_core::{
    drive::{
        DriveService,
        resolve::{PathResolver, ResolveError, ResolvedPath},
    },
    library::{
        LIBRARY_IDLE_KEEP_MS, LIBRARY_ORGANIZE_MAX_PICKED, LIBRARY_ORGANIZE_PAGE_MAX,
        LibraryService, organize::OrganizePlanStart,
    },
    search::SearchService,
};
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow,
        ControlWait, OrganizeRow,
    },
    drive::EntryKind,
    error::DomainError,
    library::{
        OrganizeDecision, OrganizePlanPage, OrganizeProgressEvent, OrganizeReason,
        OrganizeRow as DomainOrganizeRow, OrganizeRunStatus, OrganizeStatusView,
    },
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::wiring::AppState;

use super::super::{
    areas::Call,
    errors::{fixed_error, to_control_error},
    read::{BoxFuture, EventSink, emit_rows_in_chunks},
};

/// Narrow service boundary for CLI organize commands.
pub trait OrganizeContext: Send + Sync {
    /// Resolves work selectors (path, `id:`, or code) to library folder ids in order.
    fn find_works<'a>(
        &'a self,
        call: &'a Call<'_>,
        works: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<String>, ControlError>>;

    /// Resolves the destination folder live (CLI-R9) and verifies it is a folder.
    fn resolve_folder<'a>(
        &'a self,
        call: &'a Call<'_>,
        folder: &'a str,
    ) -> BoxFuture<'a, Result<String, ControlError>>;

    /// Builds an organize plan and returns its summary plus first page.
    fn organize_preview<'a>(
        &'a self,
        call: &'a Call<'_>,
        folder_ids: Vec<String>,
        destination_id: String,
        all_together: bool,
    ) -> BoxFuture<'a, Result<OrganizePlanStart, DomainError>>;

    /// Reads one page of rows from an open organize plan.
    fn organize_plan_page<'a>(
        &'a self,
        call: &'a Call<'_>,
        plan_id: &'a str,
        cursor: Option<&'a str>,
        limit: u32,
    ) -> BoxFuture<'a, Result<OrganizePlanPage, DomainError>>;

    /// Starts executing an open organize plan.
    fn organize_start<'a>(
        &'a self,
        call: &'a Call<'_>,
        plan_id: &'a str,
        selected_rows: Option<Vec<String>>,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>>;

    /// Resolves many entry ids to `/A/B` paths in one index read (L12).
    fn entry_paths<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _ids: Vec<String>,
    ) -> BoxFuture<'a, std::collections::HashMap<String, String>> {
        Box::pin(async { std::collections::HashMap::new() })
    }

    /// Reads the latest organize run status.
    fn organize_status<'a>(
        &'a self,
        call: &'a Call<'_>,
    ) -> BoxFuture<'a, Result<Option<OrganizeStatusView>, DomainError>>;

    /// Requests stopping the active or latest runnable organize job.
    fn organize_stop<'a>(
        &'a self,
        call: &'a Call<'_>,
        run_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<(), DomainError>>;

    /// Resumes the latest stopped or failed organize run.
    fn organize_resume<'a>(
        &'a self,
        call: &'a Call<'_>,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>>;

    /// Undoes the latest organize run.
    fn organize_undo<'a>(
        &'a self,
        call: &'a Call<'_>,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>>;
}

/// Production adapter backed by `AppState` services.
pub struct AppOrganize {
    library: Option<Arc<LibraryService>>,
    drive: Arc<DriveService>,
    search: Arc<SearchService>,
    library_ctx: Arc<super::library::AppLibrary>,
}

impl AppOrganize {
    pub fn from_state(state: &AppState) -> Self {
        Self {
            library: state.library.clone(),
            drive: Arc::clone(&state.drive),
            search: Arc::clone(&state.search),
            library_ctx: Arc::new(super::library::AppLibrary::from_state(state)),
        }
    }

    fn service(&self) -> Result<Arc<LibraryService>, DomainError> {
        self.library
            .clone()
            .ok_or(DomainError::UnsupportedCapability)
    }

    /// Ruling 1: counts active organize runs plus open plans used within `LIBRARY_IDLE_KEEP_MS`.
    // reuse-ignore: CLI control handler/adapter for busy_count; distinct from organize_busy_count
    pub fn busy_count(&self) -> usize {
        self.library.as_ref().map_or(0, |service| {
            service.organize_busy_count(LIBRARY_IDLE_KEEP_MS)
        })
    }
}

impl OrganizeContext for AppOrganize {
    fn find_works<'a>(
        &'a self,
        call: &'a Call<'_>,
        works: &'a [String],
    ) -> super::common::WorkIdsFuture<'a> {
        let ctx = self.library_ctx.as_ref();
        super::library::find_works_boxed(ctx, call, works)
    }

    // reuse-ignore: CLI control handler/adapter for resolve_folder; distinct from resolve_error_to_control
    fn resolve_folder<'a>(
        &'a self,
        call: &'a Call<'_>,
        folder: &'a str,
    ) -> BoxFuture<'a, Result<String, ControlError>> {
        Box::pin(async move {
            let resolver = PathResolver {
                drive: self.drive.as_ref(),
                search: self.search.as_ref(),
            };
            match resolver.for_write(call.session_id, folder).await {
                Ok(ResolvedPath::Entry(entry)) if entry.kind == EntryKind::Folder => Ok(entry.id.0),
                Ok(ResolvedPath::Entry(_)) | Ok(ResolvedPath::Root) => Err(ControlError::new(
                    ControlErrorCode::Usage,
                    "Destination must be a library folder.",
                    "Pass a folder path or id:<id> inside a library root.",
                )),
                Err(ResolveError::InvalidAddress) => Err(fixed_error(ControlErrorCode::Usage)),
                Err(ResolveError::NotFound { .. }) => Err(fixed_error(ControlErrorCode::NotFound)),
                Err(ResolveError::Ambiguous { ids, .. }) => {
                    let joined = ids
                        .iter()
                        .map(|id| id.0.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    Err(ControlError::new(
                        ControlErrorCode::AmbiguousPath,
                        format!("More than one item has this name (ids: {joined})."),
                        "Specify the folder by id:<id>.",
                    ))
                }
                Err(ResolveError::Service(error)) => Err(to_control_error(error)),
            }
        })
    }

    fn organize_preview<'a>(
        &'a self,
        call: &'a Call<'_>,
        folder_ids: Vec<String>,
        destination_id: String,
        all_together: bool,
    ) -> BoxFuture<'a, Result<OrganizePlanStart, DomainError>> {
        Box::pin(async move {
            self.service()?
                .organize_preview(call.session_id, folder_ids, destination_id, all_together)
                .await
        })
    }

    fn organize_plan_page<'a>(
        &'a self,
        call: &'a Call<'_>,
        plan_id: &'a str,
        cursor: Option<&'a str>,
        limit: u32,
    ) -> BoxFuture<'a, Result<OrganizePlanPage, DomainError>> {
        Box::pin(async move {
            self.service()?
                .organize_plan_page(call.session_id, plan_id, cursor, limit)
        })
    }

    fn organize_start<'a>(
        &'a self,
        call: &'a Call<'_>,
        plan_id: &'a str,
        selected_rows: Option<Vec<String>>,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>> {
        Box::pin(async move {
            self.service()?
                .organize_start(call.session_id, plan_id, selected_rows, events)
                .await
        })
    }

    fn entry_paths<'a>(
        &'a self,
        call: &'a Call<'_>,
        ids: Vec<String>,
    ) -> BoxFuture<'a, std::collections::HashMap<String, String>> {
        let search = Arc::clone(&self.search);
        let session_id = call.session_id.to_owned();
        Box::pin(async move {
            let mut unique: Vec<String> = Vec::new();
            for id in ids {
                if !id.is_empty() && !unique.contains(&id) {
                    unique.push(id);
                }
            }
            if unique.is_empty() {
                return std::collections::HashMap::new();
            }
            let Ok(rows) = search.find_rows(&session_id, &unique) else {
                return std::collections::HashMap::new();
            };
            rows.into_iter()
                .map(|row| {
                    let path = crate::wiring::control::paths::label_child_path(
                        &row.location_label,
                        &row.display_name,
                    );
                    (row.entry_id, path)
                })
                .collect()
        })
    }

    fn organize_status<'a>(
        &'a self,
        call: &'a Call<'_>,
    ) -> BoxFuture<'a, Result<Option<OrganizeStatusView>, DomainError>> {
        Box::pin(async move { self.service()?.organize_status(call.session_id) })
    }

    fn organize_stop<'a>(
        &'a self,
        call: &'a Call<'_>,
        run_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<(), DomainError>> {
        let session_id = call.session_id.to_owned();
        let run_id = run_id.map(str::to_owned);
        Box::pin(async move {
            let svc = self.service()?;
            crate::ipc::command::run_blocking(move || {
                svc.organize_stop(&session_id, run_id.as_deref())
            })
            .await
        })
    }

    fn organize_resume<'a>(
        &'a self,
        call: &'a Call<'_>,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>> {
        Box::pin(async move {
            self.service()?
                .organize_resume(call.session_id, events)
                .await
        })
    }

    fn organize_undo<'a>(
        &'a self,
        call: &'a Call<'_>,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>> {
        Box::pin(async move { self.service()?.organize_undo(call.session_id, events).await })
    }
}

/// Dispatches one organize control request.
// reuse-ignore: CLI control handler/adapter for run; distinct from run
pub async fn run(
    ctx: &dyn OrganizeContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    match request {
        ControlRequest::OrganizePlan {
            write,
            works,
            folder,
            all_together,
        } => run_plan(ctx, call, write.dry_run, works, folder, *all_together, sink).await,
        ControlRequest::OrganizeRun {
            write,
            plan,
            rows,
            confirmed,
            wait,
        } => {
            run_start(
                ctx,
                call,
                write.dry_run,
                plan,
                rows.as_deref(),
                *confirmed,
                *wait,
                sink,
            )
            .await
        }
        ControlRequest::OrganizeStatus => run_status(ctx, call, sink).await,
        ControlRequest::OrganizeStop { write } => run_stop(ctx, call, write.dry_run).await,
        ControlRequest::OrganizeResume { write } => run_resume(ctx, call, write.dry_run).await,
        ControlRequest::OrganizeUndo {
            write,
            confirmed,
            wait,
        } => run_undo(ctx, call, write.dry_run, *confirmed, *wait, sink).await,
        _ => (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        ),
    }
}

// reuse-ignore: CLI control handler/adapter for run_plan; distinct from run
async fn run_plan(
    ctx: &dyn OrganizeContext,
    call: &Call<'_>,
    dry_run: bool,
    works: &[String],
    folder: &str,
    all_together: bool,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let folder_ids = match super::common::validate_and_find_works(
        works,
        LIBRARY_ORGANIZE_MAX_PICKED,
        ctx.find_works(call, works),
    )
    .await
    {
        Ok(ids) => ids,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let destination_id = match ctx.resolve_folder(call, folder).await {
        Ok(id) => id,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    if dry_run {
        let mut lookup_ids = folder_ids.clone();
        lookup_ids.push(destination_id.clone());
        let paths = ctx.entry_paths(call, lookup_ids).await;
        let to_path = paths
            .get(&destination_id)
            .cloned()
            .unwrap_or_else(|| destination_id.clone());
        let rows: Vec<ControlRow> = folder_ids
            .iter()
            .map(|id| {
                let from_path = paths.get(id).cloned().unwrap_or_default();
                ControlRow::Organize(OrganizeRow {
                    id: id.clone(),
                    work: id.clone(),
                    from: from_path,
                    to: to_path.clone(),
                    state: "would_plan".into(),
                    reason: None,
                })
            })
            .collect();
        let emitted = emit_rows_in_chunks(rows, sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }
    let plan = match ctx
        .organize_preview(call, folder_ids, destination_id.clone(), all_together)
        .await
    {
        Ok(plan) => plan,
        Err(error) => return (ControlOutcome::Error(map_organize_error(error)), 0),
    };

    let mut raw_rows: Vec<DomainOrganizeRow> = plan.page.rows;
    let mut cursor = plan.page.next_cursor;
    while let Some(next) = cursor {
        let page = match ctx
            .organize_plan_page(call, &plan.plan_id, Some(&next), LIBRARY_ORGANIZE_PAGE_MAX)
            .await
        {
            Ok(page) => page,
            Err(error) => return (ControlOutcome::Error(map_organize_error(error)), 0),
        };
        raw_rows.extend(page.rows);
        cursor = page.next_cursor;
    }

    let mut lookup_ids: Vec<String> = raw_rows
        .iter()
        .filter_map(|row| row.entries.first().map(|entry| entry.parent_id.clone()))
        .collect();
    lookup_ids.push(destination_id.clone());
    let paths = ctx.entry_paths(call, lookup_ids).await;
    let dest_path = paths.get(&destination_id).map(String::as_str);
    let all_rows: Vec<ControlRow> = raw_rows
        .into_iter()
        .map(|row| domain_row_to_control(row, &paths, dest_path))
        .collect();

    let emitted = emit_rows_in_chunks(all_rows, sink).await;
    if dry_run {
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }
    (
        ControlOutcome::Data(ControlData::Job {
            id: plan.plan_id,
            rows: emitted,
            more: false,
        }),
        emitted,
    )
}

#[allow(clippy::too_many_arguments)]
// reuse-ignore: CLI control handler/adapter for run_start; distinct from run
async fn run_start(
    ctx: &dyn OrganizeContext,
    call: &Call<'_>,
    dry_run: bool,
    plan_id: &str,
    selected_rows: Option<&[String]>,
    confirmed: bool,
    wait: ControlWait,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    // CLI-R8: organize run without confirmed does nothing; dry run needs no yes.
    if let Some(outcome) = super::common::require_confirmed(dry_run, confirmed) {
        return (outcome, 0);
    }
    if dry_run {
        let mut raw_rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let page = match ctx
                .organize_plan_page(call, plan_id, cursor.as_deref(), LIBRARY_ORGANIZE_PAGE_MAX)
                .await
            {
                Ok(page) => page,
                Err(error) => return (ControlOutcome::Error(map_organize_error(error)), 0),
            };
            for row in page.rows {
                if selected_rows.is_none_or(|picked| picked.contains(&row.row_id())) {
                    raw_rows.push(row);
                }
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        let lookup_ids: Vec<String> = raw_rows
            .iter()
            .filter_map(|row| row.entries.first().map(|entry| entry.parent_id.clone()))
            .collect();
        let paths = ctx.entry_paths(call, lookup_ids).await;
        let all_rows: Vec<ControlRow> = raw_rows
            .into_iter()
            .map(|row| domain_row_to_control(row, &paths, None))
            .collect();
        let emitted = emit_rows_in_chunks(all_rows, sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }

    let (events_tx, events_rx) = match wait {
        ControlWait::Queued => (None, None),
        ControlWait::Done | ControlWait::Follow => {
            let (tx, rx) = unbounded_channel();
            (Some(tx), Some(rx))
        }
    };
    let run_id = match ctx
        .organize_start(
            call,
            plan_id,
            selected_rows.map(|rows| rows.to_vec()),
            events_tx,
        )
        .await
    {
        Ok(id) => id,
        Err(error) => return (ControlOutcome::Error(map_organize_error(error)), 0),
    };
    let Some(rx) = events_rx else {
        return (
            ControlOutcome::Data(ControlData::Job {
                id: run_id,
                rows: 0,
                more: false,
            }),
            0,
        );
    };
    wait_for_organize_events(ctx, call, rx, run_id, wait == ControlWait::Follow, sink).await
}

// reuse-ignore: CLI control handler/adapter for run_status; distinct from run_star
async fn run_status(
    ctx: &dyn OrganizeContext,
    call: &Call<'_>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let view = match ctx.organize_status(call).await {
        Ok(Some(view)) => view,
        Ok(None) => {
            return (
                ControlOutcome::Data(ControlData::Listed {
                    rows: 0,
                    more: false,
                }),
                0,
            );
        }
        Err(error) => return (ControlOutcome::Error(map_organize_error(error)), 0),
    };
    let dest_paths = ctx
        .entry_paths(call, vec![view.run.destination_id.clone()])
        .await;
    let to = dest_paths
        .get(&view.run.destination_id)
        .cloned()
        .unwrap_or_else(|| view.run.destination_id.clone());
    let mut rows = vec![ControlRow::Organize(OrganizeRow {
        id: view.run.run_id.clone(),
        work: view.run.plan_id.clone(),
        from: String::new(),
        to,
        state: view.run.status.as_str().into(),
        reason: view.run.error_code.clone(),
    })];
    for issue in &view.issues {
        rows.push(ControlRow::Organize(OrganizeRow {
            id: issue.group_key.clone(),
            work: issue.name.clone(),
            from: String::new(),
            to: String::new(),
            state: issue.outcome.as_str().into(),
            reason: Some(issue.reason.clone()),
        }));
    }
    let more = usize::try_from(view.issues_total).unwrap_or(usize::MAX) > view.issues.len();
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more,
        }),
        emitted,
    )
}

async fn run_stop(
    ctx: &dyn OrganizeContext,
    call: &Call<'_>,
    dry_run: bool,
) -> (ControlOutcome, u64) {
    if dry_run {
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: 0,
                dry_run: true,
            }),
            0,
        );
    }
    match ctx.organize_stop(call, None).await {
        Ok(()) => (
            ControlOutcome::Data(ControlData::Written {
                rows: 0,
                dry_run: false,
            }),
            0,
        ),
        Err(error) => (ControlOutcome::Error(map_organize_error(error)), 0),
    }
}

async fn run_resume(
    ctx: &dyn OrganizeContext,
    call: &Call<'_>,
    dry_run: bool,
) -> (ControlOutcome, u64) {
    if dry_run {
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: 0,
                dry_run: true,
            }),
            0,
        );
    }
    match ctx.organize_resume(call, None).await {
        Ok(run_id) => (
            ControlOutcome::Data(ControlData::Job {
                id: run_id,
                rows: 0,
                more: false,
            }),
            0,
        ),
        Err(error) => (ControlOutcome::Error(map_organize_error(error)), 0),
    }
}

// reuse-ignore: CLI control handler/adapter for run_undo; distinct from run
async fn run_undo(
    ctx: &dyn OrganizeContext,
    call: &Call<'_>,
    dry_run: bool,
    confirmed: bool,
    wait: ControlWait,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    // CLI-R8: organize undo without confirmed does nothing; dry run needs no yes.
    if let Some(outcome) = super::common::require_confirmed(dry_run, confirmed) {
        return (outcome, 0);
    }
    if dry_run {
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: 0,
                dry_run: true,
            }),
            0,
        );
    }
    let (events_tx, events_rx) = match wait {
        ControlWait::Queued => (None, None),
        ControlWait::Done | ControlWait::Follow => {
            let (tx, rx) = unbounded_channel();
            (Some(tx), Some(rx))
        }
    };
    let run_id = match ctx.organize_undo(call, events_tx).await {
        Ok(id) => id,
        Err(error) => return (ControlOutcome::Error(map_organize_error(error)), 0),
    };
    let Some(rx) = events_rx else {
        return (
            ControlOutcome::Data(ControlData::Job {
                id: run_id,
                rows: 0,
                more: false,
            }),
            0,
        );
    };
    wait_for_organize_events(ctx, call, rx, run_id, wait == ControlWait::Follow, sink).await
}

// reuse-ignore: CLI control handler/adapter for wait_for_organize_events; distinct from run_star
async fn wait_for_organize_events(
    ctx: &dyn OrganizeContext,
    call: &Call<'_>,
    mut rx: UnboundedReceiver<OrganizeProgressEvent>,
    run_id: String,
    follow: bool,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let mut last: Option<OrganizeProgressEvent> = None;
    while let Some(event) = rx.recv().await {
        if follow {
            let row = ControlRow::Organize(OrganizeRow {
                id: event.run_id.clone(),
                work: event.run_id.clone(),
                from: String::new(),
                to: String::new(),
                state: event.status.as_str().into(),
                reason: event.error_code.clone(),
            });
            let _ = sink.send_changed(row).await;
        }
        let terminal = matches!(
            event.status,
            OrganizeRunStatus::Done
                | OrganizeRunStatus::Failed
                | OrganizeRunStatus::Stopped
                | OrganizeRunStatus::Undone
        );
        last = Some(event);
        if terminal {
            break;
        }
    }
    let Some(final_event) = last else {
        return (
            ControlOutcome::Data(ControlData::Job {
                id: run_id,
                rows: 0,
                more: false,
            }),
            0,
        );
    };
    let done = u64::from(final_event.done);
    if final_event.status == OrganizeRunStatus::Stopped {
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Failed,
                "The run was stopped.",
                "`library organize-resume` goes on.",
            )),
            done,
        );
    }
    if final_event.status == OrganizeRunStatus::Done && final_event.failed > 0 {
        let mut rows = Vec::new();
        if let Ok(Some(view)) = ctx.organize_status(call).await {
            for issue in &view.issues {
                rows.push(ControlRow::Organize(OrganizeRow {
                    id: issue.group_key.clone(),
                    work: issue.name.clone(),
                    from: String::new(),
                    to: String::new(),
                    state: issue.outcome.as_str().into(),
                    reason: Some(issue.reason.clone()),
                }));
            }
        }
        let emitted = emit_rows_in_chunks(rows, sink).await;
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::PartFailed,
                format!("{} items failed during organize.", final_event.failed),
                "Run `library organize-status` to inspect the issues.",
            )),
            emitted.max(done),
        );
    }
    if final_event.status == OrganizeRunStatus::Failed {
        let message = final_event
            .error_code
            .unwrap_or_else(|| "Organize run failed.".into());
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Failed,
                message,
                "Run `library organize-status` to inspect the issues.",
            )),
            done,
        );
    }
    (
        ControlOutcome::Data(ControlData::Job {
            id: final_event.run_id,
            rows: done,
            more: false,
        }),
        done,
    )
}

// reuse-ignore: CLI control handler/adapter for domain_row_to_control; distinct from plan_entries
fn domain_row_to_control(
    row: DomainOrganizeRow,
    paths: &std::collections::HashMap<String, String>,
    dest_path: Option<&str>,
) -> ControlRow {
    let id = row.row_id();
    let work = row.unit_id.unwrap_or_else(|| id.clone());
    let from = row
        .entries
        .first()
        .map(|entry| {
            paths
                .get(&entry.parent_id)
                .cloned()
                .unwrap_or_else(|| entry.parent_id.clone())
        })
        .unwrap_or_default();
    let to = match (dest_path, row.target_folder_name.as_deref()) {
        (Some(base), Some(name)) if !name.is_empty() => {
            crate::wiring::control::paths::join_child_path(base, name)
        }
        (Some(base), _) => base.to_owned(),
        (None, Some(name)) => name.to_owned(),
        (None, None) => String::new(),
    };
    let state = match row.decision {
        OrganizeDecision::Pair => "pair",
        OrganizeDecision::OwnFolder => "own_folder",
        OrganizeDecision::MoveOnly => "move_only",
        OrganizeDecision::LeftOut => "left_out",
    }
    .into();
    let reason = row
        .reason
        .map(|reason| organize_reason_label(reason).into());
    ControlRow::Organize(OrganizeRow {
        id,
        work,
        from,
        to,
        state,
        reason,
    })
}

// reuse-ignore: CLI control handler/adapter for organize_reason_label; distinct from OrganizeReason
fn organize_reason_label(reason: OrganizeReason) -> &'static str {
    match reason {
        OrganizeReason::SeveralUnits => "several_units",
        OrganizeReason::LooseWithoutVideo => "loose_without_video",
        OrganizeReason::SeveralVideosNotParts => "several_videos_not_parts",
        OrganizeReason::NotAllTogether => "not_all_together",
        OrganizeReason::IncompleteIndex => "incomplete_index",
        OrganizeReason::DepthEnded => "depth_ended",
        OrganizeReason::NameTaken => "name_taken",
        OrganizeReason::SameNumberDifferentName => "same_number_different_name",
        OrganizeReason::Changed => "changed",
        OrganizeReason::UnfinishedWrite => "unfinished_write",
        OrganizeReason::NotIndexed => "not_indexed",
        OrganizeReason::Failed => "failed",
        OrganizeReason::Left => "left",
    }
}

fn map_organize_error(error: DomainError) -> ControlError {
    match error {
        DomainError::OperationNotFound => ControlError::new(
            ControlErrorCode::NotFound,
            "This organize plan is no longer open.",
            "Make it again.",
        ),
        other => to_control_error(other),
    }
}

#[cfg(test)]
mod tests;
