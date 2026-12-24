use super::{
    fit::{WindowFitInput, compute_fit_logical_size},
    reveal::{RevealTrigger, ViewerReveal, WindowShower},
    service::{
        LANDSCAPE_SIZE, VIEWER_READY_FALLBACK, ViewerKind, ViewerReopenEvent, ViewerWindows,
        WarmSlots, viewer_window_build_options,
    },
};
use crate::{
    ipc::{access, error::IpcError},
    wiring::AppState,
};
use std::sync::{Arc, Mutex};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, Runtime, WebviewUrl, WebviewWindowBuilder,
    webview::Color,
};

/// Percent-encodes a `viewer.html` query component (RFC 3986 unreserved set).
/// Entry names travel free-form: `&`, `#`, `%`, spaces and CJK all need it.
fn encode_query_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(*byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Cold-open URL for a viewer window. VWR-B22a: a player window also carries
/// the early local-index entry name so the loading bar can show it before
/// bootstrap resolves; media windows are unchanged.
fn viewer_page_url(
    transparent: bool,
    attempt: u64,
    poster_handle: Option<&str>,
    title: &str,
) -> String {
    if !transparent {
        return format!("viewer.html?attempt={attempt}");
    }
    // VWR-B22b-R5: the poster handle is escaped like the entry name, so no
    // URL-significant character can ever reach the query from it.
    let poster = poster_handle.map_or(String::new(), |p| {
        format!("&poster={}", encode_query_component(p))
    });
    let name = if title.is_empty() {
        String::new()
    } else {
        format!("&name={}", encode_query_component(title))
    };
    format!("viewer.html?kind=player&attempt={attempt}{poster}{name}")
}

pub struct TauriViewerWindows<R: Runtime> {
    app: AppHandle<R>,
    warm: Mutex<WarmSlots>,
    reveal: Arc<ViewerReveal>,
}

struct AppShower<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> WindowShower for AppShower<R> {
    fn show_ready(&self, label: &str) {
        show_and_focus(&self.app, label);
    }

    fn announce_open(&self, label: &str) {
        // M8-R98b-2: this player window's open attempt was revealed (page
        // paint per VWR-B17, first frame, open error or the fallback). Tell
        // the workspace so the clicked list row can clear its spinner.
        let Some(state) = self.app.try_state::<AppState>() else {
            return;
        };
        let entry_id = state.playback.window_entry_id(label);
        state.feedback_hub.emit_open_outcome(
            &state.session,
            label,
            entry_id.as_deref(),
            "revealed",
        );
    }
}

impl<R: Runtime> TauriViewerWindows<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        let reveal_app = app.clone();
        Self {
            app,
            warm: Mutex::default(),
            reveal: Arc::new(ViewerReveal::new(
                Arc::new(AppShower { app: reveal_app }),
                VIEWER_READY_FALLBACK,
            )),
        }
    }

    fn schedule_fallback(&self, token: u64, label: &str) {
        let reveal = self.reveal.clone();
        let label = label.to_owned();
        let fallback_after = self.reveal.fallback_after();
        let tasks = self
            .app
            .try_state::<AppState>()
            .map(|state| state.tasks.clone())
            .unwrap_or_else(|| crate::wiring::registry().clone());
        let scope = self
            .app
            .try_state::<AppState>()
            .map(|state| state.account_scope())
            .unwrap_or(crate::wiring::TaskScope::Global);
        tasks.spawn("viewer.reveal_fallback", scope, async move {
            reveal.run_fallback(label, token, fallback_after).await;
        });
    }

    /// Makes the attempt's token pending again if a concurrent close cancelled
    /// it; `attempt == 0` means the impl does not pre-arm, so arm fresh here.
    fn ensure_attempt(&self, label: &str, player: bool, attempt: u64) -> u64 {
        if attempt == 0 {
            let (token, _) = self.reveal.arm(label, player);
            self.schedule_fallback(token, label);
            return token;
        }
        if self.reveal.ensure_armed(label, player, attempt) {
            self.schedule_fallback(attempt, label);
        }
        attempt
    }

    fn is_alive(&self, label: &str) -> bool {
        let Some(window) = self.app.get_webview_window(label) else {
            return false;
        };
        #[cfg(windows)]
        {
            window.hwnd().ok().is_some_and(|handle| unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::IsWindow(handle.0) != 0
            })
        }
        #[cfg(not(windows))]
        {
            let _ = window;
            true
        }
    }
}

