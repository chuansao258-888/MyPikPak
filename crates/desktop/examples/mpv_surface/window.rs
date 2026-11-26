//! Win32 window creation for the probe surfaces: the off-screen pop-up and
//! child (M8-R52 placement rules live in `surface.rs`), the visible-mode
//! child (M8-R50) and the process/monitor enumeration the guard consumes.

use std::sync::atomic::{AtomicU32, Ordering};

use crate::surface::{Rect, offscreen_origin};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SurfaceMode {
    /// Stand-alone pop-up parked off-screen; mpv renders into it.
    Offscreen,
    /// Child window inside the off-screen pop-up; mpv renders into the
    /// child. The headless gate uses the pop-up directly, so this variant
    /// stays a supported-but-uncalled capability of the surface module.
    #[allow(dead_code)]
    OffscreenChild,
}

pub(crate) const CLASS_NAME: &str = "MpvProbeOffscreenWindow";
/// Process id used by the window enumeration callback (own process only).
static WATCHED_PID: AtomicU32 = AtomicU32::new(0);

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn last_error() -> u32 {
    unsafe {
        // SAFETY: GetLastError is always callable on this thread.
        windows_sys::Win32::Foundation::GetLastError()
    }
}

pub(crate) fn process_instance() -> *mut std::ffi::c_void {
    unsafe {
        // SAFETY: NULL retrieves the host process instance handle.
        windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null())
    }
}

/// Off-screen surface (pop-up, optionally with a child); destroyed on drop.
pub struct OffscreenSurface {
    hwnd: *mut std::ffi::c_void,
    child: *mut std::ffi::c_void,
}

// SAFETY: HWND operations are thread-safe; ownership of the created windows
// is unique to this struct (each destroyed exactly once on drop).
unsafe impl Send for OffscreenSurface {}

impl OffscreenSurface {
    pub fn create(mode: SurfaceMode, width: i32, height: i32) -> Result<Self, String> {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        let monitors = monitor_rects();
        let (x, y) = offscreen_origin(&monitors, width, height);
        register_class_once()?;
        let instance = process_instance();
        let title = wide("MpvProbeSurface");
        let class = wide(CLASS_NAME);
        // WS_POPUP without WS_EX_APPWINDOW: absent from the taskbar;
        // SW_SHOWNOACTIVATE: shown (the VO needs a real window surface) but
        // never activated, parked far outside every monitor (M8-R52).
        let hwnd = unsafe {
            // SAFETY: `title`/`class` outlive the call; the class is
            // registered with DefWindowProcW as its procedure.
            wm::CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                wm::WS_POPUP | wm::WS_CLIPCHILDREN,
                x,
                y,
                width,
                height,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err(format!(
                "CreateWindowExW(offscreen) failed: {}",
                last_error()
            ));
        }
        unsafe {
            // SAFETY: hwnd is the window created above; SHOWNOACTIVATE
            // never takes focus from the user.
            wm::ShowWindow(hwnd, wm::SW_SHOWNOACTIVATE);
        }
        let mut child = std::ptr::null_mut();
        if mode == SurfaceMode::OffscreenChild {
            child = unsafe {
                // SAFETY: parent hwnd is live and owned by this thread.
                wm::CreateWindowExW(
                    0,
                    class.as_ptr(),
                    title.as_ptr(),
                    wm::WS_CHILD | wm::WS_CLIPSIBLINGS,
                    0,
                    0,
                    width,
                    height,
                    hwnd,
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null(),
                )
            };
            if child.is_null() {
                unsafe {
                    // SAFETY: destroy the parent created above.
                    wm::DestroyWindow(hwnd);
                }
                return Err(format!("CreateWindowExW(child) failed: {}", last_error()));
            }
            unsafe {
                // SAFETY: child is the live child window.
                wm::ShowWindow(child, wm::SW_SHOWNOACTIVATE);
            }
        }
        Ok(Self { hwnd, child })
    }

    /// HWND handed to mpv `wid` before initialize (M8-R52: never 0).
    pub fn wid(&self) -> u64 {
        (if self.child.is_null() {
            self.hwnd
        } else {
            self.child
        }) as u64
    }

