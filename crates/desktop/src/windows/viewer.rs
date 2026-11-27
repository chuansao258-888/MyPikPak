use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use mypikpak_domain::playback::MediaCategory;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

use crate::{
    ipc::{access, error::IpcError},
    wiring::AppState,
};

pub const LANDSCAPE_SIZE: (f64, f64) = (1320.0, 860.0);
pub const MIN_VIEWER_DIM: f64 = 480.0;
pub const VIEWER_MAX_WINDOWS: usize = 16;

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
    fn hide_or_close(&self, label: &str) {
        self.close(label);
    }
    fn close(&self, label: &str);
    fn destroy_all(&self) {}
    fn resize(&self, label: &str, media_width: u32, media_height: u32) -> Option<(f64, f64)>;
    fn sync_surface_size(&self, _label: &str, _width: u32, _height: u32) {}
    fn set_fullscreen(&self, label: &str, fullscreen: bool) -> Result<bool, IpcError>;
    fn focus_workspace(&self);
}

pub struct TauriViewerWindows<R: Runtime> {
    app: AppHandle<R>,
    warm: Mutex<WarmSlots>,
    video_surfaces: Mutex<HashMap<String, super::video_surface::VideoChildSurface>>,
}

impl<R: Runtime> TauriViewerWindows<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self {
            app,
            warm: Mutex::default(),
            video_surfaces: Mutex::default(),
        }
    }

    fn ensure_video_surface(&self, label: &str) -> Result<(), IpcError> {
        if self.video_surfaces.lock().unwrap().contains_key(label) {
            return Ok(());
        }
        let window = self
            .app
            .get_webview_window(label)
            .ok_or_else(IpcError::window_failed)?;
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let win_clone = window.clone();
        window
            .run_on_main_thread(move || {
                let res = (|| {
                    #[cfg(windows)]
                    let parent_hwnd = win_clone
                        .hwnd()
                        .map(|h| h.0 as u64)
                        .map_err(|_| IpcError::window_failed())?;
                    #[cfg(not(windows))]
                    let parent_hwnd = 0u64;
                    let size = win_clone
                        .inner_size()
                        .map_err(|_| IpcError::window_failed())?;
                    super::video_surface::VideoChildSurface::attach(
                        parent_hwnd,
                        size.width as i32,
                        size.height as i32,
                    )
                })();
                let _ = tx.send(res);
            })
            .map_err(|_| IpcError::window_failed())?;
        let surface = rx.recv().map_err(|_| IpcError::window_failed())??;
        self.video_surfaces
            .lock()
            .unwrap()
            .insert(label.to_owned(), surface);
        Ok(())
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
            if transparent && let Err(err) = self.ensure_video_surface(label) {
                self.warm.lock().unwrap().active_kinds.remove(label);
                return Err(err);
            }
            let _ = existing.set_title(title);
            let _ = existing.unminimize();
            let _ = existing.show();
            let _ = existing.set_focus();
            let _ = existing.emit("viewer:reopen", ());
            return Ok(());
        }
        let built =
            WebviewWindowBuilder::new(&self.app, label, WebviewUrl::App("viewer.html".into()))
                .title(title)
                .inner_size(LANDSCAPE_SIZE.0, LANDSCAPE_SIZE.1)
                .decorations(false)
                .transparent(transparent)
                .build()
                .map_err(|_| {
                    self.warm.lock().unwrap().active_kinds.remove(label);
                    IpcError::window_failed()
                })?;
        if transparent && let Err(err) = self.ensure_video_surface(label) {
            self.warm.lock().unwrap().active_kinds.remove(label);
            let _ = built.destroy();
            return Err(err);
        }
        Ok(())
    }

    fn take_warm(&self, kind: ViewerKind) -> Option<String> {
        let candidate = {
            let mut warm = self.warm.lock().unwrap();
            warm.slot_mut(kind).take()
        }?;
        if self.exists(&candidate) {
            Some(candidate)
        } else {
            self.warm.lock().unwrap().active_kinds.remove(&candidate);
            None
        }
    }

    fn hide_or_close(&self, label: &str) {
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
        if let Some(surface) = self.video_surfaces.lock().unwrap().get(label) {
            return Some(surface.wid());
        }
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

    fn sync_surface_size(&self, label: &str, width: u32, height: u32) {
        if let Some(surface) = self.video_surfaces.lock().unwrap().get(label) {
            surface.resize(width as i32, height as i32);
        }
    }

    fn close(&self, label: &str) {
        self.video_surfaces.lock().unwrap().remove(label);
        {
            let mut warm = self.warm.lock().unwrap();
            warm.remove_warm(label);
            warm.active_kinds.remove(label);
        }
        if let Some(window) = self.app.get_webview_window(label) {
            let _ = window.destroy();
        }
    }

    fn destroy_all(&self) {
        self.video_surfaces.lock().unwrap().clear();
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
