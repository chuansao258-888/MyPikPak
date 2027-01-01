//! CLI-R18 scrape commands: `ScrapePreview`, `ScrapeResults`, `ScrapeChoose`, `ScrapeApply`.
//! Calls the same `LibraryService` preview and commit paths as `commands/library/scrape.rs`
//! (CLI-R13). Enforces B1, B2, B8, B14, and Rulings 1 & 2.

use std::sync::Arc;

use mypikpak_core::{
    library::{
        LIBRARY_IDLE_KEEP_MS, LIBRARY_SCRAPE_JOB_MAX_FOLDERS, LIBRARY_SCRAPE_MAX_FOLDERS,
        LibraryService, PreviewQueue, ScrapeJobEvent, ScrapeJobStart, ScrapeResultsPage,
        ScrapeStatus,
    },
    tasks::TaskRegistry,
};
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow,
        ControlWait, ItemRow, ScrapeCandidate as ControlScrapeCandidate, ScrapeRow,
    },
    error::DomainError,
    library::{
        ScrapeCandidate, ScrapeOutcome, ScrapeProgressEvent, ScrapeSourceKind, WriteOp,
        WriteOpStep, WriteProgressEvent,
    },
    limits::CONTROL_LIST_DEFAULT_ROWS,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::wiring::{AppState, library::ScrapeRuntime};

use super::super::{
    areas::Call,
    errors::{fixed_error, to_control_error},
    read::{BoxFuture, EventSink, emit_rows_in_chunks},
};

/// Narrow service boundary for CLI scrape commands.
pub trait ScrapeContext: Send + Sync {
    /// Resolves work selectors (path, `id:`, or code) to library folder ids in order.
    fn find_works<'a>(
        &'a self,
        call: &'a Call<'_>,
        works: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<String>, ControlError>>;

    /// Starts an exclusive CLI preview job (B8: returns `RequestConflict` if any job is open).
    // reuse-ignore: CLI control handler/adapter for preview_start_cli; distinct from preview_ordered_cli
    fn preview_start_cli<'a>(
        &'a self,
        call: &'a Call<'_>,
        request_id: &'a str,
        folder_ids: Vec<String>,
        events: UnboundedSender<ScrapeJobEvent>,
    ) -> BoxFuture<'a, Result<ScrapeJobStart, DomainError>>;

    /// Reads the status of an open preview job (or the current one when `job` is `None`).
    fn preview_status<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ScrapeStatus, DomainError>>;

    /// Reads one page of results from an open preview job.
    fn preview_results<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: &'a str,
        cursor: Option<&'a str>,
        limit: u32,
    ) -> BoxFuture<'a, Result<ScrapeResultsPage, DomainError>>;

    /// Selects a candidate for one ambiguous work in an open preview job.
    fn choose<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: &'a str,
        folder_id: &'a str,
        candidate_id: &'a str,
    ) -> BoxFuture<'a, Result<(), DomainError>>;

    /// Returns folder ids that currently have a `Matched` outcome in `job`.
    fn matched_ids<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: &'a str,
    ) -> BoxFuture<'a, Result<Vec<String>, DomainError>>;

    /// Writes matched scrape results through the same `LibraryService::commit` path as the page.
    fn commit<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: &'a str,
        folder_ids: &'a [String],
        overwrite_cover: bool,
        with_subtitles: bool,
        events: UnboundedSender<WriteProgressEvent>,
    ) -> BoxFuture<'a, Result<Vec<String>, DomainError>>;

    /// Spawns `commit` in the background for `ControlWait::Queued`.
    fn spawn_commit<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: String,
        folder_ids: Vec<String>,
        overwrite_cover: bool,
        with_subtitles: bool,
    ) -> BoxFuture<'a, Result<(), DomainError>>;

    /// Lists incomplete operations currently waiting in the write queue.
    fn write_ops_list<'a>(
        &'a self,
        call: &'a Call<'_>,
    ) -> BoxFuture<'a, Result<Vec<WriteOp>, DomainError>>;
}

/// Production adapter backed by `AppState` services.
pub struct AppScrape {
    library: Option<Arc<LibraryService>>,
    scrape: Option<ScrapeRuntime>,
    library_ctx: Arc<super::library::AppLibrary>,
    tasks: TaskRegistry,
}

