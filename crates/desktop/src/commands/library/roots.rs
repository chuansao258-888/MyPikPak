use super::*;
use crate::ipc::command::run_blocking;
use crate::ipc::dto::library::*;
#[tauri::command]
#[specta::specta]
pub async fn library_roots_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<Vec<LibraryRootDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        svc.roots(&input.expected_session_id)
            .map(|v| v.into_iter().map(Into::into).collect())
    })
    .await
    .map_err(IpcError::from)
}
#[tauri::command]
#[specta::specta]
pub async fn library_roots_import<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryRootsImportInput,
) -> Result<LibraryRootsImportDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    if input.content_kind != "jav" {
        return Err(IpcError::from(DomainError::InvalidInput));
    }
    let clock = state.clock.clone();
    let worker = svc.clone();
    let result = run_blocking(move || {
        let now = i64::try_from(clock.unix_ms()).unwrap_or(0);
        let imported = svc.import_roots(&input.expected_session_id, &input.folder_ids, now)?;
        worker
            .request_sync(&input.expected_session_id)
            .map(|()| imported)
    })
    .await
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
    run_blocking(move || svc.merge_count(&input.expected_session_id, &input.folder_ids))
        .await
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
    run_blocking(move || svc.remove_root(&input.expected_session_id, &input.root_id))
        .await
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
    run_blocking(move || svc.roots_contains(&input.expected_session_id, &input.entry_ids))
        .await
        .map_err(IpcError::from)
}
