use crate::{
    ipc::{
        access,
        dto::collections::*,
        error::{DriveContext, IpcError},
    },
    wiring::AppState,
};
use mypikpak_core::collections::CollectionService;
use mypikpak_domain::error::DomainError;
use std::sync::Arc;
use tauri::{Runtime, State, WebviewWindow};

fn error(e: DomainError) -> IpcError {
    IpcError::drive(e, DriveContext::Initial, "drive.local_collections")
}
fn service<R: Runtime>(
    window: &WebviewWindow<R>,
    state: &State<'_, AppState>,
    expected: &str,
) -> Result<Arc<CollectionService>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state.session.committed_account(expected).map_err(error)?;
    state
        .collections
        .clone()
        .ok_or_else(|| error(DomainError::StorageFailed))
}
fn now_ms() -> Result<i64, DomainError> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|v| i64::try_from(v.as_millis()).ok())
        .ok_or(DomainError::StorageFailed)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_list_tree<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionSessionInput,
) -> Result<Vec<CollectionNodeDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || -> Result<Vec<CollectionNodeDto>, DomainError> {
        svc.list_tree(&input.expected_session_id)?
            .into_iter()
            .map(TryInto::try_into)
            .collect()
    })
    .await
    .map_err(|_| error(DomainError::StorageFailed))?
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
    tokio::task::spawn_blocking(move || -> Result<CollectionNodeDto, DomainError> {
        svc.create(
            &input.expected_session_id,
            input.parent_id.as_deref(),
            &input.name,
            now_ms()?,
        )?
        .try_into()
    })
    .await
    .map_err(|_| error(DomainError::StorageFailed))?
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
    tokio::task::spawn_blocking(move || -> Result<CollectionNodeDto, DomainError> {
        svc.rename(
            &input.expected_session_id,
            &input.collection_id,
            &input.name,
            now_ms()?,
        )?
        .try_into()
    })
    .await
    .map_err(|_| error(DomainError::StorageFailed))?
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
    tokio::task::spawn_blocking(move || {
        svc.move_collection(
            &input.expected_session_id,
            &input.collection_id,
            input.new_parent_id.as_deref(),
            input.before_id.as_deref(),
        )
    })
    .await
    .map_err(|_| error(DomainError::StorageFailed))?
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
    tokio::task::spawn_blocking(
        move || -> Result<DeletedCollectionSnapshotDto, DomainError> {
            svc.delete(&input.expected_session_id, &input.collection_id)
                .map(Into::into)
        },
    )
    .await
    .map_err(|_| error(DomainError::StorageFailed))?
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
    tokio::task::spawn_blocking(move || svc.restore(&input.expected_session_id, snapshot))
        .await
        .map_err(|_| error(DomainError::StorageFailed))?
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
    tokio::task::spawn_blocking(move || {
        svc.delete_preview(&input.expected_session_id, &input.collection_id)
            .map(Into::into)
    })
    .await
    .map_err(|_| error(DomainError::StorageFailed))?
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_list_items<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionListItemsInput,
) -> Result<Vec<CollectionItemDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || -> Result<Vec<CollectionItemDto>, DomainError> {
        svc.list_items(
            &input.expected_session_id,
            &input.collection_id,
            input.include_descendants,
        )?
        .into_iter()
        .map(TryInto::try_into)
        .collect()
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
    tokio::task::spawn_blocking(move || -> Result<(), DomainError> {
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
    tokio::task::spawn_blocking(move || -> Result<(), DomainError> {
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
    tokio::task::spawn_blocking(
        move || -> Result<Vec<CollectionMembershipDto>, DomainError> {
            Ok(svc
                .entry_memberships(&input.expected_session_id, &input.entry_ids)?
                .into_iter()
                .map(Into::into)
                .collect())
        },
    )
    .await
    .map_err(|_| error(DomainError::StorageFailed))?
    .map_err(error)
}