impl AppScrape {
    pub fn from_state(state: &AppState) -> Self {
        Self {
            library: state.library.clone(),
            scrape: state.scrape.clone(),
            library_ctx: Arc::new(super::library::AppLibrary::from_state(state)),
            tasks: state.tasks.clone(),
        }
    }

    fn service(&self) -> Result<Arc<LibraryService>, DomainError> {
        self.library
            .clone()
            .ok_or(DomainError::UnsupportedCapability)
    }

    fn queue(&self) -> Result<Arc<PreviewQueue>, DomainError> {
        self.scrape
            .as_ref()
            .map(|runtime| Arc::clone(&runtime.queue))
            .ok_or(DomainError::UnsupportedCapability)
    }

    /// Ruling 1: non-zero while an open scrape preview was used within `LIBRARY_IDLE_KEEP_MS`.
    // reuse-ignore: CLI control handler/adapter for busy_count; distinct from preview_busy_count
    pub fn busy_count(&self) -> usize {
        self.library.as_ref().map_or(0, |service| {
            service.preview_busy_count(LIBRARY_IDLE_KEEP_MS)
        })
    }
}

impl ScrapeContext for AppScrape {
    fn find_works<'a>(
        &'a self,
        call: &'a Call<'_>,
        works: &'a [String],
    ) -> super::common::WorkIdsFuture<'a> {
        super::library::find_works_boxed(self.library_ctx.as_ref(), call, works)
    }

    // reuse-ignore: CLI control handler/adapter for preview_start_cli; distinct from preview_ordered_cli
    fn preview_start_cli<'a>(
        &'a self,
        call: &'a Call<'_>,
        request_id: &'a str,
        folder_ids: Vec<String>,
        events: UnboundedSender<ScrapeJobEvent>,
    ) -> BoxFuture<'a, Result<ScrapeJobStart, DomainError>> {
        Box::pin(async move {
            let service = self.service()?;
            let queue = self.queue()?;
            service.preview_ordered_cli(call.session_id, request_id, folder_ids, queue, events)
        })
    }

    fn preview_status<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ScrapeStatus, DomainError>> {
        Box::pin(async move { self.service()?.preview_status(call.session_id, job) })
    }

    fn preview_results<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: &'a str,
        cursor: Option<&'a str>,
        limit: u32,
    ) -> BoxFuture<'a, Result<ScrapeResultsPage, DomainError>> {
        Box::pin(async move {
            self.service()?
                .preview_results(call.session_id, job, cursor, limit)
        })
    }

    fn choose<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: &'a str,
        folder_id: &'a str,
        candidate_id: &'a str,
    ) -> BoxFuture<'a, Result<(), DomainError>> {
        Box::pin(async move {
            self.service()?
                .choose(call.session_id, job, folder_id, candidate_id)
        })
    }

    fn matched_ids<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: &'a str,
    ) -> BoxFuture<'a, Result<Vec<String>, DomainError>> {
        Box::pin(async move { self.service()?.preview_matched_ids(call.session_id, job) })
    }

    fn commit<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: &'a str,
        folder_ids: &'a [String],
        overwrite_cover: bool,
        with_subtitles: bool,
        events: UnboundedSender<WriteProgressEvent>,
    ) -> BoxFuture<'a, Result<Vec<String>, DomainError>> {
        Box::pin(async move {
            let service = self.service()?;
            let runtime = self
                .scrape
                .as_ref()
                .ok_or(DomainError::UnsupportedCapability)?;
            let ports = runtime.ports(events);
            service
                .commit(
                    call.session_id,
                    job,
                    folder_ids,
                    overwrite_cover,
                    with_subtitles,
                    &ports,
                )
                .await
        })
    }

    fn spawn_commit<'a>(
        &'a self,
        call: &'a Call<'_>,
        job: String,
        folder_ids: Vec<String>,
        overwrite_cover: bool,
        with_subtitles: bool,
    ) -> BoxFuture<'a, Result<(), DomainError>> {
        Box::pin(async move {
            let service = self.service()?;
            let runtime = self
                .scrape
                .as_ref()
                .ok_or(DomainError::UnsupportedCapability)?;
            let (tx, mut rx) = unbounded_channel();
            let ports = runtime.ports(tx);
            let session_id = call.session_id.to_owned();
            let scope = self.tasks.account_scope(call.account_scope);
            self.tasks.spawn("control.scrape_apply", scope, async move {
                let drain = async { while rx.recv().await.is_some() {} };
                let commit = service.commit(
                    &session_id,
                    &job,
                    &folder_ids,
                    overwrite_cover,
                    with_subtitles,
                    &ports,
                );
                let (_, _) = tokio::join!(commit, drain);
            });
            Ok(())
        })
    }

    fn write_ops_list<'a>(
        &'a self,
        call: &'a Call<'_>,
    ) -> BoxFuture<'a, Result<Vec<WriteOp>, DomainError>> {
        Box::pin(async move { self.service()?.write_ops_list(call.session_id) })
    }
}