    /// Pumps this thread's window messages so the off-screen surface keeps a
    /// healthy queue while the probe waits (VO/D3D11 expectation).
    pub fn pump(&self) {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        loop {
            let mut msg: wm::MSG = unsafe {
                // SAFETY: a zeroed MSG is the documented pre-call state.
                std::mem::zeroed()
            };
            let got = unsafe {
                // SAFETY: msg is valid; NULL hwnd pumps this thread's queue.
                wm::PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, wm::PM_REMOVE)
            };
            if got == 0 {
                break;
            }
            unsafe {
                // SAFETY: PeekMessageW reported a valid message.
                wm::TranslateMessage(&msg);
                wm::DispatchMessageW(&msg);
            }
        }
    }
}

impl Drop for OffscreenSurface {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        if !self.child.is_null() {
            unsafe {
                // SAFETY: child was created by this object; destroyed before
                // its parent, exactly once (fields nulled after).
                wm::DestroyWindow(self.child);
            }
            self.child = std::ptr::null_mut();
        }
        if !self.hwnd.is_null() {
            unsafe {
                // SAFETY: hwnd was created by this object; drop runs once.
                wm::DestroyWindow(self.hwnd);
            }
            self.hwnd = std::ptr::null_mut();
        }
    }
}

pub(crate) fn register_class_once() -> Result<(), String> {
    use std::sync::Once;
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    static INIT: Once = Once::new();
    let mut result = Ok(());
    INIT.call_once(|| {
        let class = wide(CLASS_NAME);
        let wc = wm::WNDCLASSEXW {
            cbSize: std::mem::size_of::<wm::WNDCLASSEXW>() as u32,
            style: wm::CS_OWNDC,
            lpfnWndProc: Some(probe_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: process_instance(),
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        let atom = unsafe {
            // SAFETY: `class` outlives the call; wc references only static
            // data and the process instance handle.
            wm::RegisterClassExW(&wc)
        };
        // ERROR_CLASS_ALREADY_EXISTS = 1410 (an earlier phase won the race).
        if atom == 0 && last_error() != 1410 {
            result = Err(format!("RegisterClassExW failed: {}", last_error()));
        }
    });
    result
}

unsafe extern "system" fn probe_wnd_proc(
    hwnd: *mut std::ffi::c_void,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    unsafe {
        // SAFETY: DefWindowProcW is the correct default handler for a class
        // with no custom per-window state.
        windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

/// Every monitor rectangle of the desktop.
pub fn monitor_rects() -> Vec<Rect> {
    use windows_sys::Win32::Graphics::Gdi as gdi;
    let mut out: Vec<Rect> = Vec::new();
    unsafe extern "system" fn each(
        _monitor: *mut std::ffi::c_void,
        _dc: *mut std::ffi::c_void,
        rect: *mut windows_sys::Win32::Foundation::RECT,
        data: isize,
    ) -> i32 {
        // SAFETY: EnumDisplayMonitors passes a live RECT and the LPARAM we
        // supplied (a &mut Vec<Rect> for the duration of the call).
        unsafe {
            let out = &mut *(data as *mut Vec<Rect>);
            let r = &*rect;
            out.push(Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top));
        }
        1
    }
    let ok = unsafe {
        // SAFETY: `out` lives for the whole enumeration; the callback only
        // touches the pointer passed as LPARAM.
        gdi::EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(each),
            &raw mut out as isize,
        )
    };
    if ok == 0 {
        return Vec::new();
    }
    out
}

/// Enumerates all top-level windows owned by this process as (rect, visible).
pub fn process_windows() -> Vec<(Rect, bool)> {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    let mut out: Vec<(Rect, bool)> = Vec::new();
    unsafe extern "system" fn each(hwnd: *mut std::ffi::c_void, data: isize) -> i32 {
        // SAFETY: EnumWindows passes live HWNDs and our LPARAM is the &mut
        // Vec for the whole call.
        unsafe {
            let out = &mut *(data as *mut Vec<(Rect, bool)>);
            let mut window_pid = 0u32;
            wm::GetWindowThreadProcessId(hwnd, &mut window_pid);
            if window_pid != WATCHED_PID.load(Ordering::Relaxed) {
                return 1;
            }
            let mut rect = windows_sys::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if wm::GetWindowRect(hwnd, &mut rect) == 0 {
                return 1;
            }
            let visible = wm::IsWindowVisible(hwnd) != 0;
            out.push((
                Rect::new(
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                ),
                visible,
            ));
        }
        1
    }
    WATCHED_PID.store(std::process::id(), Ordering::Relaxed);
    unsafe {
        // SAFETY: `out` lives for the enumeration; WATCHED_PID is set above.
        wm::EnumWindows(Some(each), &raw mut out as isize);
    }
    out
}
