use super::*;
use crate::ipc::dto::library::*;
use mypikpak_core::library::write::WritePorts;
use std::time::Duration;

const NFO_REWRITE_DELAY: Duration = Duration::from_secs(2);

fn schedule_nfo_writes(
    session: String,
    svc: std::sync::Arc<LibraryService>,
    ports: WritePorts,
    op_ids: Vec<String>,
) {
    if op_ids.is_empty() {
        return;
    }
    tokio::spawn(async move {
        tokio::time::sleep(NFO_REWRITE_DELAY).await;
        for op_id in op_ids {
            let _ = svc.write_retry(&session, &op_id, &ports).await;
        }
    });
}

#[tauri::command]
#[specta::specta]
pub async fn library_entities_page<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryEntitiesPageInput,
) -> Result<LibraryEntitiesPageDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        svc.entities_page(
            &input.expected_session_id,
            &input.kind,
            &input.sort,
            input.cursor.as_deref(),
            input.query.as_deref(),
            input.limit.unwrap_or(200),
        )
        .map(Into::into)
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn library_work_detail<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryWorkDetailInput,
) -> Result<LibraryWorkDetailDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        svc.work_detail(&input.expected_session_id, &input.folder_id)
            .map(Into::into)
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)
}

/// L31: one invoke for the tag dialog's per-work metadata.
#[tauri::command]
#[specta::specta]
pub async fn library_work_details<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryWorkDetailsInput,
) -> Result<Vec<LibraryWorkDetailDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    tokio::task::spawn_blocking(move || {
        svc.work_details(&input.expected_session_id, &input.folder_ids)
            .map(|details| details.into_iter().map(Into::into).collect())
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn library_tags_edit<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryTagsEditInput,
) -> Result<LibraryTagsEditDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let ports = super::scrape::writes(window, &state)?;
    let session = input.expected_session_id.clone();
    let worker = svc.clone();
    let result = tokio::task::spawn_blocking(move || {
        worker.tags_edit(
            &input.expected_session_id,
            &input.request_id,
            &input.folder_ids,
            &input.add,
            &input.remove,
        )
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)?;
    let dto = LibraryTagsEditDto::from(result);
    schedule_nfo_writes(session, svc, ports, dto.op_ids.clone());
    Ok(dto)
}

#[tauri::command]
#[specta::specta]
pub async fn library_tag_rename<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryTagRenameInput,
) -> Result<LibraryTagRenameDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let ports = super::scrape::writes(window, &state)?;
    let session = input.expected_session_id.clone();
    let worker = svc.clone();
    let result = tokio::task::spawn_blocking(move || {
        worker.tag_rename(
            &input.expected_session_id,
            input.entity_id,
            &input.name,
            input.confirm_merge,
        )
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)?;
    let dto = LibraryTagRenameDto::from(result);
    schedule_nfo_writes(session, svc, ports, dto.op_ids.clone());
    Ok(dto)
}

#[tauri::command]
#[specta::specta]
pub async fn library_tag_delete<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryTagDeleteInput,
) -> Result<LibraryTagDeleteDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let ports = super::scrape::writes(window, &state)?;
    let session = input.expected_session_id.clone();
    let worker = svc.clone();
    let result = tokio::task::spawn_blocking(move || {
        worker.tag_delete(&input.expected_session_id, input.entity_id)
    })
    .await
    .map_err(|_| IpcError::from(DomainError::StorageFailed))?
    .map_err(IpcError::from)?;
    let dto = LibraryTagDeleteDto::from(result);
    schedule_nfo_writes(session, svc, ports, dto.op_ids.clone());
    Ok(dto)
}