/// Dispatches one scrape control request.
// reuse-ignore: CLI control handler/adapter for run; distinct from run
pub async fn run(
    ctx: &dyn ScrapeContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    match request {
        ControlRequest::ScrapePreview { write, works, wait } => {
            run_preview(
                ctx,
                call,
                &write.request_id,
                write.dry_run,
                works,
                *wait,
                sink,
            )
            .await
        }
        ControlRequest::ScrapeResults { job, limit } => {
            run_results(ctx, call, job.as_deref(), *limit, sink).await
        }
        ControlRequest::ScrapeChoose {
            write,
            job,
            work,
            candidate,
        } => run_choose(ctx, call, write.dry_run, job, work, candidate, sink).await,
        ControlRequest::ScrapeApply {
            write,
            job,
            works,
            overwrite_cover,
            subtitles,
            confirmed,
            wait,
        } => {
            run_apply(
                ctx,
                call,
                write.dry_run,
                job,
                works,
                *overwrite_cover,
                *subtitles,
                *confirmed,
                *wait,
                sink,
            )
            .await
        }
        _ => (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        ),
    }
}

// reuse-ignore: CLI control handler/adapter for run_preview; distinct from run_star
async fn run_preview(
    ctx: &dyn ScrapeContext,
    call: &Call<'_>,
    request_id: &str,
    dry_run: bool,
    works: &[String],
    wait: ControlWait,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let folder_ids = match super::common::validate_and_find_works(
        works,
        LIBRARY_SCRAPE_JOB_MAX_FOLDERS,
        ctx.find_works(call, works),
    )
    .await
    {
        Ok(ids) => ids,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    if dry_run {
        let rows: Vec<ControlRow> = folder_ids
            .iter()
            .map(|id| {
                ControlRow::Item(ItemRow {
                    item: id.clone(),
                    code: None,
                    message: Some("would preview".into()),
                })
            })
            .collect();
        return super::common::finish_written(rows, true, sink).await;
    }

    let total = folder_ids.len();
    let (tx, rx) = unbounded_channel();
    let started = match ctx
        .preview_start_cli(call, request_id, folder_ids, tx)
        .await
    {
        Ok(started) => started,
        Err(DomainError::RequestConflict) => {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Busy,
                    "A scrape preview is already open.",
                    "Close the scrape panel or wait.",
                )),
                0,
            );
        }
        Err(error) => return (ControlOutcome::Error(map_scrape_error(error)), 0),
    };

    if wait == ControlWait::Queued {
        return (
            ControlOutcome::Data(ControlData::Job {
                id: started.job_id,
                rows: 0,
                more: false,
            }),
            0,
        );
    }

    let rows = wait_for_preview_events(rx, total, wait == ControlWait::Follow, sink).await;
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Job {
            id: started.job_id,
            rows: emitted,
            more: false,
        }),
        emitted,
    )
}

async fn wait_for_preview_events(
    mut rx: UnboundedReceiver<ScrapeJobEvent>,
    expected: usize,
    follow: bool,
    sink: &mut dyn EventSink,
) -> Vec<ControlRow> {
    let mut rows = Vec::with_capacity(expected);
    while let Some(event) = rx.recv().await {
        if let ScrapeJobEvent::Outcome(outcome) = event {
            let row = ControlRow::Scrape(event_to_scrape_row(outcome));
            if follow {
                let _ = sink.send_changed(row.clone()).await;
            }
            rows.push(row);
            if rows.len() >= expected {
                break;
            }
        }
    }
    rows
}

