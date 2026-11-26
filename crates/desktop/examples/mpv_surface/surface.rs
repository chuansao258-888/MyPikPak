//! Off-screen Win32 surfaces and the M8-R52 silent-probe guard.
//!
//! The probe window is never activated, never on the taskbar and placed
//! fully outside every monitor rectangle; a guard thread re-checks the
//! process window list every 100 ms. The pure rect helpers double as the
//! guard-table test seam.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::window::{monitor_rects, process_windows};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(left: i32, top: i32, width: i32, height: i32) -> Self {
        Self {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }
}

/// Exclusive interior overlap; touching edges do not count (a window that
/// merely abuts a monitor is not visible on it).
pub fn rect_intersects(a: &Rect, b: &Rect) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Distance beyond the virtual screen where the probe parks its window.
pub const OFFSCREEN_MARGIN: i32 = 4000;

/// Pure placement rule: park the window left of (or above) every monitor so
/// it cannot intersect any of them; with no monitors, use -32000.
pub fn offscreen_origin(monitors: &[Rect], width: i32, height: i32) -> (i32, i32) {
    if monitors.is_empty() {
        return (-32000, -32000);
    }
    let min_left = monitors.iter().map(|m| m.left).min().unwrap_or(0);
    let min_top = monitors.iter().map(|m| m.top).min().unwrap_or(0);
    if min_left.saturating_sub(width + OFFSCREEN_MARGIN) > i32::MIN + 1 {
        (min_left - width - OFFSCREEN_MARGIN, min_top)
    } else {
        (min_left, min_top - height - OFFSCREEN_MARGIN)
    }
}

/// Guard decision (M8-R52): every visible process window rect that
/// intersects a monitor must end the probe.
pub fn guard_violations(windows: &[(Rect, bool)], monitors: &[Rect]) -> Vec<Rect> {
    windows
        .iter()
        .filter(|(_, visible)| *visible)
        .flat_map(|(rect, _)| {
            monitors
                .iter()
                .filter(move |m| rect_intersects(rect, m))
                .map(move |_| *rect)
        })
        .collect()
}

/// Is this HWND (as handed to mpv `wid`) still a live window?
pub fn is_window(hwnd: u64) -> bool {
    unsafe {
        // SAFETY: IsWindow accepts arbitrary values and only reports whether
        // it is a currently valid window handle.
        windows_sys::Win32::UI::WindowsAndMessaging::IsWindow(hwnd as *mut std::ffi::c_void) != 0
    }
}

/// M8-R52 guard: samples every 100 ms and raises `fired` the first time a
/// visible process window intersects a monitor.
pub struct Guard {
    stop: Arc<AtomicBool>,
    pub fired: Arc<AtomicBool>,
    handle: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Guard {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let fired = Arc::new(AtomicBool::new(false));
        let (stop_t, fired_t) = (stop.clone(), fired.clone());
        let spawned = std::thread::Builder::new()
            .name("mpv-probe-guard".into())
            .spawn(move || {
                while !stop_t.load(Ordering::SeqCst) {
                    if !guard_violations(&process_windows(), &monitor_rects()).is_empty() {
                        fired_t.store(true, Ordering::SeqCst);
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            });
        Self {
            stop,
            fired,
            handle: std::sync::Mutex::new(spawned.ok()),
        }
    }

    /// Stops the guard thread, joining it within a bounded window.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.lock().unwrap().take() {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while !h.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stop();
    }
}
