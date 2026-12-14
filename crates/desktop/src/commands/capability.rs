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
    // CLD-POP-4: the popup may read the capability snapshot; it gets no
    // workspace command beyond its own narrow set.
    if !access::is_clip_popup_label(label) {
        access::require_window(label, &["login", "workspace"])?;
    }
    Ok(state.capability_snapshot())
}
