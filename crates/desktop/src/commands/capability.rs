use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{access, dto::CapabilitySnapshotDto, error::IpcError},
    wiring::AppState,
};

#[tauri::command]
#[specta::specta]
pub fn capability_get<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Result<CapabilitySnapshotDto, IpcError> {
    read_snapshot(window.label(), &state)
}

pub fn read_snapshot(label: &str, state: &AppState) -> Result<CapabilitySnapshotDto, IpcError> {
    access::require_window(label, &["login", "workspace"])?;
    Ok(state.capability_snapshot())
}
