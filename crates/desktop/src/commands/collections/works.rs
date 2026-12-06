use super::work_error;
use crate::{
    ipc::{access, dto::collections::*, error::IpcError},
    wiring::AppState,
};
use mypikpak_domain::error::DomainError;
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
