//! Shared runtime state and the single command dispatcher for the visible
//! and smoke modes (MPV-01/02/03): both the WebView protocol handler and
//! the smoke driver call `handle_command`, so they exercise one path.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::child_surface::VisibleChildSurface;
use crate::events::Inbox;
use crate::manual::{self, ProbeCommand};
use crate::player::Player;
use tauri::{AppHandle, Manager};

/// Cached window geometry (physical pixels), updated from window events so
/// the protocol thread can answer without touching the window.
pub struct WinCache {
    pub w: AtomicU32,
    pub h: AtomicU32,
    pub scale_bits: AtomicU64,
    pub fullscreen: AtomicBool,
    pub resizes: AtomicU32,
}

/// Shared state driven by the protocol handler and the window events.
pub struct VisibleState {
    pub app: Mutex<Option<AppHandle>>,
    pub session: Mutex<Option<(Player, Inbox)>>,
    pub manual_path: PathBuf,
    pub surface_child: Mutex<Option<VisibleChildSurface>>,
    pub win: WinCache,
    /// The probe window's HWND (0 until setup caches it); the smoke
    /// self-guard uses it to distinguish "our window met a monitor" from
    /// transient WebView2-internal top-levels.
    pub probe_hwnd: AtomicU64,
    pub ready: AtomicBool,
    pub state_hits: AtomicU64,
}

/// Resize the mpv child surface to the current client size (MPV-02: the
/// child follows resize, fullscreen and scale-factor changes).
pub fn sync_child(state: &Arc<VisibleState>) {
    let w = state.win.w.load(Ordering::Relaxed) as i32;
    let h = state.win.h.load(Ordering::Relaxed) as i32;
    if let Some(child) = state.surface_child.lock().unwrap().as_ref() {
        let _ = child.set_size(w, h);
    }
}

/// JSON body for the page status line (polling also proves same-origin
/// fetch works on the mpvprobe scheme, MPV-04).
pub fn state_json(state: &VisibleState) -> serde_json::Value {
    let (paused, time_pos) = match state.session.lock().unwrap().as_ref() {
        Some((player, _)) => (
            player.get_property_flag("pause").unwrap_or(true),
            player.get_property_double("time-pos").unwrap_or(0.0),
        ),
        None => (true, 0.0),
    };
    let surf = state
        .surface_child
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|c| c.rect());
    let win_w = state.win.w.load(Ordering::Relaxed);
    let win_h = state.win.h.load(Ordering::Relaxed);
    serde_json::json!({
        "scale": f64::from_bits(state.win.scale_bits.load(Ordering::Relaxed)),
        "winW": win_w,
        "winH": win_h,
        "surfW": surf.map(|(w, _)| w.max(0) as u32).unwrap_or(win_w),
        "surfH": surf.map(|(_, h)| h.max(0) as u32).unwrap_or(win_h),
        "fullscreen": state.win.fullscreen.load(Ordering::Relaxed),
        "paused": paused,
        "timePos": time_pos,
    })
}

/// The single command dispatcher: used by the protocol handler (page) and
/// by the smoke driver, so both exercise the same code path.
pub fn handle_command(state: &Arc<VisibleState>, cmd: ProbeCommand) -> Option<Vec<u8>> {
    match cmd {
        ProbeCommand::Ready => {
            state.ready.store(true, Ordering::SeqCst);
            None
        }
        ProbeCommand::State => {
            state.state_hits.fetch_add(1, Ordering::SeqCst);
            Some(state_json(state).to_string().into_bytes())
        }
        ProbeCommand::Play | ProbeCommand::Pause | ProbeCommand::SeekRelative(_) => {
            let guard = state.session.lock().unwrap();
            if let Some((player, _)) = guard.as_ref() {
                let r = match &cmd {
                    ProbeCommand::Play => player.set_property_string("pause", "no"),
                    ProbeCommand::Pause => player.set_property_string("pause", "yes"),
                    ProbeCommand::SeekRelative(s) => player
                        .command_async(
                            &["seek", &s.to_string(), "relative"],
                            Duration::from_secs(5),
                        )
                        .map(|_| ()),
                    _ => Ok(()),
                };
                let _ = r;
            }
            None
        }
        ProbeCommand::ToggleFullscreen => {
            // MPV-01: real toggle on the main thread; the cached state and
            // the Resized event keep the page and the child surface in sync.
            let holder = state.app.lock().unwrap().clone();
            let st = state.clone();
            if let Some(app) = holder {
                let mover = app.clone();
                let _ = app.run_on_main_thread(move || {
                    let now = st.win.fullscreen.load(Ordering::Relaxed);
                    if let Some(w) = mover.get_webview_window("probe") {
                        let _ = w.set_fullscreen(!now);
                    }
                    st.win.fullscreen.store(!now, Ordering::Relaxed);
                    sync_child(&st);
                });
            }
            None
        }
        ProbeCommand::Quit => {
            // Flush manual.json, release the player exactly once, exit 0.
            flush_manual(state);
            if let Some((player, _)) = state.session.lock().unwrap().take() {
                let _ = player.close();
            }
            std::process::exit(0);
        }
        ProbeCommand::Record(rec) => {
            let existing = std::fs::read(&state.manual_path)
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
            let doc = manual::merge_manual(existing, &rec);
            let _ = manual::write_manual(&state.manual_path, &doc);
            None
        }
        ProbeCommand::Invalid => None,
    }
}

/// Re-serializes manual.json so the last verdicts are flushed before exit.
pub fn flush_manual(state: &Arc<VisibleState>) {
    let existing = std::fs::read(&state.manual_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let doc = existing.unwrap_or_else(|| serde_json::json!({ "schemaVersion": 1, "manual": {} }));
    let _ = manual::write_manual(&state.manual_path, &doc);
}
