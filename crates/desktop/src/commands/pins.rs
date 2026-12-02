use crate::{
    ipc::{
        access,
        error::{DriveContext, IpcError},
    },
    wiring::AppState,
};
use mypikpak_domain::{drive::LocalPin, error::DomainError};
use serde::Deserialize;
use specta::Type;
use tauri::{Runtime, State, WebviewWindow};

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PinSessionInput {
    pub expected_session_id: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PinEntryInput {
    pub expected_session_id: String,
    pub pin: LocalPin,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnpinEntryInput {
    pub expected_session_id: String,
    pub entry_id: String,
}

fn error(error: DomainError) -> IpcError {
    IpcError::drive(error, DriveContext::Initial, "drive.local_pins")
}

#[tauri::command]
#[specta::specta]
pub async fn drive_list_pins<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PinSessionInput,
) -> Result<Vec<LocalPin>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(error)?;
    let pins = state
        .pins
        .clone()
        .ok_or_else(|| error(DomainError::StorageFailed))?;
    tokio::task::spawn_blocking(move || pins.list(&input.expected_session_id))
        .await
        .map_err(|_| error(DomainError::StorageFailed))?
        .map_err(error)
}
#[tauri::command]
#[specta::specta]
pub async fn drive_pin_entry<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PinEntryInput,
) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(error)?;
    let pins = state
        .pins
        .clone()
        .ok_or_else(|| error(DomainError::StorageFailed))?;
    if input.pin.pinned_at.unsigned_abs() > 9_007_199_254_740_991 {
        return Err(error(DomainError::InvalidInput));
    }
    tokio::task::spawn_blocking(move || pins.pin(&input.expected_session_id, &input.pin))
        .await
        .map_err(|_| error(DomainError::StorageFailed))?
        .map_err(error)
}
#[tauri::command]
#[specta::specta]
pub async fn drive_unpin_entry<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UnpinEntryInput,
) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(error)?;
    let pins = state
        .pins
        .clone()
        .ok_or_else(|| error(DomainError::StorageFailed))?;
    tokio::task::spawn_blocking(move || pins.unpin(&input.expected_session_id, &input.entry_id))
        .await
        .map_err(|_| error(DomainError::StorageFailed))?
        .map_err(error)
}
