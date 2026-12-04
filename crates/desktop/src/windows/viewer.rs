use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use mypikpak_domain::playback::MediaCategory;
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, Runtime, WebviewUrl, WebviewWindowBuilder,
    webview::Color,
};

use crate::{
    ipc::{access, error::IpcError},
    windows::viewer_reveal::{RevealTrigger, ViewerReveal, WindowShower},
    wiring::AppState,
};

pub const LANDSCAPE_SIZE: (f64, f64) = (1320.0, 860.0);
pub const MIN_VIEWER_DIM: f64 = 480.0;
pub const VIEWER_MAX_WINDOWS: usize = 16;
/// M8-R95: a viewer reveals at the latest this long after the page was armed.
/// VWR-B17 supersedes M8-R98b-1's separate 5 s player wait: the page-paint
/// fallback (this value) applies to every window kind, players included.
pub const VIEWER_READY_FALLBACK: Duration = Duration::from_millis(1_500);
const VIEWER_STAGE_BACKGROUND_RGBA: (u8, u8, u8, u8) = (20, 24, 32, 255);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewerWindowBuildOptions {
    pub visible: bool,
    pub background_rgba: (u8, u8, u8, u8),
}

pub const fn viewer_window_build_options() -> ViewerWindowBuildOptions {
    ViewerWindowBuildOptions {
        visible: false,
        background_rgba: VIEWER_STAGE_BACKGROUND_RGBA,
    }
}

// M8-R38 window-fit maths lives in `viewer_fit` (file-length rule); the paths
// tests and the resize caller use stay here.
pub use crate::windows::viewer_fit::{WindowFitInput, compute_fit_logical_size};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewerKind {
    Media,
    Player,
}

impl ViewerKind {
    pub fn from_category(category: MediaCategory) -> Self {
        match category {
            MediaCategory::Video | MediaCategory::Audio => Self::Player,
            MediaCategory::Image | MediaCategory::Text => Self::Media,
        }
    }

    pub fn is_transparent(self) -> bool {
        matches!(self, Self::Player)
    }
}

#[derive(Default)]
struct WarmSlots {
    active_kinds: HashMap<String, ViewerKind>,
    warm_media: Option<String>,
    warm_player: Option<String>,
}

impl WarmSlots {
    fn slot_mut(&mut self, kind: ViewerKind) -> &mut Option<String> {
        match kind {
            ViewerKind::Media => &mut self.warm_media,
            ViewerKind::Player => &mut self.warm_player,
        }
    }

    fn remove_warm(&mut self, label: &str) {
        if self.warm_media.as_deref() == Some(label) {
            self.warm_media = None;
        }
        if self.warm_player.as_deref() == Some(label) {
            self.warm_player = None;
        }
    }
}

/// Payload of the `viewer:reopen` event (VWR-B17 / PV2-P02): the window page
/// echoes this attempt token in `playback_viewer_ready`; the host ignores any
/// ready carrying a different token.
#[derive(Clone, Debug, serde::Serialize)]
pub struct ViewerReopenEvent {
    pub attempt: u64,
}

pub trait ViewerWindows: Send + Sync {
    /// Builds or warm-reuses the window for one open attempt. `attempt` is the
    /// token returned by [`ViewerWindows::arm_reveal_for_open`] for this open;
    /// it reaches the page via the URL (cold build) or `viewer:reopen` (warm).
    fn create(
        &self,
        label: &str,
        title: &str,
        transparent: bool,
        attempt: u64,
    ) -> Result<(), IpcError>;
    fn exists(&self, label: &str) -> bool;
    fn hwnd(&self, _label: &str) -> Option<u64> {
        None
    }
    fn take_warm(&self, _kind: ViewerKind) -> Option<String> {
        None
    }
    /// Arms one open attempt's reveal BEFORE the core session starts and
    /// returns its fresh token (PV2-P02): a warm window's signals cannot
    /// arrive before it, and the command hands the token to `create`.
    fn arm_reveal_for_open(&self, _label: &str, _player: bool) -> u64 {
        0
    }
    /// This open's first frame arrived; reveal a still-hidden player window
    /// (VWR-B17: normally the page paint already revealed it by now).
    fn reveal_on_first_frame(&self, _label: &str) {}
    /// The open errored before the window appeared; reveal so the error UI is visible.
    fn reveal_on_open_error(&self, _label: &str) {}
    /// The open failed before a window was built; drop its pending reveal.
    fn cancel_reveal(&self, _label: &str) {}
    fn hide_or_close(&self, label: &str) {
        self.close(label);
    }
    /// The page painted carrying this attempt token; a stale token reveals
    /// nothing (VWR-B17 / PV2-P02).
    fn show_when_ready_attempt(&self, _label: &str, _attempt: u64) {}
    fn close(&self, label: &str);
    fn destroy_all(&self) {}
    fn resize(&self, label: &str, media_width: u32, media_height: u32) -> Option<(f64, f64)>;
    fn set_fullscreen(&self, label: &str, fullscreen: bool) -> Result<bool, IpcError>;
    fn focus_workspace(&self);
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
        tauri::async_runtime::spawn(async move {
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
    ) -> Result<(), IpcError> {
        access::require_viewer_window(label)?;
        let kind = if transparent {
            ViewerKind::Player
        } else {
            ViewerKind::Media
        };
        {
            let mut warm = self.warm.lock().unwrap();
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
            let _ = existing.emit("viewer:reopen", ViewerReopenEvent { attempt });
            return Ok(());
        }
        let options = viewer_window_build_options();
        // VWR-B17: player windows get the `kind=player` hint so the page can
        // paint the loading cover before bootstrap; both kinds get the
        // attempt token echoed back in `playback_viewer_ready`.
        let url = if transparent {
            format!("viewer.html?kind=player&attempt={attempt}")
        } else {
            format!("viewer.html?attempt={attempt}")
        };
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
                self.warm.lock().unwrap().active_kinds.remove(label);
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
            let mut warm = self.warm.lock().unwrap();
            warm.slot_mut(kind).take()
        }?;
        if self.is_alive(&candidate) {
            Some(candidate)
        } else {
            self.warm.lock().unwrap().active_kinds.remove(&candidate);
            None
        }
    }

