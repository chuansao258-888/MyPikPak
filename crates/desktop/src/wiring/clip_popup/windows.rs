use std::sync::Arc;

use mypikpak_core::clipboard::MainPresence;
use tauri::{
    AppHandle, Emitter, LogicalPosition, Manager, Runtime, WebviewUrl, WebviewWindowBuilder,
    webview::Color,
};

use super::{
    routing::clipboard_now_ms,
    runtime::{ClipPopupKind, ClipPopupShare, ClipboardPopupHost},
};
use crate::limits::{CLIP_POPUP_HEIGHT_PX, CLIP_POPUP_STACK_OFFSET, CLIP_POPUP_WIDTH_PX};
use crate::{
    ipc::dto::{ClipPopupShareDto, ClipboardMagnetHitDto},
    platform::clipboard_listener,
    wiring::{AppState, ClipboardMagnetHit},
};

// CLD-POP-2: the compact card window (official client uses 412×707 for its
// ambient preview; ours is sized to the card). CLD-PV-2 adds the preview
// line, so the height grows from 480 to 520 (R13 allows up to 560).
const SUMMARY_POPUP_LABEL: &str = "clip-popup-summary";

fn clamp_in(edge: f64, span: f64, size: f64, offset: f64) -> f64 {
    (edge + (span - size) / 2.0 + offset)
        .min(edge + span - size)
        .max(edge)
}

/// CLD-PV-1 (R12): pure popup placement. `area` is the monitor work area in
/// physical pixels, `scale` its factor; the result is logical. The first popup
/// is centred and each stacked one moves 20 px down, clamped to the work area.
fn popup_position(area: (i32, i32, u32, u32), scale: f64, stacked: usize) -> (f64, f64) {
    let (left, top, width, height) = (
        area.0 as f64 / scale,
        area.1 as f64 / scale,
        area.2 as f64 / scale,
        area.3 as f64 / scale,
    );
    let x = clamp_in(left, width, CLIP_POPUP_WIDTH_PX, 0.0);
    let y = clamp_in(
        top,
        height,
        CLIP_POPUP_HEIGHT_PX,
        stacked as f64 * CLIP_POPUP_STACK_OFFSET,
    );
    (x, y)
}

/// LC-119 R2: taskbar and window title for each popup kind.
fn popup_title(kind: ClipPopupKind) -> &'static str {
    match kind {
        ClipPopupKind::Link => "添加云下载",
        ClipPopupKind::Summary => "发现多个链接",
        ClipPopupKind::Share => "转存分享",
    }
}

/// R12: only per-link popups stack; the reused summary window never offsets a
/// first link popup.
fn stacked_link_popups<'a>(labels: impl Iterator<Item = &'a str>) -> usize {
    labels
        .filter(|label| {
            crate::ipc::access::is_clip_popup_label(label) && *label != SUMMARY_POPUP_LABEL
        })
        .count()
}

/// Wires the native listener and the Tauri-side popup host into `AppState`.
/// CLD-POP-1 / R-CLD1b: the listener is always registered; preference and
/// session gating happen inside `AppState::on_clipboard_update`.
pub(crate) fn install<R: Runtime>(app: &AppHandle<R>) {
    let host: Arc<dyn ClipboardPopupHost> = Arc::new(TauriClipPopupHost { app: app.clone() });
    app.state::<AppState>().set_clip_popup_host(host);
    let callback_app = app.clone();
    let tasks = app.state::<AppState>().tasks.clone();
    let listener = clipboard_listener::start(Arc::new(move || {
        let app = callback_app.clone();
        tasks.spawn(
            "clip_popup.update",
            mypikpak_core::tasks::TaskScope::Global,
            async move {
                let now = clipboard_now_ms();
                app.state::<AppState>().on_clipboard_update(now).await;
            },
        );
    }));
    // The listener lives for the whole process; dropping the handle only posts
    // the stop message.
    std::mem::forget(listener);
}

struct TauriClipPopupHost<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> ClipboardPopupHost for TauriClipPopupHost<R> {
    fn main_presence(&self) -> Option<MainPresence> {
        let window = self.app.get_webview_window("workspace")?;
        Some(MainPresence {
            visible: window.is_visible().unwrap_or(false),
            minimized: window.is_minimized().unwrap_or(false),
            focused: window.is_focused().unwrap_or(false),
        })
    }

    fn workspace_window_exists(&self) -> bool {
        self.app.get_webview_window("workspace").is_some()
    }

    fn emit_link_hit(&self, hit: ClipboardMagnetHit) {
        let payload = ClipboardMagnetHitDto::from(hit);
        let _ = self
            .app
            .emit_to("workspace", "clipboard://link-hit", &payload);
    }