// reuse-ignore: CLI control handler/adapter for run_results; distinct from run_history_list
async fn run_results(
    ctx: &dyn ScrapeContext,
    call: &Call<'_>,
    job: Option<&str>,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let job_id = match job {
        Some(id) => id.to_owned(),
        None => match ctx.preview_status(call, None).await {
            Ok(status) => status.job_id,
            Err(error) => return (ControlOutcome::Error(map_scrape_error(error)), 0),
        },
    };
    let cap = limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let page_limit = (LIBRARY_SCRAPE_MAX_FOLDERS as u32).max(1);
    let mut rows = Vec::new();
    let mut cursor: Option<String> = None;
    let mut more = false;
    loop {
        let page = match ctx
            .preview_results(call, &job_id, cursor.as_deref(), page_limit)
            .await
        {
            Ok(page) => page,
            Err(error) => return (ControlOutcome::Error(map_scrape_error(error)), 0),
        };
        for event in page.rows {
            if rows.len() == cap {
                more = true;
                break;
            }
            rows.push(ControlRow::Scrape(event_to_scrape_row(event)));
        }
        if more {
            break;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    super::common::finish_listed(rows, more, sink).await
}

// reuse-ignore: CLI control handler/adapter for run_choose; distinct from run_star
async fn run_choose(
    ctx: &dyn ScrapeContext,
    call: &Call<'_>,
    dry_run: bool,
    job: &str,
    work: &str,
    candidate: &str,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let folder_ids = match ctx
        .find_works(call, std::slice::from_ref(&work.to_owned()))
        .await
    {
        Ok(ids) => ids,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let Some(folder_id) = folder_ids.first() else {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::NotFound)),
            0,
        );
    };
    if dry_run {
        let row = ControlRow::Item(ItemRow {
            item: folder_id.clone(),
            code: None,
            message: Some("would choose candidate".into()),
        });
        let emitted = emit_rows_in_chunks(vec![row], sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }
    if let Err(error) = ctx.choose(call, job, folder_id, candidate).await {
        return (ControlOutcome::Error(map_scrape_error(error)), 0);
    }
    let row = ControlRow::Item(ItemRow {
        item: folder_id.clone(),
        code: None,
        message: None,
    });
    let emitted = emit_rows_in_chunks(vec![row], sink).await;
    (
        ControlOutcome::Data(ControlData::Written {
            rows: emitted,
            dry_run: false,
        }),
        emitted,
    )
}

#[allow(clippy::too_many_arguments)]
// reuse-ignore: CLI control handler/adapter for run_apply; distinct from run_star
async fn run_apply(
    ctx: &dyn ScrapeContext,
    call: &Call<'_>,
    dry_run: bool,
    job: &str,
    works: &[String],
    overwrite_cover: bool,
    with_subtitles: bool,
    confirmed: bool,
    wait: ControlWait,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    // CLI-R8: apply without confirmed does nothing; dry run needs no yes.
    if let Some(outcome) = super::common::require_confirmed(dry_run, confirmed) {
        return (outcome, 0);
    }
    if works.len() > LIBRARY_SCRAPE_JOB_MAX_FOLDERS {
        return (
            ControlOutcome::Error(limit_error(LIBRARY_SCRAPE_JOB_MAX_FOLDERS)),
            0,
        );
    }
    let folder_ids = if works.is_empty() {
        match ctx.matched_ids(call, job).await {
            Ok(ids) => ids,
            Err(error) => return (ControlOutcome::Error(map_scrape_error(error)), 0),
        }
    } else {
        match ctx.find_works(call, works).await {
            Ok(ids) => ids,
            Err(error) => return (ControlOutcome::Error(error), 0),
        }
    };
    if folder_ids.is_empty() {
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::NotFound,
                "No matched works are ready to apply in this scrape job.",
                "Run `library scrape-results` to inspect the job.",
            )),
            0,
        );
    }
    if dry_run {
        let rows: Vec<ControlRow> = folder_ids
            .iter()
            .map(|id| {
                ControlRow::Item(ItemRow {
                    item: id.clone(),
                    code: None,
                    message: Some("would apply".into()),
                })
            })
            .collect();
        return super::common::finish_written(rows, true, sink).await;
    }

    if wait == ControlWait::Queued {
        // F6: verify job is still open (even when explicit works were passed) and no
        // target work is already waiting in the write queue before reporting queued.
        if !works.is_empty()
            && let Err(error) = ctx.matched_ids(call, job).await
        {
            return (ControlOutcome::Error(map_scrape_apply_error(error)), 0);
        }
        match ctx.write_ops_list(call).await {
            Ok(ops) => {
                if ops.iter().any(|op| folder_ids.contains(&op.folder_id)) {
                    return (
                        ControlOutcome::Error(map_scrape_apply_error(DomainError::RequestConflict)),
                        0,
                    );
                }
            }
            Err(error) => return (ControlOutcome::Error(map_scrape_apply_error(error)), 0),
        }
        if let Err(error) = ctx
            .spawn_commit(
                call,
                job.to_owned(),
                folder_ids.clone(),
                overwrite_cover,
                with_subtitles,
            )
            .await
        {
            return (ControlOutcome::Error(map_scrape_apply_error(error)), 0);
        }
        let rows: Vec<ControlRow> = folder_ids
            .into_iter()
            .map(|id| {
                ControlRow::Item(ItemRow {
                    item: id,
                    code: None,
                    message: Some("queued".into()),
                })
            })
            .collect();
        let emitted = emit_rows_in_chunks(rows, sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: false,
            }),
            emitted,
        );
    }

    let (tx, mut rx) = unbounded_channel();
    let follow = wait == ControlWait::Follow;
    let commit_fut = ctx.commit(call, job, &folder_ids, overwrite_cover, with_subtitles, tx);
    let mut progress_by_folder: std::collections::HashMap<String, ItemRow> =
        std::collections::HashMap::new();
    let drain_fut = async {
        while let Some(event) = rx.recv().await {
            let item_row = write_event_to_item_row(&event);
            if matches!(event.step, WriteOpStep::Done | WriteOpStep::Failed) {
                progress_by_folder.insert(event.folder_id.clone(), item_row.clone());
            }
            if follow {
                let _ = sink.send_changed(ControlRow::Item(item_row)).await;
            }
        }
    };
    let (result, ()) = tokio::join!(commit_fut, drain_fut);

    match result {
        Ok(op_ids) => {
            let rows: Vec<ControlRow> = folder_ids
                .into_iter()
                .zip(op_ids)
                .map(|(folder_id, op_id)| {
                    ControlRow::Item(ItemRow {
                        item: folder_id,
                        code: None,
                        message: Some(op_id),
                    })
                })
                .collect();
            let emitted = emit_rows_in_chunks(rows, sink).await;
            (
                ControlOutcome::Data(ControlData::Written {
                    rows: emitted,
                    dry_run: false,
                }),
                emitted,
            )
        }
        Err(error) => {
            let had_progress = !progress_by_folder.is_empty();
            let mut rows: Vec<ControlRow> = Vec::new();
            for folder_id in &folder_ids {
                if let Some(row) = progress_by_folder.remove(folder_id) {
                    rows.push(ControlRow::Item(row));
                }
            }
            let waiting_rows = ctx
                .write_ops_list(call)
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|op| folder_ids.contains(&op.folder_id))
                .map(|op| {
                    ControlRow::Item(ItemRow {
                        item: op.folder_id,
                        code: None,
                        message: Some(format!(
                            "waiting in write queue ({})",
                            write_step_label(op.step)
                        )),
                    })
                });
            rows.extend(waiting_rows);
            let emitted = emit_rows_in_chunks(rows, sink).await;
            let mapped = if had_progress {
                fixed_error(ControlErrorCode::PartFailed)
            } else {
                map_scrape_apply_error(error)
            };
            (ControlOutcome::Error(mapped), emitted)
        }
    }
}

