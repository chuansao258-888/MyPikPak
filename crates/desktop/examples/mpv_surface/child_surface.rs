//! Windows-only helpers for the visible/smoke modes (MPV-01/02/03): the
//! child mpv surface HWND, window rect queries and the off-screen parking
//! of the smoke window. Split from `window.rs` to keep every module under
//! the 450-line review cap (MPR-05).

use crate::window::{
    CLASS_NAME, last_error, monitor_rects, process_instance, register_class_once, wide,
};

/// Visible-mode child HWND (M8-R50 `--surface child`): an ordinary child of
/// the Tauri window, used only when the user runs `--visible`.
pub struct VisibleChildSurface {
    hwnd: *mut std::ffi::c_void,
}

// SAFETY: HWND creation/destruction is thread-safe; ownership is unique.
unsafe impl Send for VisibleChildSurface {}

impl VisibleChildSurface {
    pub fn attach(parent: u64, width: i32, height: i32) -> Result<Self, String> {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        register_class_once()?;
        let class = wide(CLASS_NAME);
        let title = wide("MpvProbeChild");
        let parent_ptr = parent as *mut std::ffi::c_void;
        let hwnd = unsafe {
            // SAFETY: parent is the live Tauri window HWND; strings outlive.
            wm::CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                wm::WS_CHILD | wm::WS_CLIPSIBLINGS,
                0,
                0,
                width,
                height,
                parent_ptr,
                std::ptr::null_mut(),
                process_instance(),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err(format!(
                "CreateWindowExW(visible child) failed: {}",
                last_error()
            ));
        }
        unsafe {
            // SAFETY: hwnd is the live child window; the user owns focus.
            wm::ShowWindow(hwnd, wm::SW_SHOW);
            // Keep the mpv child BELOW the WebView2 child so the transparent
            // overlay composites on top of the video (MPV-04 transparency).
            // SAFETY: hwnd is this live child; HWND_BOTTOM is a valid sentinel.
            wm::SetWindowPos(
                hwnd,
                wm::HWND_BOTTOM,
                0,
                0,
                0,
                0,
                wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOACTIVATE,
            );
        }
        Ok(Self { hwnd })
    }

    pub fn wid(&self) -> u64 {
        self.hwnd as u64
    }

    /// Resize the child to the window's current client size (physical px).
    pub fn set_size(&self, width: i32, height: i32) -> Result<(), String> {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        let ok = unsafe {
            // SAFETY: hwnd is live; SWP_NOZORDER keeps the WebView above.
            wm::SetWindowPos(
                self.hwnd,
                std::ptr::null_mut(),
                0,
                0,
                width,
                height,
                wm::SWP_NOMOVE | wm::SWP_NOZORDER | wm::SWP_NOACTIVATE,
            )
        };
        if ok == 0 {
            return Err(format!("SetWindowPos(child) failed: {}", last_error()));
        }
        Ok(())
    }

    pub fn rect(&self) -> Option<(i32, i32)> {
        let f = window_frame(self.hwnd as u64)?;
        Some((f.right - f.left, f.bottom - f.top))
    }
}

impl Drop for VisibleChildSurface {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        if !self.hwnd.is_null() {
            unsafe {
                // SAFETY: created by this object; destroyed once (field
                // nulled after) while the parent window still outlives it.
                wm::DestroyWindow(self.hwnd);
            }
            self.hwnd = std::ptr::null_mut();
        }
    }
}

/// Full outer window rect in physical screen pixels (smoke self-guard).
pub fn window_frame(hwnd: u64) -> Option<crate::surface::Rect> {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    let mut r = windows_sys::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let ok = unsafe {
        // SAFETY: GetWindowRect accepts any value and writes a valid RECT.
        wm::GetWindowRect(hwnd as *mut std::ffi::c_void, &mut r)
    };
    if ok == 0 {
        return None;
    }
    Some(crate::surface::Rect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    })
}

/// Move an existing window fully outside every monitor and show it without
/// activation (smoke mode, MPV-03; same placement rule as headless).
pub fn place_offscreen_and_show(hwnd: u64, width: i32, height: i32) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    let monitors = monitor_rects();
    let (x, y) = crate::surface::offscreen_origin(&monitors, width, height);
    let h = hwnd as *mut std::ffi::c_void;
    let ok = unsafe {
        // SAFETY: hwnd is the live smoke window; coordinates are off-screen.
        wm::SetWindowPos(h, wm::HWND_TOPMOST, x, y, width, height, wm::SWP_NOACTIVATE)
    };
    if ok == 0 {
        return Err(format!("SetWindowPos(offscreen) failed: {}", last_error()));
    }
    unsafe {
        // SAFETY: hwnd is live; SHOWNOACTIVATE never steals focus.
        wm::ShowWindow(h, wm::SW_SHOWNOACTIVATE);
    }
    Ok(())
}
