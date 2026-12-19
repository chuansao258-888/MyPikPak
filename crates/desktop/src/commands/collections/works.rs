use super::work_error;
use crate::{
    ipc::{
        command::{WindowScope, require_scope, run_blocking, timed_command},
        dto::MediaHandleUrlDto,
        dto::collections::*,
        error::IpcError,
    },
    wiring::AppState,
};
use mypikpak_domain::{drive::EntryId, error::DomainError};
use tauri::{Runtime, State, WebviewWindow};

const SET_WORK_COVER_OPERATION: &str = "collection_set_work_cover";
const WORK_COVER_IMAGE_OPERATION: &str = "collections.work_cover_image";

#[tauri::command]
#[specta::specta]
pub async fn collection_work_summaries<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionWorkSummariesInput,
) -> Result<Vec<WorkSummaryDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(work_error)?;
    let svc = state
        .collections
        .clone()
        .ok_or_else(|| work_error(DomainError::StorageFailed))?;
    run_blocking(move || {
        svc.work_summaries(&input.expected_session_id, &input.folder_ids)?
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<_, DomainError>>()
    })
    .await
    .map_err(work_error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_work_detail<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionWorkDetailInput,
) -> Result<WorkDetailDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(work_error)?;
    let svc = state
        .collections
        .clone()
        .ok_or_else(|| work_error(DomainError::StorageFailed))?;
    run_blocking(move || {
        svc.work_detail(&input.expected_session_id, &input.folder_id)?
            .try_into()
    })
    .await
    .map_err(work_error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_set_work_cover<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionSetWorkCoverInput,
) -> Result<CollectionSetWorkCoverOutput, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(work_error)?;
    let svc = state
        .collections
        .clone()
        .ok_or_else(|| work_error(DomainError::StorageFailed))?;
    timed_command(&state, SET_WORK_COVER_OPERATION, work_error, async move {
        run_blocking(move || {
            svc.set_work_cover(
                &input.expected_session_id,
                &input.folder_id,
                input.image_entry_id.as_deref(),
            )
            .and_then(|cover| {
                Ok(CollectionSetWorkCoverOutput {
                    cover: cover.map(TryInto::try_into).transpose()?,
                })
            })
        })
        .await
    })
    .await
}

/// COL-3g: the work-page hero of an image cover reads the image's ORIGINAL
/// bytes through the viewer's media pipeline and returns an opaque
/// window-scoped handle. No signed URL ever crosses IPC (THC-B08). Oversized
/// (> 32 MiB) or undecodable originals fall back to SIZE_LARGE in core.
#[tauri::command]
#[specta::specta]
pub async fn collection_work_cover_image<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionWorkCoverImageInput,
) -> Result<MediaHandleUrlDto, IpcError> {
    timed_command(&state, WORK_COVER_IMAGE_OPERATION, |error| error, async {
        work_cover_image_inner(window, &state, input).await
    })
    .await
}

async fn work_cover_image_inner<R: Runtime>(
    window: WebviewWindow<R>,
    state: &AppState,
    input: CollectionWorkCoverImageInput,
) -> Result<MediaHandleUrlDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(work_error)?;
    if input.entry_id.trim().is_empty() {
        return Err(work_error(DomainError::InvalidInput));
    }
    let entry_id = EntryId(input.entry_id);
    let media = state
        .playback
        .read_work_cover_image(
            &input.expected_session_id,
            &entry_id,
            input.modified_at.clone(),
        )
        .await
        .map_err(work_error)?;
    let byte_size = media.bytes.len() as u64;
    // COL-3g-R1: the cover lives under its own budget inside the media-handle
    // registry (per window 4 handles / 64 MiB, cover-only eviction) and is
    // cleared with the registry on account change.
    let Some(handle) =
        state
            .media_handles
            .insert_work_cover(window.label(), media.bytes, media.mime)
    else {
        return Err(work_error(DomainError::InvalidInput));
    };
    // Post-insert fence: a session change during the download must not leave
    // a live handle behind.
    if state
        .session
        .committed_account(&input.expected_session_id)
        .is_err()
    {
        state.media_handles.remove_handle(&handle);
        return Err(work_error(DomainError::SessionChanged));
    }
    Ok(MediaHandleUrlDto {
        url: crate::wiring::media_handle_url(&handle),
        byte_size: Some(byte_size),
    })
}
