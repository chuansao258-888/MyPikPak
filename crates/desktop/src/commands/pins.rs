use crate::{
    ipc::{
        command::{WindowScope, require_scope, run_blocking, timed_command},
        dto::DriveApplyDefaultPinsDto,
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

const PIN_ENTRY_OPERATION: &str = "drive_pin_entry";
const UNPIN_ENTRY_OPERATION: &str = "drive_unpin_entry";
const APPLY_DEFAULT_PINS_OPERATION: &str = "drive_apply_default_pins";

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
    require_scope(&window, WindowScope::Workspace)?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(error)?;
    let pins = state
        .pins
        .clone()
        .ok_or_else(|| error(DomainError::StorageFailed))?;
    run_blocking(move || pins.list(&input.expected_session_id))
        .await
        .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn drive_apply_default_pins<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PinSessionInput,
) -> Result<DriveApplyDefaultPinsDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(error)?;
    let pins = state
        .pins
        .clone()
        .ok_or_else(|| error(DomainError::StorageFailed))?;
    let result = timed_command(&state, APPLY_DEFAULT_PINS_OPERATION, error, async move {
        run_blocking(move || pins.apply_defaults(&input.expected_session_id)).await
    })
    .await?;
    Ok(DriveApplyDefaultPinsDto {
        changed: result.changed,
        pending: result.pending,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn drive_pin_entry<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PinEntryInput,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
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
    timed_command(&state, PIN_ENTRY_OPERATION, error, async move {
        run_blocking(move || pins.pin(&input.expected_session_id, &input.pin)).await
    })
    .await
}
#[tauri::command]
#[specta::specta]
pub async fn drive_unpin_entry<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UnpinEntryInput,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(error)?;
    let pins = state
        .pins
        .clone()
        .ok_or_else(|| error(DomainError::StorageFailed))?;
    timed_command(&state, UNPIN_ENTRY_OPERATION, error, async move {
        run_blocking(move || pins.unpin(&input.expected_session_id, &input.entry_id)).await
    })
    .await
}
