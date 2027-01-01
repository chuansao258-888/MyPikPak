// `#[tauri::command]` on async commands with reference arguments expands a
// dead type probe that calls the unreachable macro (tauri-macros wrapper.rs),
// so clippy::unreachable cannot be denied at crate root for these modules. The
// G0 BE-R8 ratchet still fails any raw unreachable/todo/unimplemented macro
// call here (desktop baseline 0).
#![allow(clippy::unreachable)]
pub mod account;
pub mod archive;
pub mod capability;
pub mod clip_share;
pub mod cloud;
pub mod collections;
pub mod diagnostics;
pub mod drive;
pub mod duplicates;
pub mod library;
pub mod page_snapshot;
pub mod pins;
pub mod play_history;
pub mod playback;
pub mod playback_media;
pub mod player;
pub mod search;
pub mod server_subtitle;
pub mod session;
pub mod settings;
pub mod share;
pub mod subtitle_ai;
pub mod transfers;
pub mod trash;
pub mod window;

#[allow(clippy::too_many_arguments)]
pub(crate) fn subscribe_account_changes<R, T, D, F>(
    window: &tauri::WebviewWindow<R>,
    state: &crate::wiring::AppState,
    expected_session_id: String,
    kind: crate::wiring::StreamKind,
    operation: &'static str,
    mut events: tokio::sync::mpsc::Receiver<T>,
    on_event: tauri::ipc::Channel<D>,
    scope_of: F,
) -> Result<(), crate::ipc::error::IpcError>
where
    R: tauri::Runtime,
    T: Send + Into<D> + 'static,
    D: serde::Serialize + Send + 'static,
    F: Fn(&T) -> &str + Send + 'static,
{
    crate::ipc::command::require_scope(window, crate::ipc::command::WindowScope::Workspace)?;
    state
        .session
        .committed_account(&expected_session_id)
        .map_err(|error| {
            crate::ipc::error::IpcError::drive(
                error,
                crate::ipc::error::DriveContext::Initial,
                operation,
            )
        })?;
    let label = window.label().to_owned();
    state.streams.abort(&label, kind.clone());
    let session = state.session.clone();
    let generation = state.streams.next_generation();
    state.streams.replace(&label, kind, generation, async move {
        while let Some(change) = events.recv().await {
            let Ok(account) = session.committed_account(&expected_session_id) else {
                break;
            };
            if account != scope_of(&change) {
                continue;
            }
            if on_event.send(change.into()).is_err() {
                break;
            }
        }
    });
    Ok(())
}
