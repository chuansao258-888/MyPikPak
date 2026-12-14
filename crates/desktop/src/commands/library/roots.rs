use super::*;
use crate::ipc::dto::library::*;
#[tauri::command]
#[specta::specta]
pub async fn library_roots_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<Vec<LibraryRootDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        svc.roots(&input.expected_session_id)
            .map(|v| v.into_iter().map(Into::into).collect())
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)
}
#[tauri::command]
#[specta::specta]
pub async fn library_roots_import<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryRootsImportInput,
) -> Result<LibraryRootsImportDto, IpcError> {
    if input.content_kind != "jav" {
        return Err(IpcError::from(DomainError::InvalidInput));
    }
    let svc = service(&window, &state, &input.expected_session_id)?;
    let worker = svc.clone();
    let result = tokio::task::spawn_blocking(move || {
        let imported = svc.import_roots(&input.expected_session_id, &input.folder_ids, now())?;
        worker
            .request_sync(&input.expected_session_id)
            .map(|()| imported)
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)?;
    let (added, merged, already_in) = result;
    Ok(LibraryRootsImportDto {
        added,
        merged,
        already_in,
    })
}
#[tauri::command]
#[specta::specta]
pub async fn library_roots_merge_count<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryRootsMergeCountInput,
) -> Result<u32, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        svc.merge_count(&input.expected_session_id, &input.folder_ids)
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)
}
#[tauri::command]
#[specta::specta]
pub async fn library_root_remove<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryRootRemoveInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || svc.remove_root(&input.expected_session_id, &input.root_id))
        .await
        .map_err(|_| IpcError::from(DomainError::StorageFailed))?
        .map_err(IpcError::from)
}
#[tauri::command]
#[specta::specta]
pub async fn library_roots_contains<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryRootsContainsInput,
) -> Result<Vec<String>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        svc.roots_contains(&input.expected_session_id, &input.entry_ids)
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)
}
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
