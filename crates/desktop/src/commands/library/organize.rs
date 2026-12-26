use super::*;
use crate::ipc::command::{run_blocking, timed_command};
use crate::ipc::dto::library::*;
use mypikpak_domain::library::OrganizeProgressEvent;
use tauri::Emitter;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

const ORGANIZE_PLAN_OPERATION: &str = "library_organize_plan";
const ORGANIZE_START_OPERATION: &str = "library_organize_start";
const ORGANIZE_STOP_OPERATION: &str = "library_organize_stop";
const ORGANIZE_RESUME_OPERATION: &str = "library_organize_resume";
const ORGANIZE_UNDO_OPERATION: &str = "library_organize_undo";

fn progress<R: Runtime>(
    window: &WebviewWindow<R>,
    state: &AppState,
) -> UnboundedSender<OrganizeProgressEvent> {
    let (tx, mut rx) = unbounded_channel();
    let window = window.clone();
    state.tasks.spawn(
        "library.organize_progress",
        mypikpak_core::tasks::TaskScope::Global,
        async move {
            while let Some(event) = rx.recv().await {
                if window
                    .emit_to(
                        window.label(),
                        "library://organize-progress",
                        LibraryOrganizeProgressDto::from(event),
                    )
                    .is_err()
                {
                    break;
                }
            }
        },
    );
    tx
}

#[tauri::command]
#[specta::specta]
pub async fn library_organize_plan<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryOrganizePlanInput,
) -> Result<LibraryOrganizePlanDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    timed_command(
        &state,
        ORGANIZE_PLAN_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            run_blocking(move || {
                svc.organize_plan(
                    &input.expected_session_id,
                    &input.folder_ids,
                    &input.destination_id,
                    input.all_together,
                )
                .map(LibraryOrganizePlanDto::from)
            })
            .await
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_organize_plan_page<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryOrganizePlanPageInput,
) -> Result<LibraryOrganizePlanPageDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        svc.organize_plan_page(
            &input.expected_session_id,
            &input.plan_id,
            input.cursor.as_deref(),
            input.limit,
        )
        .map(LibraryOrganizePlanPageDto::from)
    })
    .await
    .map_err(IpcError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn library_organize_start<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryOrganizeStartInput,
) -> Result<LibraryOrganizeStartDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let events = progress(&window, &state);
    timed_command(
        &state,
        ORGANIZE_START_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let run_id = svc
                .organize_start(
                    &input.expected_session_id,
                    &input.plan_id,
                    input.selected_row_ids,
                    Some(events),
                )
                .await?;
            Ok(LibraryOrganizeStartDto { run_id })
        },
    )
    .await
}

// reuse-ignore: the command over LibraryService::organize_status
#[tauri::command]
#[specta::specta]
pub async fn library_organize_status<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<LibraryOrganizeStatusDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        // LIB-B58: read seq before querying the store so an empty-run status also carries it.
        let seq = svc.organize_event_seq();
        svc.organize_status(&input.expected_session_id).map(|view| {
            view.map(LibraryOrganizeStatusDto::from)
                .unwrap_or_else(|| LibraryOrganizeStatusDto {
                    seq,
                    run: None,
                    counts: LibraryOrganizeCountsDto::default(),
                    current_name: None,
                    can_undo: false,
                    issues: Vec::new(),
                    issues_total: 0,
                    undo: LibraryOrganizeUndoDto::default(),
                })
        })
    })
    .await
    .map_err(IpcError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn library_organize_stop<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryOrganizeStopInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    timed_command(
        &state,
        ORGANIZE_STOP_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            run_blocking(move || {
                svc.organize_stop(&input.expected_session_id, input.run_id.as_deref())
            })
            .await
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_organize_resume<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<LibraryOrganizeStartDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let events = progress(&window, &state);
    timed_command(
        &state,
        ORGANIZE_RESUME_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let run_id = svc
                .organize_resume(&input.expected_session_id, Some(events))
                .await?;
            Ok(LibraryOrganizeStartDto { run_id })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_organize_undo<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<LibraryOrganizeStartDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let events = progress(&window, &state);
    timed_command(
        &state,
        ORGANIZE_UNDO_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let run_id = svc
                .organize_undo(&input.expected_session_id, Some(events))
                .await?;
            Ok(LibraryOrganizeStartDto { run_id })
        },
    )
    .await
}