    fn emit_open_create(&self, hits: Vec<ClipboardMagnetHit>) {
        let payload: Vec<ClipboardMagnetHitDto> =
            hits.into_iter().map(ClipboardMagnetHitDto::from).collect();
        let _ = self
            .app
            .emit_to("workspace", "clipboard://open-create", &payload);
    }

    fn emit_share_hit(&self, share: ClipPopupShare) {
        let payload = ClipPopupShareDto::from(share);
        let _ = self
            .app
            .emit_to("workspace", "clipboard://share-hit", &payload);
    }

    fn open_popup(&self, label: String, kind: ClipPopupKind) -> bool {
        let stacked = stacked_link_popups(self.app.webview_windows().keys().map(String::as_str));
        let title = popup_title(kind);
        let built =
            WebviewWindowBuilder::new(&self.app, &label, WebviewUrl::App("index.html".into()))
                .title(title)
                .inner_size(CLIP_POPUP_WIDTH_PX, CLIP_POPUP_HEIGHT_PX)
                .resizable(false)
                .maximizable(false)
                .decorations(false)
                .transparent(true)
                .background_color(Color(0, 0, 0, 0))
                .always_on_top(true)
                .skip_taskbar(false)
                .visible(false)
                .build();
        let window = match built {
            Ok(window) => window,
            Err(error) => {
                let error = error.to_string();
                crate::platform::diag::log_event(
                    crate::platform::diag::LogLevel::Warn,
                    "clip-popup",
                    &crate::platform::diag::DiagEvent {
                        op: "clip_popup.open",
                        code: "failed",
                        elapsed_ms: None,
                        fields: &[("label", label.as_str()), ("err", &error)],
                    },
                );
                return false;
            }
        };
        if let Ok(Some(monitor)) = window.primary_monitor() {
            let area = monitor.work_area();
            let (x, y) = popup_position(
                (
                    area.position.x,
                    area.position.y,
                    area.size.width,
                    area.size.height,
                ),
                monitor.scale_factor(),
                stacked,
            );
            let _ = window.set_position(LogicalPosition::new(x, y));
        }
        let _ = window.show();
        let _ = window.set_focus();
        true
    }

    fn popup_exists(&self, label: &str) -> bool {
        self.app.get_webview_window(label).is_some()
    }

    fn notify_payload_updated(&self, label: &str) {
        // F2: the stored payload already changed. The window reloads it and is
        // raised through always-on-top + show; `set_focus` is deliberately not
        // called so the foreground app keeps focus.
        let _ = self.app.emit_to(label, "clip-popup://payload-updated", ());
        if let Some(window) = self.app.get_webview_window(label) {
            let _ = window.show();
            let _ = window.set_always_on_top(true);
        }
    }

    fn close_popup(&self, label: &str) {
        if let Some(window) = self.app.get_webview_window(label) {
            let _ = window.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_popup_centred() {
        assert_eq!(popup_position((0, 0, 1920, 1040), 1.0, 0), (740.0, 260.0));
        // Physical work area on a 200% display.
        assert_eq!(popup_position((0, 0, 3840, 2080), 2.0, 0), (740.0, 260.0));
    }

    #[test]
    fn stacked_offset_20_clamped() {
        // 20 px per open link popup, clamped to the work-area bottom edge.
        assert_eq!(popup_position((0, 0, 1920, 1040), 1.0, 1), (740.0, 280.0));
        assert_eq!(popup_position((0, 0, 1920, 1040), 1.0, 100), (740.0, 520.0));
        // A very short work area clamps to its top edge.
        assert_eq!(popup_position((0, 0, 1920, 400), 1.0, 3), (740.0, 0.0));
    }

    #[test]
    fn summary_open_does_not_offset_first_link_popup() {
        assert_eq!(stacked_link_popups(["clip-popup-summary"].into_iter()), 0);
        assert_eq!(
            stacked_link_popups(["clip-popup-summary", "clip-popup-0"].into_iter()),
            1
        );
        let stacked = stacked_link_popups(["clip-popup-summary"].into_iter());
        assert_eq!(
            popup_position((0, 0, 1920, 1040), 1.0, stacked),
            (740.0, 260.0)
        );
    }

    #[test]
    fn x_clamped_on_narrow_work_area() {
        assert_eq!(popup_position((0, 0, 400, 1000), 1.0, 0).0, 0.0);
        assert_eq!(popup_position((-100, 0, 300, 1000), 1.0, 0).0, -100.0);
    }

    #[test]
    fn lc119_the_title_names_the_window() {
        assert_eq!(popup_title(ClipPopupKind::Link), "添加云下载");
        assert_eq!(popup_title(ClipPopupKind::Summary), "发现多个链接");
        assert_eq!(popup_title(ClipPopupKind::Share), "转存分享");
    }
}
