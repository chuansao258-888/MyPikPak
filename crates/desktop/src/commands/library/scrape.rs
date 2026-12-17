use super::*;
use crate::ipc::command::run_blocking;
use crate::ipc::dto::library::*;
use mypikpak_core::library::write::WritePorts;
use tauri::Emitter;
use tokio::sync::mpsc::unbounded_channel;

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
    let s = &input.expected_session_id;
    let svc = service(&window, &state, s)?;

    if input.request_id.trim().is_empty()
        || input.request_id.len() > 128
        || input.folder_ids.is_empty()
        || input.folder_ids.len() > 500
    {
        return Err(DomainError::InvalidInput.into());
    }
    let runtime = state
        .scrape
        .as_ref()
        .ok_or(DomainError::UnsupportedCapability)?;
    let mut slot = state.preview_job.lock().unwrap();
    if let Some((session, request, job)) = slot.as_ref()
        && session == s
        && request == &input.request_id
    {
        return Ok(LibraryPreviewDto {
            job_id: job.clone(),
        });
    }
    let (tx, mut rx) = unbounded_channel();
    let job_id = svc.preview(s, input.folder_ids, runtime.queue.clone(), tx)?;
    *slot = Some((s.clone(), input.request_id, job_id.clone()));
    let session = s.clone();
    let job = job_id.clone();
    let scope = state
        .session
        .committed_account(s)
        .map(mypikpak_core::tasks::TaskScope::account)
        .unwrap_or(mypikpak_core::tasks::TaskScope::Global);
    state
        .tasks
        .spawn("library.preview_progress", scope, async move {
            while let Some(event) = rx.recv().await {
                if window
                    .emit_to(
                        window.label(),
                        "library://scrape-progress",
                        LibraryScrapeProgressDto::from(event),
                    )
                    .is_err()
                {
                    svc.cancel(&session, &job);
                    break;
                }
            }
        });
    Ok(LibraryPreviewDto { job_id })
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
    svc.choose(s, &input.job_id, &input.folder_id, &input.candidate_id)
        .map_err(Into::into)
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
    let mut slot = state.preview_job.lock().unwrap();
    svc.cancel(s, &input.job_id);
    if slot
        .as_ref()
        .is_some_and(|(session, _, job)| session == s && job == &input.job_id)
    {
        *slot = None;
    }
    Ok(())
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
    run_blocking(move || svc.subtitle_enqueue(&session, &folders))
        .await
        .map_err(Into::into)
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
    svc.write_retry(s, &input.op_id, &ports)
        .await
        .map_err(Into::into)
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
    svc.write_discard(s, &input.op_id, ports.cloud.as_ref())
        .await
        .map_err(Into::into)
}
