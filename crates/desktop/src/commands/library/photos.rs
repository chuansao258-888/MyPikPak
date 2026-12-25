use super::*;
use crate::ipc::command::{run_blocking, timed_command};
use crate::ipc::dto::library::*;
use crate::wiring::thumb_handle_url;
use mypikpak_core::tasks::TaskScope;
use mypikpak_core::thumbnails::ThumbnailCancelToken;
use tauri::Emitter;
use tokio::sync::mpsc::unbounded_channel;

const ACTOR_PHOTOS_START_OPERATION: &str = "library_actor_photos_start";
const ACTOR_PHOTOS_CANCEL_OPERATION: &str = "library_actor_photos_cancel";

// reuse-ignore: actor-photo start command wrapper (APH-R7); distinct from the scrape preview job start
#[tauri::command]
#[specta::specta]
pub async fn library_actor_photos_start<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryActorPhotosStartInput,
) -> Result<LibraryActorPhotosStartDto, IpcError> {
    let s = input.expected_session_id.clone();
    let svc = service(&window, &state, &s)?;
    let tasks = state.tasks.clone();
    let emitter = window.clone();
    timed_command(
        &state,
        ACTOR_PHOTOS_START_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let (tx, mut rx) = unbounded_channel();
            tasks.spawn(
                "library.actor_photos_progress",
                TaskScope::Global,
                async move {
                    while let Some(event) = rx.recv().await {
                        if emitter
                            .emit_to(
                                emitter.label(),
                                "library://actor-photos-progress",
                                LibraryActorPhotoProgressDto::from(event),
                            )
                            .is_err()
                        {
                            break;
                        }
                    }
                },
            );
            let started = svc.actor_photos_start(&s, &input.request_id, tx)?;
            Ok(LibraryActorPhotosStartDto {
                job_id: started.job_id,
                total: started.total,
            })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_actor_photos_cancel<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryActorPhotosCancelInput,
) -> Result<(), IpcError> {
    let s = input.expected_session_id.clone();
    let svc = service(&window, &state, &s)?;
    timed_command(
        &state,
        ACTOR_PHOTOS_CANCEL_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move { svc.actor_photos_cancel(&s, &input.job_id) },
    )
    .await
}

// reuse-ignore: workspace actor-photo URL handle command (APH-R1); distinct from the registry lookup
#[tauri::command]
#[specta::specta]
pub async fn library_actor_photo_urls<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryActorPhotoUrlsInput,
) -> Result<Vec<LibraryActorPhotoUrlDto>, IpcError> {
    let s = input.expected_session_id.clone();
    let svc = service(&window, &state, &s)?;
    let account = state
        .session
        .committed_account(&s)
        .map_err(IpcError::from)?;
    let entity_ids = input.entity_ids;
    let rows = run_blocking({
        let svc = svc.clone();
        let s = s.clone();
        let entity_ids = entity_ids.clone();
        move || svc.actor_photo_urls(&s, &entity_ids)
    })
    .await
    .map_err(IpcError::from)?;
    let mut out = Vec::new();
    for row in rows {
        if let Some(handle) = state.thumbnail_handles.insert_actor_photo(
            window.label(),
            &s,
            account.clone(),
            row.entity_id,
            row.photo_at,
            ThumbnailCancelToken::default(),
        ) {
            out.push(LibraryActorPhotoUrlDto {
                entity_id: row.entity_id,
                url: thumb_handle_url(&handle),
            });
        }
    }
    Ok(out)
}
