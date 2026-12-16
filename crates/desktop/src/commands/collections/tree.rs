use super::{error, service};
use crate::{
    ipc::{command::run_blocking, dto::collections::*, error::IpcError},
    wiring::AppState,
};
use mypikpak_domain::error::DomainError;
use tauri::{Runtime, State, WebviewWindow};

#[tauri::command]
#[specta::specta]
pub async fn collection_list_tree<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionSessionInput,
) -> Result<Vec<CollectionNodeDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        svc.list_tree(&input.expected_session_id)?
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<_, DomainError>>()
    })
    .await
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_create<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionCreateInput,
) -> Result<CollectionNodeDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let clock = state.clock.clone();
    run_blocking(move || {
        let now_ms = i64::try_from(clock.unix_ms())
            .ok()
            .ok_or(DomainError::StorageFailed)?;
        svc.create(
            &input.expected_session_id,
            input.parent_id.as_deref(),
            &input.name,
            now_ms,
        )?
        .try_into()
    })
    .await
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_rename<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionRenameInput,
) -> Result<CollectionNodeDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let clock = state.clock.clone();
    run_blocking(move || {
        let now_ms = i64::try_from(clock.unix_ms())
            .ok()
            .ok_or(DomainError::StorageFailed)?;
        svc.rename(
            &input.expected_session_id,
            &input.collection_id,
            &input.name,
            now_ms,
        )?
        .try_into()
    })
    .await
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_move<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionMoveInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        svc.move_collection(
            &input.expected_session_id,
            &input.collection_id,
            input.new_parent_id.as_deref(),
            input.before_id.as_deref(),
        )
    })
    .await
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_delete<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionIdInput,
) -> Result<DeletedCollectionSnapshotDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        svc.delete(&input.expected_session_id, &input.collection_id)
            .map(Into::into)
    })
    .await
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_restore<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionRestoreInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let snapshot = input.snapshot.into();
    run_blocking(move || svc.restore(&input.expected_session_id, snapshot))
        .await
        .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_delete_preview<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionIdInput,
) -> Result<CollectionDeletePreviewDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        svc.delete_preview(&input.expected_session_id, &input.collection_id)
            .map(Into::into)
    })
    .await
    .map_err(error)
}
