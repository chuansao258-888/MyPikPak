use tauri::{Manager, Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, timed_command_sync},
        dto::WindowCloseRequestInput,
        error::IpcError,
    },
    wiring::{self, AppState},
};

const ACK_CLOSE_REQUEST_OPERATION: &str = "window_ack_close_request";
const CONFIRM_CLOSE_OPERATION: &str = "window_confirm_close";
const CANCEL_CLOSE_OPERATION: &str = "window_cancel_close";

/// DSK-START-01 (PV2-P06): the login/workspace page reports its first paint.
/// The commit loop never shows a main window before this signal (or the
/// 1.5 s fallback), so the app start shows no blank/white window.
#[tauri::command]
#[specta::specta]
pub fn window_main_ready<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::LoginOrWorkspace)?;
    let label = if window.label() == "workspace" {
        "workspace"
    } else {
        "login"
    };
    if state.startup_main_painted(label) {
        wiring::startup::present_main_window(window.app_handle(), label);
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn window_ack_close_request<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: WindowCloseRequestInput,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command_sync(
        &state,
        ACK_CLOSE_REQUEST_OPERATION,
        |error: IpcError| error,
        || {
            if state.ack_close_request(input.generation) {
                Ok(())
            } else {
                Err(IpcError::stale_request())
            }
        },
    )
}

#[tauri::command]
#[specta::specta]
pub fn window_confirm_close<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: WindowCloseRequestInput,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command_sync(
        &state,
        CONFIRM_CLOSE_OPERATION,
        |error: IpcError| error,
        || {
            if !state.confirm_close_request(input.generation) {
                return Err(IpcError::stale_request());
            }
            if window.close().is_err() {
                state.revoke_close_permit();
                return Err(IpcError::close_failed());
            }
            Ok(())
        },
    )
}

#[tauri::command]
#[specta::specta]
pub fn window_cancel_close<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: WindowCloseRequestInput,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command_sync(
        &state,
        CANCEL_CLOSE_OPERATION,
        |error: IpcError| error,
        || {
            if state.cancel_close_request(input.generation) {
                Ok(())
            } else {
                Err(IpcError::stale_request())
            }
        },
    )
}
