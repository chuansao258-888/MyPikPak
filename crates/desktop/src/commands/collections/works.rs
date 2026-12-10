use super::work_error;
use crate::{
    ipc::{access, dto::MediaHandleUrlDto, dto::collections::*, error::IpcError},
    wiring::AppState,
};
use mypikpak_domain::{drive::EntryId, error::DomainError};
use tauri::{Runtime, State, WebviewWindow};

#[tauri::command]
#[specta::specta]
pub async fn collection_work_summaries<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionWorkSummariesInput,
) -> Result<Vec<WorkSummaryDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(work_error)?;
    let svc = state
        .collections
        .clone()
        .ok_or_else(|| work_error(DomainError::StorageFailed))?;
    tokio::task::spawn_blocking(move || {
        svc.work_summaries(&input.expected_session_id, &input.folder_ids)?
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<_, DomainError>>()
    })
    .await
    .map_err(|_| work_error(DomainError::StorageFailed))?
    .map_err(work_error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_work_detail<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionWorkDetailInput,
) -> Result<WorkDetailDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(work_error)?;
    let svc = state
        .collections
        .clone()
        .ok_or_else(|| work_error(DomainError::StorageFailed))?;
    tokio::task::spawn_blocking(move || {
        svc.work_detail(&input.expected_session_id, &input.folder_id)?
            .try_into()
    })
    .await
    .map_err(|_| work_error(DomainError::StorageFailed))?
    .map_err(work_error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_set_work_cover<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionSetWorkCoverInput,
) -> Result<CollectionSetWorkCoverOutput, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(work_error)?;
    let svc = state
        .collections
        .clone()
        .ok_or_else(|| work_error(DomainError::StorageFailed))?;
    tokio::task::spawn_blocking(move || {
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
    .map_err(|_| work_error(DomainError::StorageFailed))?
    .map_err(work_error)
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
    let started = std::time::Instant::now();
    let result = work_cover_image_inner(window, &state, input).await;
    state.diag_report("collections.work_cover_image", started, &result);
    result
}

async fn work_cover_image_inner<R: Runtime>(
    window: WebviewWindow<R>,
    state: &AppState,
    input: CollectionWorkCoverImageInput,
) -> Result<MediaHandleUrlDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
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
