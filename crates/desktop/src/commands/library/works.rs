use super::*;
use crate::ipc::command::run_blocking;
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
    run_blocking(move || {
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
    run_blocking(move || {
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
    let clock = state.clock.clone();
    run_blocking(move || {
        let now = i64::try_from(clock.unix_ms()).unwrap_or(0);
        svc.set_manual_code(
            &input.expected_session_id,
            &input.folder_id,
            input.code.as_deref(),
            now,
        )
    })
    .await
    .map_err(IpcError::from)
}
#[tauri::command]
#[specta::specta]
pub async fn library_sync_now<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    svc.request_sync(&input.expected_session_id)
        .map_err(IpcError::from)
}