fn event_to_scrape_row(event: ScrapeProgressEvent) -> ScrapeRow {
    let refused_by_window = event.refused_by == Some(ScrapeSourceKind::JavLibrary);
    match event.outcome {
        ScrapeOutcome::Matched(candidate) => {
            let code =
                (!candidate.metadata.code.is_empty()).then(|| candidate.metadata.code.clone());
            let chosen = Some(candidate.candidate_id.clone());
            ScrapeRow {
                work: event.folder_id,
                code,
                state: "matched".into(),
                candidates: vec![candidate_to_control(&candidate)],
                chosen,
            }
        }
        ScrapeOutcome::Ambiguous(candidates) => {
            let code = candidates
                .first()
                .and_then(|hit| (!hit.metadata.code.is_empty()).then(|| hit.metadata.code.clone()));
            ScrapeRow {
                work: event.folder_id,
                code,
                state: "ambiguous".into(),
                candidates: candidates.iter().map(candidate_to_control).collect(),
                chosen: None,
            }
        }
        ScrapeOutcome::NotFound => ScrapeRow {
            work: event.folder_id,
            code: None,
            state: "not_found".into(),
            candidates: Vec::new(),
            chosen: None,
        },
        ScrapeOutcome::Failed(code) => ScrapeRow {
            work: event.folder_id,
            code: None,
            // Ruling 2 & B2: a source that needs a window is reported as `needs_window`.
            state: if refused_by_window || code == "scrape_check_required" {
                "needs_window".into()
            } else {
                code
            },
            candidates: Vec::new(),
            chosen: None,
        },
    }
}

