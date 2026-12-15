use std::sync::Arc;

use mypikpak_core::clipboard::MainPresence;
use tauri::{
    AppHandle, Emitter, LogicalPosition, Manager, Runtime, WebviewUrl, WebviewWindowBuilder,
    webview::Color,
};

use super::{routing::clipboard_now_ms, runtime::ClipboardPopupHost};
use crate::{
    ipc::dto::ClipboardMagnetHitDto,
    platform::clipboard_listener,
    wiring::{AppState, ClipboardMagnetHit, diag_log},
};

/// CLD-POP-2: the compact card window (official client uses 412×707 for its
/// ambient preview; ours is sized to the compact card it actually renders).
const POPUP_SIZE: (f64, f64) = (440.0, 480.0);
const POPUP_STACK_OFFSET: f64 = 20.0;

/// Wires the native listener and the Tauri-side popup host into `AppState`.
/// CLD-POP-1 / R-CLD1b: the listener is always registered; preference and
/// session gating happen inside `AppState::on_clipboard_update`.
pub(crate) fn install<R: Runtime>(app: &AppHandle<R>) {
    let host: Arc<dyn ClipboardPopupHost> = Arc::new(TauriClipPopupHost { app: app.clone() });
    app.state::<AppState>().set_clip_popup_host(host);
    let callback_app = app.clone();
    let listener = clipboard_listener::start(Arc::new(move || {
        let app = callback_app.clone();
        tauri::async_runtime::spawn(async move {
            let now = clipboard_now_ms();
            app.state::<AppState>().on_clipboard_update(now).await;
        });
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

    fn open_popup(&self, label: String, summary: bool) -> bool {
        let stacked = self
            .app
            .webview_windows()
            .keys()
            .filter(|candidate| crate::ipc::access::is_clip_popup_label(candidate))
            .count() as f64;
        let title = if summary {
            "发现多个链接"
        } else {
            "添加云下载"
        };
        let built =
            WebviewWindowBuilder::new(&self.app, &label, WebviewUrl::App("index.html".into()))
                .title(title)
                .inner_size(POPUP_SIZE.0, POPUP_SIZE.1)
                .resizable(false)
                .decorations(false)
                .transparent(true)
                .background_color(Color(0, 0, 0, 0))
                .always_on_top(true)
                .skip_taskbar(true)
                .visible(false)
                .build();
        let window = match built {
            Ok(window) => window,
            Err(error) => {
                diag_log(
                    crate::wiring::DiagLogLevel::Warn,
                    "clip-popup",
                    &format!("open_failed label={label} err={error}"),
                );
                return false;
            }
        };
        if let Ok(Some(monitor)) = window.primary_monitor() {
            let area = monitor.work_area();
            let scale = monitor.scale_factor();
            // CLD-POP-2: official opens the first window centred (`center: true`)
            // and every further one 20 px below the previous one.
            let left = area.position.x as f64 / scale;
            let top = area.position.y as f64 / scale;
            let width = area.size.width as f64 / scale;
            let height = area.size.height as f64 / scale;
            let x = left + (width - POPUP_SIZE.0) / 2.0;
            let y = (top + (height - POPUP_SIZE.1) / 2.0 + stacked * POPUP_STACK_OFFSET)
                .min(top + height - POPUP_SIZE.1)
                .max(top);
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
