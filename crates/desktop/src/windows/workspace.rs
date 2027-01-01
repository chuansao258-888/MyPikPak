use mypikpak_core::desktop_policy::CloseDecision;
use tauri::{DragDropEvent, Emitter, Manager, Runtime};

use crate::{
    ipc::dto::{CloseRequestedEventDto, UploadDragEventDto, UploadDroppedEventDto},
    wiring::AppState,
};

const UPLOAD_DRAG_EVENT: &str = "upload_drag";
const UPLOAD_DROPPED_EVENT: &str = "upload_dropped";

fn emit_upload_drag<R: Runtime>(
    window: &tauri::Window<R>,
    phase: &'static str,
    drop_token: Option<String>,
) {
    let _ = window.emit_to(
        window.label(),
        UPLOAD_DRAG_EVENT,
        UploadDragEventDto { phase, drop_token },
    );
}

/// LC-134 R1: every drop gets exactly one `upload_dropped` answer with the
/// same `drop_token` as phase `drop`, including when nothing can be taken.
fn drop_answer_payload(
    drop_token: String,
    outcome: Option<Result<String, crate::ipc::error::IpcError>>,
) -> UploadDroppedEventDto {
    match outcome {
        Some(Ok(drop_id)) => UploadDroppedEventDto {
            drop_id,
            drop_token,
            error: None,
        },
        Some(Err(error)) => UploadDroppedEventDto {
            drop_id: String::new(),
            drop_token,
            error: Some(error),
        },
        None => UploadDroppedEventDto {
            drop_id: String::new(),
            drop_token,
            error: None,
        },
    }
}

/// TRF-DD01/DD02: native file drops on the workspace window. `Enter`/`Over`
/// drive the overlay (Over throttled to ≤ 1 per 100 ms); `Drop` emits phase
/// `drop` with a token so the UI records the target immediately, then hands
/// the paths to the Rust-side scan (they never leave Rust).
pub fn on_drag_drop<R: Runtime>(window: &tauri::Window<R>, event: &DragDropEvent) {
    if window.label() != "workspace" {
        return;
    }
    let state = window.app_handle().state::<AppState>();
    match event {
        DragDropEvent::Enter { .. } => {
            state.reset_upload_drag_throttle();
            emit_upload_drag(window, "over", None);
        }
        DragDropEvent::Over { .. } if state.allow_upload_drag_over() => {
            emit_upload_drag(window, "over", None);
        }
        DragDropEvent::Over { .. } => {}
        DragDropEvent::Leave => {
            state.reset_upload_drag_throttle();
            emit_upload_drag(window, "leave", None);
        }
        DragDropEvent::Drop { paths, .. } => {
            state.reset_upload_drag_throttle();
            let Some(drop_token) = state.new_drop_token() else {
                emit_upload_drag(window, "leave", None);
                return;
            };
            emit_upload_drag(window, "drop", Some(drop_token.clone()));
            let handle = window.app_handle().clone();
            let label = window.label().to_string();
            let paths = paths.clone();
            state.tasks.spawn(
                "workspace.drop",
                crate::wiring::TaskScope::Global,
                async move {
                    let payload = {
                        let state = handle.state::<AppState>();
                        let outcome = state.accept_workspace_drop(&label, paths).await;
                        drop_answer_payload(drop_token, outcome)
                    };
                    let _ = handle.emit_to(&label, UPLOAD_DROPPED_EVENT, &payload);
                },
            );
        }
        // `DragDropEvent` is non-exhaustive; unknown phases are ignored.
        &_ => {}
    }
}

/// F4: prefer the visible main window (a second start during login used to
/// raise the hidden workspace instead of the visible login window).
pub fn activation_target<'a>(
    windows: impl IntoIterator<Item = (&'a str, bool)>,
) -> Option<&'a str> {
    let windows: Vec<_> = windows.into_iter().collect();
    let find = |wanted: &str| windows.iter().find(|(label, _)| *label == wanted);
    let visible = |wanted: &str| {
        find(wanted)
            .filter(|(_, is_visible)| *is_visible)
            .map(|(label, _)| *label)
    };
    visible("workspace")
        .or_else(|| visible("login"))
        .or_else(|| find("workspace").map(|(label, _)| *label))
        .or_else(|| find("login").map(|(label, _)| *label))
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
    let windows = app.webview_windows();
    let labels: Vec<(&str, bool)> = windows
        .iter()
        .map(|(label, window)| (label.as_str(), window.is_visible().unwrap_or(false)))
        .collect();
    if let Some(label) = activation_target(labels)
        && let Some(window) = app.get_webview_window(label)
    {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        crate::wiring::captcha_challenge::clear_human_check_needs_window();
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
    let active_local = state.transfer.local_transfer_count();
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
                mypikpak_core::retry::sleep_for(crate::limits::CLOSE_REQUEST_GRACE).await;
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
    use super::{UploadDragEventDto, activation_target, drop_answer_payload, exits_app_on_destroy};
    use crate::ipc::error::IpcError;
    use mypikpak_domain::error::DomainError;

    #[test]
    fn lc134_every_drop_is_answered_once() {
        let ok = drop_answer_payload("tok-1".into(), Some(Ok("drop-1".into())));
        assert_eq!(ok.drop_token, "tok-1");
        assert_eq!(ok.drop_id, "drop-1");
        assert!(ok.error.is_none());

        let err = drop_answer_payload(
            "tok-2".into(),
            Some(Err(IpcError::transfer(
                DomainError::UploadLimitExceeded,
                "transfer.take_dropped_sources",
            ))),
        );
        assert_eq!(err.drop_token, "tok-2");
        assert!(err.drop_id.is_empty());
        assert!(err.error.is_some());

        let none = drop_answer_payload("tok-3".into(), None);
        assert_eq!(none.drop_token, "tok-3");
        assert!(none.drop_id.is_empty());
        assert!(none.error.is_none());

        let over = serde_json::to_value(UploadDragEventDto {
            phase: "over",
            drop_token: None,
        })
        .unwrap();
        assert!(over.get("dropToken").is_none());
        let leave = serde_json::to_value(UploadDragEventDto {
            phase: "leave",
            drop_token: None,
        })
        .unwrap();
        assert!(leave.get("dropToken").is_none());
        let drop = serde_json::to_value(UploadDragEventDto {
            phase: "drop",
            drop_token: Some("tok-4".into()),
        })
        .unwrap();
        assert_eq!(drop["dropToken"], "tok-4");
    }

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
        assert_eq!(
            activation_target([("login", true), ("workspace", true)]),
            Some("workspace")
        );
        assert_eq!(
            activation_target([("login", true), ("workspace", false)]),
            Some("login"),
            "a second start during login shows the visible login window"
        );
        assert_eq!(
            activation_target([("login", false), ("workspace", true)]),
            Some("workspace")
        );
        assert_eq!(
            activation_target([("login", false), ("workspace", false)]),
            Some("workspace"),
            "without a visible window keep the old workspace preference"
        );
        assert_eq!(activation_target([("login", true)]), Some("login"));
        assert_eq!(activation_target([("viewer", true)]), None);
        assert_eq!(activation_target([]), None);
    }
}
