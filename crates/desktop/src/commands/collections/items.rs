use super::{error, now_ms, service};
use crate::{
    ipc::{dto::collections::*, error::IpcError},
    wiring::AppState,
};
use mypikpak_domain::error::DomainError;
use tauri::{Runtime, State, WebviewWindow};

#[tauri::command]
#[specta::specta]
pub async fn collection_list_items<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionListItemsInput,
) -> Result<Vec<CollectionItemDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        svc.list_items(
            &input.expected_session_id,
            &input.collection_id,
            input.include_descendants,
        )?
        .into_iter()
        .map(TryInto::try_into)
        .collect::<Result<_, DomainError>>()
    })
    .await
    .map_err(|_| error(DomainError::StorageFailed))?
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_set_memberships<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionSetInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        svc.set_memberships(
            &input.expected_session_id,
            &input.entry_ids,
            &input.add_collection_ids,
            &input.remove_collection_ids,
            now_ms()?,
        )
    })
    .await
    .map_err(|_| error(DomainError::StorageFailed))?
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_remove_items<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionRemoveInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        svc.remove_items(
            &input.expected_session_id,
            &input.collection_id,
            &input.entry_ids,
        )
    })
    .await
    .map_err(|_| error(DomainError::StorageFailed))?
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_entry_memberships<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionEntriesInput,
) -> Result<Vec<CollectionMembershipDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        Ok(svc
            .entry_memberships(&input.expected_session_id, &input.entry_ids)?
            .into_iter()
            .map(Into::into)
            .collect::<Vec<_>>())
    })
    .await
    .map_err(|_| error(DomainError::StorageFailed))?
    .map_err(error)
}