    fn hide_or_close(&self, label: &str) {
        self.reveal.cancel(label);
        let Some(window) = self.app.get_webview_window(label) else {
            let mut warm = self.warm.lock().unwrap();
            warm.remove_warm(label);
            warm.active_kinds.remove(label);
            return;
        };
        let should_hide = {
            let mut warm = self.warm.lock().unwrap();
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
            let _ = window.emit("viewer:reset", ());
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
            let mut warm = self.warm.lock().unwrap();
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
            let mut warm = self.warm.lock().unwrap();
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

#[derive(Default)]
pub struct DisabledViewerWindows;

impl ViewerWindows for DisabledViewerWindows {
    fn create(
        &self,
        _label: &str,
        _title: &str,
        _transparent: bool,
        _attempt: u64,
    ) -> Result<(), IpcError> {
        Err(IpcError::window_failed())
    }

    fn exists(&self, _label: &str) -> bool {
        false
    }

    fn close(&self, _label: &str) {}

    fn resize(&self, _label: &str, _media_width: u32, _media_height: u32) -> Option<(f64, f64)> {
        None
    }

    fn set_fullscreen(&self, _label: &str, _fullscreen: bool) -> Result<bool, IpcError> {
        Ok(false)
    }

    fn focus_workspace(&self) {}
}

pub fn allocate_viewer_label(counter: &AtomicU64) -> String {
    let id = counter.fetch_add(1, Ordering::Relaxed) + 1;
    format!("viewer-{id:x}")
}

pub fn on_window_close_requested<R: Runtime>(
    window: &tauri::Window<R>,
    api: &tauri::CloseRequestApi,
) {
    let label = window.label().to_owned();
    if !access::is_valid_viewer_label(&label) {
        return;
    }
    // M8-R83 + PERF-F05: release_once -> clear media handles/streams -> hide warm window (or destroy extra).
    api.prevent_close();
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        state.playback.close_window(&label).await;
        state.media_handles.remove_window(&label);
        state.streams.remove_window(&label);
        state.viewer_windows.hide_or_close(&label);
    });
}

pub fn on_window_destroyed<R: Runtime>(app: &AppHandle<R>, label: &str) {
    let state = app.state::<AppState>();
    state.streams.remove_window(label);
    state.media_handles.remove_window(label);
    if label == "workspace" {
        state.viewer_windows.destroy_all();
        return;
    }
    if access::is_valid_viewer_label(label) {
        state.viewer_windows.close(label);
        let playback = state.playback.clone();
        let owned_label = label.to_owned();
        tauri::async_runtime::spawn(async move {
            playback.close_window(&owned_label).await;
        });
    }
}

pub async fn on_window_destroyed_async<R: Runtime>(app: &AppHandle<R>, label: &str) {
    let state = app.state::<AppState>();
    state.streams.remove_window(label);
    state.media_handles.remove_window(label);
    if access::is_valid_viewer_label(label) {
        state.playback.close_window(label).await;
    }
}

// PERF-V2 P06 (L-01): the gate tests live in a sibling file.
#[cfg(test)]
#[path = "viewer_tests.rs"]
mod tests;
