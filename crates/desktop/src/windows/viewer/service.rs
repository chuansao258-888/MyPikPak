use crate::{
    ipc::{access, error::IpcError},
    wiring::AppState,
};
use mypikpak_domain::playback::MediaCategory;
use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tauri::{AppHandle, Manager, Runtime};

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
pub(super) struct WarmSlots {
    pub(super) active_kinds: HashMap<String, ViewerKind>,
    pub(super) warm_media: Option<String>,
    pub(super) warm_player: Option<String>,
}

impl WarmSlots {
    pub(super) fn slot_mut(&mut self, kind: ViewerKind) -> &mut Option<String> {
        match kind {
            ViewerKind::Media => &mut self.warm_media,
            ViewerKind::Player => &mut self.warm_player,
        }
    }

    pub(super) fn remove_warm(&mut self, label: &str) {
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
    /// VWR-B17a-3: opaque `mypikpak-thumb` token for the target entry's
    /// thumbnail. The page rebuilds the window-scoped URL; raw URLs never
    /// travel here (VWR-B10).
    pub poster: Option<String>,
    /// VWR-B22a: the target entry's name when the host knows it; the loading
    /// bar shows it until bootstrap (and PlayerPage) take over.
    pub name: Option<String>,
}

pub trait ViewerWindows: Send + Sync {
    /// Builds or warm-reuses the window for one open attempt. `attempt` is the
    /// token returned by [`ViewerWindows::arm_reveal_for_open`] for this open;
    /// it reaches the page via the URL (cold build) or `viewer:reopen` (warm).
    /// `poster_handle` is the optional opaque thumbnail token for the entry
    /// being opened (VWR-B17a-3, VWR-B10).
    fn create(
        &self,
        label: &str,
        title: &str,
        transparent: bool,
        attempt: u64,
        poster_handle: Option<&str>,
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

#[derive(Default)]
pub struct DisabledViewerWindows;

impl ViewerWindows for DisabledViewerWindows {
    fn create(
        &self,
        _label: &str,
        _title: &str,
        _transparent: bool,
        _attempt: u64,
        _poster_handle: Option<&str>,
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
    let scope = app
        .try_state::<AppState>()
        .map(|state| state.account_scope())
        .unwrap_or(crate::wiring::TaskScope::Global);
    let tasks = app
        .try_state::<AppState>()
        .map(|state| state.tasks.clone())
        .unwrap_or_else(|| crate::wiring::registry().clone());
    tasks.spawn("viewer.close_requested", scope, async move {
        let state = app.state::<AppState>();
        state.playback.close_window(&label).await;
        state.media_handles.remove_window(&label);
        state.streams.remove_window(&label);
        // VWR-B17a-4: the early poster handle and any pending open barrier are
        // window-scoped and must be released exactly once on close.
        state.thumbnail_handles.remove_window(&label);
        // VWR-B22b: a close with an open still in flight destroys the window
        // (never warm), mirroring `playback_close_window`.
        if state.pending_viewer_opens.cancel(&label) {
            state.viewer_windows.close(&label);
        } else {
            state.viewer_windows.hide_or_close(&label);
        }
    });
}

pub fn on_window_destroyed<R: Runtime>(app: &AppHandle<R>, label: &str) {
    let state = app.state::<AppState>();
    state.streams.remove_window(label);
    state.media_handles.remove_window(label);
    state.thumbnail_handles.remove_window(label);
    state.pending_viewer_opens.cancel(label);
    if label == "workspace" {
        state.viewer_windows.destroy_all();
        return;
    }
    if access::is_valid_viewer_label(label) {
        state.viewer_windows.close(label);
        let playback = state.playback.clone();
        let owned_label = label.to_owned();
        let scope = state.account_scope();
        state
            .tasks
            .spawn("viewer.destroyed_close", scope, async move {
                playback.close_window(&owned_label).await;
            });
    }
}

pub async fn on_window_destroyed_async<R: Runtime>(app: &AppHandle<R>, label: &str) {
    let state = app.state::<AppState>();
    state.streams.remove_window(label);
    state.media_handles.remove_window(label);
    state.thumbnail_handles.remove_window(label);
    state.pending_viewer_opens.cancel(label);
    if access::is_valid_viewer_label(label) {
        state.playback.close_window(label).await;
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
