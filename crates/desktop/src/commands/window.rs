use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{access, error::IpcError, window_dto::WindowCloseRequestInput},
    wiring::AppState,
};

#[tauri::command]
#[specta::specta]
pub fn window_ack_close_request<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: WindowCloseRequestInput,
) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    if state.ack_close_request(input.generation) {
        Ok(())
    } else {
        Err(IpcError::stale_request())
    }
}

#[tauri::command]
#[specta::specta]
pub fn window_confirm_close<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: WindowCloseRequestInput,
) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    if !state.confirm_close_request(input.generation) {
        return Err(IpcError::stale_request());
    }
    if window.close().is_err() {
        state.revoke_close_permit();
        return Err(IpcError::close_failed());
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn window_cancel_close<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: WindowCloseRequestInput,
) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    if state.cancel_close_request(input.generation) {
        Ok(())
    } else {
        Err(IpcError::stale_request())
    }
}
