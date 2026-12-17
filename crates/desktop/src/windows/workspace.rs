use std::time::Duration;

use mypikpak_core::desktop_policy::CloseDecision;
use tauri::{DragDropEvent, Emitter, Manager, Runtime};

use crate::{
    ipc::dto::{CloseRequestedEventDto, UploadDragEventDto, UploadDroppedEventDto},
    wiring::AppState,
};

const UPLOAD_DRAG_EVENT: &str = "upload_drag";
const UPLOAD_DROPPED_EVENT: &str = "upload_dropped";

fn emit_upload_drag<R: Runtime>(window: &tauri::Window<R>, phase: &'static str) {
    let _ = window.emit_to(
        window.label(),
        UPLOAD_DRAG_EVENT,
        UploadDragEventDto { phase },
    );
}

/// TRF-DD01/DD02: native file drops on the workspace window. `Enter`/`Over`
/// drive the overlay (Over throttled to ≤ 1 per 100 ms); `Dropped` closes the
/// overlay and hands the paths to the Rust-side scan (they never leave Rust).
pub fn on_drag_drop<R: Runtime>(window: &tauri::Window<R>, event: &DragDropEvent) {
    if window.label() != "workspace" {
        return;
    }
    let state = window.app_handle().state::<AppState>();
    match event {
        DragDropEvent::Enter { .. } => {
            state.reset_upload_drag_throttle();
            emit_upload_drag(window, "over");
        }
        DragDropEvent::Over { .. } if state.allow_upload_drag_over() => {
            emit_upload_drag(window, "over");
        }
        DragDropEvent::Over { .. } => {}
        DragDropEvent::Leave => {
            state.reset_upload_drag_throttle();
            emit_upload_drag(window, "leave");
        }
        DragDropEvent::Drop { paths, .. } => {
            state.reset_upload_drag_throttle();
            emit_upload_drag(window, "leave");
            let handle = window.app_handle().clone();
            let label = window.label().to_string();
            let paths = paths.clone();
            state.tasks.spawn(
                "workspace.drop",
                crate::wiring::TaskScope::Global,
                async move {
                    let payload = {
                        let state = handle.state::<AppState>();
                        match state.accept_workspace_drop(&label, paths).await {
                            Some(Ok(drop_id)) => Some(UploadDroppedEventDto {
                                drop_id,
                                error: None,
                            }),
                            Some(Err(error)) => Some(UploadDroppedEventDto {
                                drop_id: String::new(),
                                error: Some(error),
                            }),
                            None => None,
                        }
                    };
                    if let Some(payload) = payload {
                        let _ = handle.emit_to(&label, UPLOAD_DROPPED_EVENT, &payload);
                    }
                },
            );
        }
        // `DragDropEvent` is non-exhaustive; unknown phases are ignored.
        &_ => {}
    }
}

pub fn activation_target<'a>(labels: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let labels: Vec<_> = labels.into_iter().collect();
    ["workspace", "login"]
        .into_iter()
        .find(|wanted| labels.contains(wanted))
}

/// DESK-R2a: closing a main window (once the close guard allowed it) quits the
/// app; viewer and auth-browser windows close alone.
pub fn exits_app_on_destroy(label: &str) -> bool {
    matches!(label, "workspace" | "login")
}

/// DESK-R4: before a login <-> workspace switch, the incoming window copies the
/// outgoing visible window's maximized state, or else its size and position.
pub fn take_place_of<R: Runtime>(
    incoming: &tauri::WebviewWindow<R>,
    outgoing: &tauri::WebviewWindow<R>,
) {
    if !outgoing.is_visible().unwrap_or(false) || outgoing.is_minimized().unwrap_or(false) {
        return;
    }
    if outgoing.is_maximized().unwrap_or(false) {
        let _ = incoming.maximize();
        return;
    }
    let _ = incoming.unmaximize();
    if let Ok(size) = outgoing.inner_size() {
        let _ = incoming.set_size(size);
    }
    if let Ok(position) = outgoing.outer_position() {
        let _ = incoming.set_position(position);
    }
}

/// DSK-START-01 (PV2-P04): activation must not show a main window before the
/// initial presentation; after it, behaviour is unchanged. (Before AppState is
/// managed there are no windows to show, so stay permissive.)
pub fn activation_allowed<R: Runtime>(app: &tauri::AppHandle<R>) -> bool {
    match app.try_state::<AppState>() {
        Some(state) => state.main_window_presented(),
        None => true,
    }
}

pub fn activate<R: Runtime>(app: &tauri::AppHandle<R>) {
    if !activation_allowed(app) {
        return;
    }
    let labels = app.webview_windows();
    if let Some(label) = activation_target(labels.keys().map(String::as_str))
        && let Some(window) = app.get_webview_window(label)
    {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn evaluate_close_request<R: Runtime>(
    app: &tauri::AppHandle<R>,
    label: &str,
) -> Option<CloseDecision> {
    if label != "workspace" {
        return None;
    }
    let state = app.state::<AppState>();
    let (queued, active) = state.transfer.queue_counts();
    let active_local = queued + active;
    let decision = state.evaluate_close_guard(active_local);
    if let CloseDecision::Request {
        generation,
        attempt,
    }
    | CloseDecision::Pending {
        generation,
        attempt,
    } = decision
    {
        let _ = app.emit_to(
            label,
            "close_requested",
            CloseRequestedEventDto {
                generation,
                active_count: active_local as u64,
            },
        );
        let handle = app.clone();
        state.tasks.spawn(
            "workspace.close_timeout",
            crate::wiring::TaskScope::Global,
            async move {
                tokio::time::sleep(Duration::from_secs(2)).await;
                handle
                    .state::<AppState>()
                    .mark_close_ui_unavailable(generation, attempt);
            },
        );
    }
    Some(decision)
}

pub fn on_close_requested<R: Runtime>(window: &tauri::Window<R>, api: &tauri::CloseRequestApi) {
    if matches!(
        evaluate_close_request(window.app_handle(), window.label()),
        Some(CloseDecision::Request { .. } | CloseDecision::Pending { .. })
    ) {
        api.prevent_close();
    }
}

#[cfg(test)]
mod tests {
    use super::{activation_target, exits_app_on_destroy};

    #[test]
    fn desk_r2a_main_windows_exit_app_others_do_not() {
        assert!(exits_app_on_destroy("workspace"));
        assert!(exits_app_on_destroy("login"));
        // The auth browser window is `login-<attempt id>` (wiring/auth_browser.rs).
        for other in ["viewer", "viewer-1", "login-1fa0-3", ""] {
            assert!(!exits_app_on_destroy(other), "{other}");
        }
    }

    #[test]
    fn workspace_wins_and_login_is_fallback() {
        assert_eq!(activation_target(["login", "workspace"]), Some("workspace"));
        assert_eq!(activation_target(["login"]), Some("login"));
        assert_eq!(activation_target(["viewer"]), None);
        assert_eq!(activation_target([]), None);
    }
}