fn candidate_to_control(candidate: &ScrapeCandidate) -> ControlScrapeCandidate {
    ControlScrapeCandidate {
        id: candidate.candidate_id.clone(),
        title: candidate.metadata.title.clone(),
        source: source_kind_label(candidate.source).into(),
        release_date: (!candidate.metadata.release_date.is_empty())
            .then(|| candidate.metadata.release_date.clone()),
    }
}

// reuse-ignore: CLI control handler/adapter for source_kind_label; distinct from ScrapeSourceKind
fn source_kind_label(kind: ScrapeSourceKind) -> &'static str {
    match kind {
        ScrapeSourceKind::Dmm => "dmm",
        ScrapeSourceKind::JavDb => "javdb",
        ScrapeSourceKind::OnePondo => "onepondo",
        ScrapeSourceKind::TenMusume => "tenmusume",
        ScrapeSourceKind::Pacopacomama => "pacopacomama",
        ScrapeSourceKind::Carib => "carib",
        ScrapeSourceKind::TokyoHot => "tokyohot",
        ScrapeSourceKind::KnightsVisual => "knightsvisual",
        ScrapeSourceKind::JavLibrary => "javlibrary",
        ScrapeSourceKind::Fc2 => "fc2",
        ScrapeSourceKind::CaribPr => "caribpr",
        ScrapeSourceKind::H4610 => "h4610",
    }
}

fn write_step_label(step: WriteOpStep) -> &'static str {
    match step {
        WriteOpStep::Organize => "organize",
        WriteOpStep::Upload => "upload",
        WriteOpStep::Replace => "replace",
        WriteOpStep::Rename => "rename",
        WriteOpStep::Commit => "commit",
        WriteOpStep::Done => "done",
        WriteOpStep::Failed => "failed",
    }
}

fn write_event_to_item_row(event: &WriteProgressEvent) -> ItemRow {
    let message = match event.error_code.as_deref() {
        Some(code) => format!("{}: {code}", write_step_label(event.step)),
        None => write_step_label(event.step).into(),
    };
    ItemRow {
        item: event.folder_id.clone(),
        code: (event.step == WriteOpStep::Failed).then_some(ControlErrorCode::Failed),
        message: Some(message),
    }
}

fn map_scrape_apply_error(error: DomainError) -> ControlError {
    match error {
        DomainError::RequestConflict => ControlError::new(
            ControlErrorCode::Busy,
            "One or more works are already waiting in the write queue.",
            "Wait for the write queue to finish before applying again.",
        ),
        other => map_scrape_error(other),
    }
}

fn map_scrape_error(error: DomainError) -> ControlError {
    match error {
        DomainError::OperationNotFound => ControlError::new(
            ControlErrorCode::NotFound,
            "This scrape preview is no longer open.",
            "Make it again.",
        ),
        DomainError::RequestConflict => ControlError::new(
            ControlErrorCode::Busy,
            "A scrape preview is already open.",
            "Close the scrape panel or wait.",
        ),
        other => to_control_error(other),
    }
}

use super::common::limit_error;

#[cfg(test)]
mod tests;
