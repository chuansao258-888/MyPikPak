use super::*;
use crate::limits::NFO_REWRITE_DELAY;
use crate::{
    ipc::command::{run_blocking, timed_command},
    ipc::dto::library::*,
};
use mypikpak_core::library::write::WritePorts;

const TAGS_EDIT_OPERATION: &str = "library_tags_edit";
const TAG_RENAME_OPERATION: &str = "library_tag_rename";
const TAG_DELETE_OPERATION: &str = "library_tag_delete";

/// B4: shared NFO rewrite scheduler used by both the page IPC commands and the
/// control pipe; holds a control busy-gauge guard until every rewrite finishes.
pub(crate) fn schedule_nfo_writes(
    tasks: &mypikpak_core::tasks::TaskRegistry,
    session: String,
    svc: std::sync::Arc<LibraryService>,
    ports: WritePorts,
    op_ids: Vec<String>,
) {
    if op_ids.is_empty() {
        return;
    }
    let work = crate::wiring::control::busy_gauge().enter_request();
    tasks.spawn(
        "library.nfo_writes",
        mypikpak_core::tasks::TaskScope::Global,
        async move {
            let _work = work;
            mypikpak_core::retry::sleep_for(NFO_REWRITE_DELAY).await;
            for op_id in op_ids {
                let _ = svc.write_retry(&session, &op_id, &ports).await;
            }
        },
    );
}

#[tauri::command]
#[specta::specta]
pub async fn library_entities_page<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibraryEntitiesPageInput,
) -> Result<LibraryEntitiesPageDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        svc.entities_page(
            &input.expected_session_id,
            &input.kind,
            &input.sort,
            input.cursor.as_deref(),
            input.query.as_deref(),
            input.limit.unwrap_or(200),
        )
        .map(|page| LibraryEntitiesPageDto::from_page(page, &input.kind))
    })
    .await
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
    run_blocking(move || {
        svc.work_detail(&input.expected_session_id, &input.folder_id)
            .map(Into::into)
    })
    .await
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
    run_blocking(move || {
        svc.work_details(&input.expected_session_id, &input.folder_ids)
            .map(|details| details.into_iter().map(Into::into).collect())
    })
    .await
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
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        TAGS_EDIT_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let session = input.expected_session_id.clone();
            let worker = svc.clone();
            let result = run_blocking(move || {
                worker.tags_edit(
                    &input.expected_session_id,
                    &input.request_id,
                    &input.folder_ids,
                    &input.add,
                    &input.remove,
                )
            })
            .await?;
            let dto = LibraryTagsEditDto::from(result);
            schedule_nfo_writes(&state_ref.tasks, session, svc, ports, dto.op_ids.clone());
            Ok(dto)
        },
    )
    .await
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
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        TAG_RENAME_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let session = input.expected_session_id.clone();
            let worker = svc.clone();
            let result = run_blocking(move || {
                worker.tag_rename(
                    &input.expected_session_id,
                    input.entity_id,
                    &input.name,
                    input.confirm_merge,
                )
            })
            .await?;
            let dto = LibraryTagRenameDto::from(result);
            schedule_nfo_writes(&state_ref.tasks, session, svc, ports, dto.op_ids.clone());
            Ok(dto)
        },
    )
    .await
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
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        TAG_DELETE_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let session = input.expected_session_id.clone();
            let worker = svc.clone();
            let result = run_blocking(move || {
                worker.tag_delete(&input.expected_session_id, input.entity_id)
            })
            .await?;
            let dto = LibraryTagDeleteDto::from(result);
            schedule_nfo_writes(&state_ref.tasks, session, svc, ports, dto.op_ids.clone());
            Ok(dto)
        },
    )
    .await
}
