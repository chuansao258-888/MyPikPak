use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowLabel, WindowScope, require_scope},
        dto::CapabilitySnapshotDto,
        error::IpcError,
    },
    wiring::AppState,
};

#[tauri::command]
#[specta::specta]
pub fn capability_get<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Result<CapabilitySnapshotDto, IpcError> {
    read_snapshot(&window, &state)
}

pub fn read_snapshot(
    window: impl WindowLabel,
    state: &AppState,
) -> Result<CapabilitySnapshotDto, IpcError> {
    // CLD-POP-4: the popup may read the capability snapshot; it gets no
    // workspace command beyond its own narrow set.
    require_scope(window, WindowScope::LoginOrWorkspaceOrClipPopup)?;
    Ok(state.capability_snapshot())
}
