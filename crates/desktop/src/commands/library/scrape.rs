use super::*;
use crate::ipc::command::{run_blocking, timed_command};
use crate::ipc::dto::library::*;
use mypikpak_core::library::{ScrapeJobEvent, ScrapePlacement, write::WritePorts};
use tauri::Emitter;
use tokio::sync::mpsc::unbounded_channel;

const SCRAPE_PREVIEW_OPERATION: &str = "library_scrape_preview";
const SCRAPE_STATUS_OPERATION: &str = "library_scrape_status";
const SCRAPE_RESULTS_OPERATION: &str = "library_scrape_results";
const SCRAPE_RETRY_OPERATION: &str = "library_scrape_retry";
const SCRAPE_CHOOSE_OPERATION: &str = "library_scrape_choose";
const SCRAPE_CANCEL_OPERATION: &str = "library_scrape_cancel";
const SCRAPE_COMMIT_OPERATION: &str = "library_scrape_commit";
const SUBTITLE_ENQUEUE_OPERATION: &str = "library_subtitle_enqueue";
const WRITE_RETRY_OPERATION: &str = "library_write_retry";
const WRITE_DISCARD_OPERATION: &str = "library_write_discard";

pub(super) fn writes<R: Runtime>(
    window: WebviewWindow<R>,
    state: &AppState,
) -> Result<WritePorts, IpcError> {
    let runtime = state
        .scrape
        .as_ref()
        .ok_or(DomainError::UnsupportedCapability)?;
    let (tx, mut rx) = unbounded_channel();
    state.tasks.spawn(
        "library.write_progress",
        mypikpak_core::tasks::TaskScope::Global,
        async move {
            while let Some(event) = rx.recv().await {
                if window
                    .emit_to(
                        window.label(),
                        "library://write-progress",
                        LibraryWriteProgressDto::from(event),
                    )
                    .is_err()
                {
                    break;
                }
            }
        },
    );
    Ok(runtime.ports(tx))
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_preview<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapePreviewInput,
) -> Result<LibraryPreviewDto, IpcError> {
    let s = input.expected_session_id.clone();
    let svc = service(&window, &state, &s)?;
    timed_command(
        &state,
        SCRAPE_PREVIEW_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            if input.request_id.trim().is_empty() || input.request_id.len() > 128 {
                return Err(DomainError::InvalidInput);
            }
            let runtime = state
                .scrape
                .as_ref()
                .ok_or(DomainError::UnsupportedCapability)?;
            let placement = match input.placement {
                LibraryScrapePlacementDto::Front => ScrapePlacement::Front,
                LibraryScrapePlacementDto::Back => ScrapePlacement::Back,
            };
            let (tx, mut rx) = unbounded_channel();
            let started = {
                let mut slot = mypikpak_core::sync::lock(&state.preview_job);
                let started = svc.preview_ordered_placed(
                    &s,
                    &input.request_id,
                    input.folder_ids.clone(),
                    placement,
                    runtime.queue.clone(),
                    tx,
                )?;
                if started.created {
                    *slot = Some((s.clone(), input.request_id.clone(), started.job_id.clone()));
                }
                started
            };
            if !started.created {
                return Ok(LibraryPreviewDto {
                    job_id: started.job_id,
                });
            }
            let account = state.session.committed_account(&s)?;
            let scope = state.tasks.account_scope(&account);
            let job_id = started.job_id;
            state
                .tasks
                .spawn("library.preview_progress", scope, async move {
                    while let Some(event) = rx.recv().await {
                        let sent = match event {
                            ScrapeJobEvent::Stage(event) => window.emit_to(
                                window.label(),
                                "library://scrape-stage",
                                LibraryScrapeStageEventDto::from(event),
                            ),
                            ScrapeJobEvent::Outcome(event) => window.emit_to(
                                window.label(),
                                "library://scrape-progress",
                                LibraryScrapeProgressDto::from(event),
                            ),
                        };
                        if sent.is_err() {
                            return;
                        }
                    }
                });
            Ok(LibraryPreviewDto { job_id })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_status<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeStatusInput,
) -> Result<LibraryScrapeStatusDto, IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    timed_command(
        &state,
        SCRAPE_STATUS_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            svc.preview_status(s, input.job_id.as_deref())
                .map(Into::into)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_results<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeResultsInput,
) -> Result<LibraryScrapeResultsDto, IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    timed_command(
        &state,
        SCRAPE_RESULTS_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            svc.preview_results(s, &input.job_id, input.cursor.as_deref(), input.limit)
                .map(Into::into)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_retry<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeRetryInput,
) -> Result<(), IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    timed_command(
        &state,
        SCRAPE_RETRY_OPERATION,
        |error: DomainError| IpcError::from(error),
        async { svc.retry_preview(s, &input.job_id, input.folder_ids) },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_choose<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeChooseInput,
) -> Result<(), IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    timed_command(
        &state,
        SCRAPE_CHOOSE_OPERATION,
        |error: DomainError| IpcError::from(error),
        async { svc.choose(s, &input.job_id, &input.folder_id, &input.candidate_id) },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_cancel<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeCancelInput,
) -> Result<(), IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    timed_command(
        &state,
        SCRAPE_CANCEL_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            let mut slot = mypikpak_core::sync::lock(&state.preview_job);
            svc.cancel(s, &input.job_id);
            if slot
                .as_ref()
                .is_some_and(|(session, _, job)| session == s && job == &input.job_id)
            {
                *slot = None;
            }
            Ok(())
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_scrape_commit<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryScrapeCommitInput,
) -> Result<LibraryCommitDto, IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    let ports = writes(window, &state)?;
    timed_command(
        &state,
        SCRAPE_COMMIT_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            let op_ids = svc
                .commit(
                    s,
                    &input.job_id,
                    &input.folder_ids,
                    input.overwrite_cover,
                    input.with_subtitles,
                    &ports,
                )
                .await?;
            Ok(LibraryCommitDto { op_ids })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_subtitle_enqueue<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySubtitleEnqueueInput,
) -> Result<(), IpcError> {
    let session = input.expected_session_id.clone();
    let svc = service(&window, &state, &session)?;
    let folders = input.folder_ids;
    timed_command(
        &state,
        SUBTITLE_ENQUEUE_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move { run_blocking(move || svc.subtitle_enqueue(&session, &folders)).await },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_subtitle_status<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySubtitleStatusInput,
) -> Result<Vec<LibrarySubtitleStatusDto>, IpcError> {
    let session = input.expected_session_id.clone();
    let svc = service(&window, &state, &session)?;
    let folders = input.folder_ids;
    let jobs = run_blocking(move || svc.subtitle_status(&session, &folders))
        .await
        .map_err(IpcError::from)?;
    Ok(jobs.into_iter().map(Into::into).collect())
}

#[tauri::command]
#[specta::specta]
pub async fn library_write_ops_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<Vec<LibraryWriteOpDto>, IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    run_blocking(move || {
        svc.write_ops_list(&input.expected_session_id)
            .map(|ops| ops.into_iter().map(Into::into).collect())
    })
    .await
    .map_err(Into::into)
}

#[tauri::command]
#[specta::specta]
pub async fn library_write_retry<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryWriteOpInput,
) -> Result<(), IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    let ports = writes(window, &state)?;
    timed_command(
        &state,
        WRITE_RETRY_OPERATION,
        |error: DomainError| IpcError::from(error),
        async { svc.write_retry(s, &input.op_id, &ports).await },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_write_discard<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryWriteOpInput,
) -> Result<(), IpcError> {
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;
    let ports = writes(window, &state)?;
    timed_command(
        &state,
        WRITE_DISCARD_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            svc.write_discard(s, &input.op_id, ports.cloud.as_ref())
                .await
        },
    )
    .await
}