impl<R: Runtime> ViewerWindows for TauriViewerWindows<R> {
    fn create(
        &self,
        label: &str,
        title: &str,
        transparent: bool,
        attempt: u64,
        poster_handle: Option<&str>,
    ) -> Result<(), IpcError> {
        access::require_viewer_window(label)?;
        let kind = if transparent {
            ViewerKind::Player
        } else {
            ViewerKind::Media
        };
        {
            let mut warm = mypikpak_core::sync::lock(&self.warm);
            warm.remove_warm(label);
            warm.active_kinds.insert(label.to_owned(), kind);
        }
        // VWR-B17 / PV2-P02: this attempt's token must be pending from here on
        // (the command armed before the core session started; a concurrent
        // close may have cancelled it, so re-insert and reschedule if needed).
        let attempt = self.ensure_attempt(label, transparent, attempt);
        if let Some(existing) = self.app.get_webview_window(label) {
            // Warm reuse: never hides; the reopened page paints the cover and
            // answers with this attempt's token.
            let _ = existing.set_title(title);
            let _ = existing.unminimize();
            // VWR-B17a-3: hand the early poster token to the warm page too; the
            // opaque handle rebuilds a window-scoped URL on the UI side.
            // LC-9: `emit` would reset every other open viewer as well.
            let _ = existing.emit_to(
                label,
                "viewer:reopen",
                ViewerReopenEvent {
                    attempt,
                    poster: poster_handle.map(str::to_owned),
                    name: (!title.is_empty()).then(|| title.to_owned()),
                },
            );
            return Ok(());
        }
        let options = viewer_window_build_options();
        // VWR-B17: player windows get the `kind=player` hint so the page can
        // paint the loading cover before bootstrap; both kinds get the
        // attempt token echoed back in `playback_viewer_ready`.
        let url = viewer_page_url(transparent, attempt, poster_handle, title);
        WebviewWindowBuilder::new(&self.app, label, WebviewUrl::App(url.into()))
            .title(title)
            .inner_size(LANDSCAPE_SIZE.0, LANDSCAPE_SIZE.1)
            .center()
            .prevent_overflow()
            .decorations(false)
            .transparent(transparent)
            .background_color(Color(
                options.background_rgba.0,
                options.background_rgba.1,
                options.background_rgba.2,
                options.background_rgba.3,
            ))
            .visible(options.visible)
            .build()
            .map(|_| ())
            .map_err(|_| {
                self.reveal.cancel(label);
                mypikpak_core::sync::lock(&self.warm)
                    .active_kinds
                    .remove(label);
                IpcError::window_failed()
            })
    }

    fn arm_reveal_for_open(&self, label: &str, player: bool) -> u64 {
        let (token, _) = self.reveal.arm(label, player);
        self.schedule_fallback(token, label);
        token
    }

    fn reveal_on_first_frame(&self, label: &str) {
        self.reveal.reveal(label, RevealTrigger::FirstFrame);
    }

    fn reveal_on_open_error(&self, label: &str) {
        self.reveal.reveal(label, RevealTrigger::Error);
    }

    fn cancel_reveal(&self, label: &str) {
        self.reveal.cancel(label);
    }

    fn take_warm(&self, kind: ViewerKind) -> Option<String> {
        let candidate = {
            let mut warm = mypikpak_core::sync::lock(&self.warm);
            warm.slot_mut(kind).take()
        }?;
        if self.is_alive(&candidate) {
            Some(candidate)
        } else {
            mypikpak_core::sync::lock(&self.warm)
                .active_kinds
                .remove(&candidate);
            None
        }
    }

    fn hide_or_close(&self, label: &str) {
        self.reveal.cancel(label);
        let Some(window) = self.app.get_webview_window(label) else {
            let mut warm = mypikpak_core::sync::lock(&self.warm);
            warm.remove_warm(label);
            warm.active_kinds.remove(label);
            return;
        };
        let should_hide = {
            let mut warm = mypikpak_core::sync::lock(&self.warm);
            let kind = warm
                .active_kinds
                .get(label)
                .copied()
                .unwrap_or(ViewerKind::Media);
            let slot = warm.slot_mut(kind);
            if slot.is_none() || slot.as_deref() == Some(label) {
                *slot = Some(label.to_owned());
                true
            } else {
                warm.active_kinds.remove(label);
                false
            }
        };
        if should_hide {
            let _ = window.emit_to(label, "viewer:reset", ());
            let _ = window.hide();
        } else {
            let _ = window.destroy();
        }
    }

    fn exists(&self, label: &str) -> bool {
        self.app.get_webview_window(label).is_some()
    }

    fn hwnd(&self, label: &str) -> Option<u64> {
        #[cfg(windows)]
        {
            self.app
                .get_webview_window(label)
                .and_then(|w| w.hwnd().ok())
                .map(|h| h.0 as u64)
        }
        #[cfg(not(windows))]
        {
            let _ = label;
            None
        }
    }

