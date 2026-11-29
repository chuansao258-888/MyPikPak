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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowFitInput {
    pub current_physical_width: u32,
    pub current_physical_height: u32,
    pub scale_factor: f64,
    pub work_area_physical_width: u32,
    pub work_area_physical_height: u32,
    pub media_width: u32,
    pub media_height: u32,
}

/// Computes the target logical window size preserving the current logical long
/// edge, matching media aspect ratio, clamped to the monitor work area and
/// minimum 480x480 (M8-R38).
pub fn compute_fit_logical_size(input: WindowFitInput) -> Option<(f64, f64)> {
    if !input.scale_factor.is_finite()
        || input.scale_factor <= 0.0
        || input.current_physical_width == 0
        || input.current_physical_height == 0
        || input.work_area_physical_width == 0
        || input.work_area_physical_height == 0
        || input.media_width == 0
        || input.media_height == 0
    {
        return None;
    }
    let cur_w = f64::from(input.current_physical_width) / input.scale_factor;
    let cur_h = f64::from(input.current_physical_height) / input.scale_factor;
    let max_w =
        (f64::from(input.work_area_physical_width) / input.scale_factor).max(MIN_VIEWER_DIM);
    let max_h =
        (f64::from(input.work_area_physical_height) / input.scale_factor).max(MIN_VIEWER_DIM);
    let long = cur_w.max(cur_h).max(MIN_VIEWER_DIM);
    let mw = f64::from(input.media_width);
    let mh = f64::from(input.media_height);

    let (mut target_w, mut target_h) = if mw >= mh {
        let w = long.min(max_w);
        let h = (w * (mh / mw)).round();
        if h > max_h {
            let clamped_h = max_h;
            ((clamped_h * (mw / mh)).round().min(max_w), clamped_h)
        } else {
            (w, h)
        }
    } else {
        let h = long.min(max_h);
        let w = (h * (mw / mh)).round();
        if w > max_w {
            let clamped_w = max_w;
            (clamped_w, (clamped_w * (mh / mw)).round().min(max_h))
        } else {
            (w, h)
        }
    };

    target_w = target_w.round().max(MIN_VIEWER_DIM).min(max_w);
    target_h = target_h.round().max(MIN_VIEWER_DIM).min(max_h);
    Some((target_w, target_h))
}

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

pub trait ViewerWindows: Send + Sync {
    fn create(&self, label: &str, title: &str, transparent: bool) -> Result<(), IpcError>;
    fn exists(&self, label: &str) -> bool;
    fn hwnd(&self, _label: &str) -> Option<u64> {
        None
    }
    fn take_warm(&self, _kind: ViewerKind) -> Option<String> {
        None
    }
    /// Arms one open's reveal BEFORE the core session starts, so a warm
    /// window's first frame cannot arrive before its token (M8-R98-A).
    fn arm_reveal_for_open(&self, _label: &str, _restart_gated: bool) {}
    /// This open's first frame arrived; reveal a still-hidden player window.
    fn reveal_on_first_frame(&self, _label: &str) {}
    /// The open errored before a first frame; reveal so the error UI is visible.
    fn reveal_on_open_error(&self, _label: &str) {}
    /// The open failed before a window was built; drop its pending reveal.
    fn cancel_reveal(&self, _label: &str) {}
    fn hide_or_close(&self, label: &str) {
        self.close(label);
    }
    fn show_when_ready(&self, _label: &str) {}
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

    fn arm_reveal(&self, label: &str, restart_gated: bool) {
        let Some(token) = self.reveal.arm(label, restart_gated) else {
            return;
        };
        let reveal = self.reveal.clone();
        let label = label.to_owned();
        tauri::async_runtime::spawn(async move {
            reveal.run_fallback(label, token).await;
        });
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
    fn create(&self, label: &str, title: &str, transparent: bool) -> Result<(), IpcError> {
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
        if let Some(existing) = self.app.get_webview_window(label) {
            // Warm reuse: never hides; waits for this open's first frame.
            self.arm_reveal(label, transparent);
            let _ = existing.set_title(title);
            let _ = existing.unminimize();
            let _ = existing.emit("viewer:reopen", ());
            return Ok(());
        }
        self.arm_reveal(label, transparent);
        let options = viewer_window_build_options();
        WebviewWindowBuilder::new(&self.app, label, WebviewUrl::App("viewer.html".into()))
            .title(title)
            .inner_size(LANDSCAPE_SIZE.0, LANDSCAPE_SIZE.1)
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

    fn arm_reveal_for_open(&self, label: &str, restart_gated: bool) {
        self.arm_reveal(label, restart_gated);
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

    fn show_when_ready(&self, label: &str) {
        // M8-R95 page paint only reveals image/text viewers; a player window
        // stays hidden until its first frame (M8-R98-A) or the fallback.
        self.reveal.reveal(label, RevealTrigger::PagePaint);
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
    fn create(&self, _label: &str, _title: &str, _transparent: bool) -> Result<(), IpcError> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::viewer_reveal::ViewerRevealGate;

    #[test]
    fn r95_new_window_waits_for_ready_before_show() {
        let mut gate = ViewerRevealGate::default();
        assert!(gate.arm("viewer-1", false));
        let token = gate.token_of("viewer-1").unwrap();

        assert!(!gate.fallback("viewer-1", token.wrapping_add(1)));
        assert!(gate.try_reveal("viewer-1", RevealTrigger::PagePaint));
        assert!(!gate.fallback("viewer-1", token));
    }

    #[test]
    fn r95_fallback_reveals_after_the_ready_timeout() {
        let mut gate = ViewerRevealGate::default();
        assert!(gate.arm("viewer-1", true));
        let token = gate.token_of("viewer-1").unwrap();

        // M8-R98-A: the player window reuses the same M8-R95 fallback.
        assert_eq!(VIEWER_READY_FALLBACK, Duration::from_millis(1_500));
        assert!(gate.fallback("viewer-1", token));
        assert!(!gate.try_reveal("viewer-1", RevealTrigger::PagePaint));
    }

    #[test]
    fn r95_warm_reuse_waits_for_its_new_ready_signal() {
        let mut gate = ViewerRevealGate::default();
        let old_token = {
            assert!(gate.arm("viewer-1", true));
            gate.token_of("viewer-1").unwrap()
        };
        // Closing the warm window cancels; the reopen arms a fresh token.
        gate.cancel("viewer-1");
        assert!(gate.arm("viewer-1", true));
        let new_token = gate.token_of("viewer-1").unwrap();

        assert_ne!(old_token, new_token);
        assert!(!gate.fallback("viewer-1", old_token));
        // The reopened player window ignores page paint until its first frame.
        assert!(!gate.try_reveal("viewer-1", RevealTrigger::PagePaint));
        assert!(gate.try_reveal("viewer-1", RevealTrigger::FirstFrame));
        assert!(!gate.fallback("viewer-1", new_token));
    }

    #[test]
    fn r95_builder_contract_is_hidden_with_the_stage_background() {
        assert_eq!(
            viewer_window_build_options(),
            ViewerWindowBuildOptions {
                visible: false,
                background_rgba: (20, 24, 32, 255),
            }
        );
    }
}
