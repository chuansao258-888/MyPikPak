use super::*;
use crate::ipc::command::{run_blocking, timed_command};
use crate::ipc::dto::library::*;
use mypikpak_core::library::{ScrapeStage, ScrapeStageEvent, write::WritePorts};
use tauri::Emitter;
use tokio::sync::mpsc::unbounded_channel;

const SCRAPE_PREVIEW_OPERATION: &str = "library_scrape_preview";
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

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum LibraryScrapeStageDto {
    Metadata,
    Cover,
}
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryScrapeStageEventDto {
    session_id: String,
    job_id: String,
    folder_id: String,
    stage: LibraryScrapeStageDto,
}
impl From<ScrapeStageEvent> for LibraryScrapeStageEventDto {
    fn from(e: ScrapeStageEvent) -> Self {
        Self {
            session_id: e.session_id,
            job_id: e.job_id,
            folder_id: e.folder_id,
            stage: match e.stage {
                ScrapeStage::Metadata => LibraryScrapeStageDto::Metadata,
                ScrapeStage::Cover => LibraryScrapeStageDto::Cover,
            },
        }
    }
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
            let mut slot = mypikpak_core::sync::lock(&state.preview_job);
            if let Some((session, request, job)) = slot.as_ref()
                && session == &s
                && request == &input.request_id
                && svc.preview_is_open(&s, job)
            {
                return Ok(LibraryPreviewDto {
                    job_id: job.clone(),
                });
            }
            let (tx, mut rx) = unbounded_channel();
            let (stage_tx, mut stage_rx) = unbounded_channel();
            let job_id = svc.preview_with_stage(
                &s,
                input.folder_ids.clone(),
                runtime.queue.clone(),
                tx,
                stage_tx,
            )?;
            *slot = Some((s.clone(), input.request_id.clone(), job_id.clone()));
            let session = s.clone();
            let job = job_id.clone();
            let account = state.session.committed_account(&s)?;
            let scope = state.tasks.account_scope(&account);
            let emitter = window.clone();
            let worker = svc.clone();
            state
                .tasks
                .spawn("library.preview_progress", scope, async move {
                    let mut progress_open = true;
                    let mut stage_open = true;
                    while progress_open || stage_open {
                        tokio::select! {
                            event = rx.recv(), if progress_open => match event {
                                Some(event) => {
                                    if emitter
                                        .emit_to(
                                            emitter.label(),
                                            "library://scrape-progress",
                                            LibraryScrapeProgressDto::from(event),
                                        )
                                        .is_err()
                                    {
                                        worker.cancel(&session, &job);
                                        break;
                                    }
                                }
                                None => progress_open = false,
                            },
                            stage = stage_rx.recv(), if stage_open => match stage {
                                Some(stage) => {
                                    if emitter
                                        .emit_to(
                                            emitter.label(),
                                            "library://scrape-stage",
                                            LibraryScrapeStageEventDto::from(stage),
                                        )
                                        .is_err()
                                    {
                                        worker.cancel(&session, &job);
                                        break;
                                    }
                                }
                                None => stage_open = false,
                            },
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