    fn close(&self, label: &str) {
        self.reveal.cancel(label);
        {
            let mut warm = mypikpak_core::sync::lock(&self.warm);
            warm.remove_warm(label);
            warm.active_kinds.remove(label);
        }
        if let Some(window) = self.app.get_webview_window(label) {
            let _ = window.destroy();
        }
    }

    fn show_when_ready_attempt(&self, label: &str, attempt: u64) {
        // VWR-B17: the page paint reveals every viewer kind — players show
        // their loading cover — but only with this attempt's token (PV2-P02).
        self.reveal.reveal_from_page(label, attempt);
    }

    fn destroy_all(&self) {
        let labels: Vec<String> = {
            let mut warm = mypikpak_core::sync::lock(&self.warm);
            let mut labels: Vec<String> = warm.active_kinds.keys().cloned().collect();
            if let Some(label) = warm.warm_media.take()
                && !labels.contains(&label)
            {
                labels.push(label);
            }
            if let Some(label) = warm.warm_player.take()
                && !labels.contains(&label)
            {
                labels.push(label);
            }
            warm.active_kinds.clear();
            labels
        };
        for label in &labels {
            self.reveal.cancel(label);
        }
        for label in labels {
            if let Some(window) = self.app.get_webview_window(&label) {
                let _ = window.destroy();
            }
        }
    }

    fn resize(&self, label: &str, media_width: u32, media_height: u32) -> Option<(f64, f64)> {
        if !access::is_valid_viewer_label(label) {
            return None;
        }
        let window = self.app.get_webview_window(label)?;
        let scale_factor = window.scale_factor().ok().unwrap_or(1.0);
        let current = window.inner_size().ok()?;
        let monitor = window
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| window.primary_monitor().ok().flatten());
        let (work_w, work_h) = monitor
            .map(|m| {
                let wa = m.work_area().size;
                (wa.width, wa.height)
            })
            .unwrap_or((
                (1920.0 * scale_factor) as u32,
                (1080.0 * scale_factor) as u32,
            ));
        let (target_w, target_h) = compute_fit_logical_size(WindowFitInput {
            current_physical_width: current.width,
            current_physical_height: current.height,
            scale_factor,
            work_area_physical_width: work_w,
            work_area_physical_height: work_h,
            media_width,
            media_height,
        })?;
        let _ = window.set_size(LogicalSize::new(target_w, target_h));
        Some((target_w, target_h))
    }

    fn set_fullscreen(&self, label: &str, fullscreen: bool) -> Result<bool, IpcError> {
        access::require_viewer_window(label)?;
        let window = self
            .app
            .get_webview_window(label)
            .ok_or_else(IpcError::window_failed)?;
        let _ = window.set_fullscreen(fullscreen);
        Ok(window.is_fullscreen().unwrap_or(false))
    }

    fn focus_workspace(&self) {
        if let Some(workspace) = self.app.get_webview_window("workspace") {
            let _ = workspace.unminimize();
            let _ = workspace.show();
            let _ = workspace.set_focus();
        }
    }
}

fn show_and_focus<R: Runtime>(app: &AppHandle<R>, label: &str) {
    crate::wiring::playback_timeline_mark("window_shown");
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[cfg(test)]
mod url_tests {
    use super::{encode_query_component, viewer_page_url};

    #[test]
    fn media_url_is_unchanged() {
        assert_eq!(
            viewer_page_url(false, 7, None, "x.mp4"),
            "viewer.html?attempt=7"
        );
    }

    #[test]
    fn player_url_keeps_pre_b22_shape_without_name_or_poster() {
        assert_eq!(
            viewer_page_url(true, 3, None, ""),
            "viewer.html?kind=player&attempt=3"
        );
        assert_eq!(
            viewer_page_url(true, 3, Some("abCD_-1234"), ""),
            "viewer.html?kind=player&attempt=3&poster=abCD_-1234"
        );
    }

    #[test]
    fn player_url_carries_encoded_entry_name() {
        let url = viewer_page_url(true, 1, None, "展览 & 100%#v2.mkv");
        assert_eq!(
            url,
            "viewer.html?kind=player&attempt=1&name=%E5%B1%95%E8%A7%88%20%26%20100%25%23v2.mkv"
        );
    }

    #[test]
    fn player_url_encodes_the_poster_handle() {
        assert_eq!(
            viewer_page_url(true, 3, Some("a/b?%c#&="), ""),
            "viewer.html?kind=player&attempt=3&poster=a%2Fb%3F%25c%23%26%3D"
        );
    }

    #[test]
    fn encoder_leaves_unreserved_and_escapes_the_rest() {
        assert_eq!(encode_query_component("aZ09-._~"), "aZ09-._~");
        assert_eq!(encode_query_component("a b+c?/d"), "a%20b%2Bc%3F%2Fd");
    }
}
