use super::*;
use crate::ipc::dto::library::*;
use mypikpak_domain::library::WorkSort;
#[tauri::command]
#[specta::specta]
pub async fn library_works_page<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryWorksPageInput,
) -> Result<LibraryWorksPageDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let sort = match input.sort.as_str() {
        "added" => WorkSort::Added,
        "releaseDate" => WorkSort::ReleaseDate,
        "code" => WorkSort::Code,
        "title" => WorkSort::Title,
        _ => return Err(IpcError::from(DomainError::InvalidInput)),
    };
    tokio::task::spawn_blocking(move || {
        svc.works_page(
            &input.expected_session_id,
            &input.filter.into(),
            sort,
            input.cursor.as_deref(),
            input.limit,
        )
        .map(|(works, next_cursor, total)| LibraryWorksPageDto {
            works: works.into_iter().map(Into::into).collect(),
            next_cursor,
            total,
        })
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)
}
#[tauri::command]
#[specta::specta]
pub async fn library_facets<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryFacetsInput,
) -> Result<Vec<LibraryFacetValueDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        svc.facets(
            &input.expected_session_id,
            &input.filter.into(),
            &input.kind,
            input.query.as_deref(),
            input.limit,
        )
        .map(|v| v.into_iter().map(Into::into).collect())
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)
}
#[tauri::command]
#[specta::specta]
pub async fn library_set_manual_code<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySetManualCodeInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        svc.set_manual_code(
            &input.expected_session_id,
            &input.folder_id,
            input.code.as_deref(),
            now(),
        )
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)
}
#[tauri::command]
#[specta::specta]
pub async fn library_sync_now<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<(u32, u32), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let session = input.expected_session_id.clone();
    let result = tokio::task::spawn_blocking(move || svc.sync_now(&input.expected_session_id))
        .await
        .map_err(|_| IpcError::from(DomainError::StorageFailed))?
        .map_err(IpcError::from)?;
    // An NFO-only modification need not change any discovery row. The
    // importer's pending_nfos query fences reads by entry_id + modified_at.
    if result.discovered > 0 {
        state.import_nfos(session);
    }
    Ok((result.discovered as u32, result.added as u32))
}
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
