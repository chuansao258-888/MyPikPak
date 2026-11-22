use mypikpak_core::drive::{GET_OPERATION, LIST_OPERATION};
use mypikpak_domain::drive::EntryId;
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        access,
        dto::{DriveEntryDetailDto, DriveGetInputDto, DriveListInputDto, DrivePageDto},
        error::{DriveContext, IpcError},
    },
    wiring::AppState,
};

#[tauri::command]
#[specta::specta]
pub async fn drive_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveListInputDto,
) -> Result<DrivePageDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let context = if input.cursor.is_some() {
        DriveContext::Append
    } else {
        DriveContext::Initial
    };
    let expected = input.expected_session_id.clone();
    state
        .drive
        .list_directory(&expected, input.into())
        .await
        .and_then(DrivePageDto::try_from)
        .map_err(|error| IpcError::drive(error, context, LIST_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn drive_get<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveGetInputDto,
) -> Result<DriveEntryDetailDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .drive
        .get_entry(&input.expected_session_id, &EntryId(input.entry_id))
        .await
        .and_then(DriveEntryDetailDto::try_from)
        .map_err(|error| IpcError::drive(error, DriveContext::Details, GET_OPERATION))
}
