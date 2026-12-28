use serde::Serialize;
use specta::Type;

use super::*;
use crate::ipc::{command::timed_command, dto::library::LibrarySessionInput};

const SITE_OPEN_OPERATION: &str = "library_site_open";
const SITE_FORGET_OPERATION: &str = "library_site_forget";
const SITE_STATE_OPERATION: &str = "library_site_state";

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySiteOpenDto {
    pub passed: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySiteStateDto {
    pub known: bool,
    pub needed: bool,
}

#[tauri::command]
#[specta::specta]
pub async fn library_site_open<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<LibrarySiteOpenDto, IpcError> {
    let s = &input.expected_session_id;
    let _service = service(&window, &state, s)?;
    let browser = state.site_browser.clone();
    timed_command(
        &state,
        SITE_OPEN_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let browser = browser.ok_or(DomainError::UnsupportedCapability)?;
            Ok(LibrarySiteOpenDto {
                passed: browser.open().await?,
            })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_site_forget<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<(), IpcError> {
    let s = &input.expected_session_id;
    let _service = service(&window, &state, s)?;
    let browser = state.site_browser.clone();
    timed_command(
        &state,
        SITE_FORGET_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let browser = browser.ok_or(DomainError::UnsupportedCapability)?;
            browser.forget().await
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_site_state<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: LibrarySessionInput,
) -> Result<LibrarySiteStateDto, IpcError> {
    let s = &input.expected_session_id;
    let _service = service(&window, &state, s)?;
    let (known, needed) = state
        .site_browser
        .as_ref()
        .map_or((false, false), |browser| {
            (browser.known(), browser.needed())
        });
    timed_command(
        &state,
        SITE_STATE_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move { Ok(LibrarySiteStateDto { known, needed }) },
    )
    .await
}
