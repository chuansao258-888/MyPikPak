#![cfg(windows)]

use std::ffi::c_void;
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Once};
use std::time::Duration;

use mypikpak_desktop::platform::mpv::MpvLib;
use mypikpak_desktop::platform::mpv::ffi::{MpvApi, MpvEvent, MpvHandle, MpvNode};

pub struct CountingApi {
    pub inner: Arc<MpvLib>,
    pub terminate_calls: Arc<AtomicUsize>,
}

impl MpvApi for CountingApi {
    unsafe fn create(&self) -> *mut MpvHandle {
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.create() }
    }
    unsafe fn initialize(&self, h: *mut MpvHandle) -> c_int {
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.initialize(h) }
    }
    unsafe fn terminate_destroy(&self, h: *mut MpvHandle) {
        self.terminate_calls.fetch_add(1, Ordering::SeqCst);
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.terminate_destroy(h) }
    }
    unsafe fn set_property_string(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        v: *const c_char,
    ) -> c_int {
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.set_property_string(h, n, v) }
    }
    unsafe fn set_property(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        f: c_int,
        d: *const c_void,
    ) -> c_int {
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.set_property(h, n, f, d) }
    }
    unsafe fn command(&self, h: *mut MpvHandle, args: *const *const c_char) -> c_int {
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.command(h, args) }
    }
    unsafe fn command_node_async(&self, h: *mut MpvHandle, ud: u64, args: *const MpvNode) -> c_int {
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.command_node_async(h, ud, args) }
    }
    unsafe fn observe_property(
        &self,
        h: *mut MpvHandle,
        ud: u64,
        n: *const c_char,
        f: c_int,
    ) -> c_int {
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.observe_property(h, ud, n, f) }
    }
    unsafe fn wait_event(&self, h: *mut MpvHandle, t: f64) -> *const MpvEvent {
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.wait_event(h, t) }
    }
    unsafe fn error_string(&self, e: c_int) -> *const c_char {
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.error_string(e) }
    }
    unsafe fn free(&self, p: *mut c_void) {
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.free(p) }
    }
    unsafe fn free_node_contents(&self, n: *mut MpvNode) {
        // SAFETY: Delegates directly to verified `MpvLib`.
        unsafe { self.inner.free_node_contents(n) }
    }
    fn client_api_version(&self) -> u64 {
        self.inner.client_api_version()
    }
}

#[derive(Clone, Copy)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(l: i32, t: i32, w: i32, h: i32) -> Self {
        Self {
            left: l,
            top: t,
            right: l + w,
            bottom: t + h,
        }
    }
    pub fn intersects(&self, o: &Self) -> bool {
        self.left < o.right && o.left < self.right && self.top < o.bottom && o.top < self.bottom
    }
}

pub fn offscreen_origin(monitors: &[Rect], w: i32, h: i32) -> (i32, i32) {
    if monitors.is_empty() {
        return (-32000, -32000);
    }
    let min_l = monitors.iter().map(|m| m.left).min().unwrap_or(0);
    let min_t = monitors.iter().map(|m| m.top).min().unwrap_or(0);
    if min_l.saturating_sub(w + 4000) > i32::MIN + 1 {
        (min_l - w - 4000, min_t)
    } else {
        (min_l, min_t - h - 4000)
    }
}

pub fn monitor_rects() -> Vec<Rect> {
    use windows_sys::Win32::Graphics::Gdi as gdi;
    let mut out: Vec<Rect> = Vec::new();
    unsafe extern "system" fn each(
        _: *mut c_void,
        _: *mut c_void,
        r: *mut windows_sys::Win32::Foundation::RECT,
        data: isize,
    ) -> i32 {
        // SAFETY: `data` points to `out` for the duration of EnumDisplayMonitors.
        unsafe {
            let out = &mut *(data as *mut Vec<Rect>);
            let r = &*r;
            out.push(Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top));
        }
        1
    }
    // SAFETY: `out` lives for the entire call.
    unsafe {
        gdi::EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(each),
            &raw mut out as isize,
        );
    }
    out
}

static WATCHED_PID: AtomicU32 = AtomicU32::new(0);

pub fn process_windows() -> Vec<(Rect, bool)> {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    let mut out: Vec<(Rect, bool)> = Vec::new();
    unsafe extern "system" fn each(hwnd: *mut c_void, data: isize) -> i32 {
        // SAFETY: `data` points to `out` for the duration of EnumWindows.
        unsafe {
            let out = &mut *(data as *mut Vec<(Rect, bool)>);
            let mut pid = 0u32;
            wm::GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != WATCHED_PID.load(Ordering::Relaxed) {
                return 1;
            }
            let mut r = std::mem::zeroed();
            if wm::GetWindowRect(hwnd, &mut r) != 0 {
                let vis = wm::IsWindowVisible(hwnd) != 0;
                out.push((
                    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top),
                    vis,
                ));
            }
        }
        1
    }
    WATCHED_PID.store(std::process::id(), Ordering::Relaxed);
    // SAFETY: `out` lives for the entire call.
    unsafe { wm::EnumWindows(Some(each), &raw mut out as isize) };
    out
}

pub struct OffscreenGuard {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl OffscreenGuard {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let h = std::thread::spawn(move || {
            while !s2.load(Ordering::SeqCst) {
                let mons = monitor_rects();
                for (r, vis) in process_windows() {
                    if vis && mons.iter().any(|m| r.intersects(m)) {
                        eprintln!("ABORT: smoke window intersected monitor!");
                        std::process::abort();
                    }
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        Self {
            stop,
            handle: Some(h),
        }
    }
}

impl Drop for OffscreenGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub struct OffscreenWindow {
    hwnd: *mut c_void,
}

// SAFETY: Only accessed from the test thread that pumps its messages and destroys it.
unsafe impl Send for OffscreenWindow {}

impl OffscreenWindow {
    pub fn create(w: i32, h: i32) -> Self {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        static REG: Once = Once::new();
        let cls: Vec<u16> = "MpvSmokeOffscreen\0".encode_utf16().collect();
        // SAFETY: NULL retrieves the current module handle.
        let inst = unsafe { GetModuleHandleW(std::ptr::null()) };
        REG.call_once(|| {
            unsafe extern "system" fn wnd_proc(
                hwnd: *mut c_void,
                msg: u32,
                wp: usize,
                lp: isize,
            ) -> isize {
                // SAFETY: Default window procedure for a plain popup surface.
                unsafe { wm::DefWindowProcW(hwnd, msg, wp, lp) }
            }
            let wc = wm::WNDCLASSEXW {
                cbSize: std::mem::size_of::<wm::WNDCLASSEXW>() as u32,
                style: wm::CS_OWNDC,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: inst,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: cls.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            // SAFETY: `cls` and `wc` are valid for the call.
            unsafe { wm::RegisterClassExW(&wc) };
        });
        let (x, y) = offscreen_origin(&monitor_rects(), w, h);
        let title: Vec<u16> = "MpvSmoke\0".encode_utf16().collect();
        // SAFETY: Registered class, off-screen popup, never activated.
        let hwnd = unsafe {
            wm::CreateWindowExW(
                0,
                cls.as_ptr(),
                title.as_ptr(),
                wm::WS_POPUP | wm::WS_CLIPCHILDREN,
                x,
                y,
                w,
                h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                inst,
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null(), "CreateWindowExW failed");
        // SAFETY: `hwnd` was just created; SW_SHOWNOACTIVATE never steals focus.
        unsafe { wm::ShowWindow(hwnd, wm::SW_SHOWNOACTIVATE) };
        Self { hwnd }
    }

    pub fn wid(&self) -> u64 {
        self.hwnd as usize as u64
    }

    pub fn pump_messages(&self) {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        // SAFETY: MSG is a plain Win32 POD struct.
        let mut msg = unsafe { std::mem::zeroed::<wm::MSG>() };
        // SAFETY: `msg` is valid for PeekMessageW.
        while unsafe { wm::PeekMessageW(&mut msg, self.hwnd, 0, 0, wm::PM_REMOVE) } != 0 {
            // SAFETY: Valid MSG from PeekMessageW.
            unsafe {
                wm::TranslateMessage(&msg);
                wm::DispatchMessageW(&msg);
            }
        }
    }
}

impl Drop for OffscreenWindow {
    fn drop(&mut self) {
        // SAFETY: `self.hwnd` is owned exclusively by this struct.
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(self.hwnd) };
    }
}

pub fn process_handle_and_thread_counts() -> (u32, u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    let mut handles = 0u32;
    // SAFETY: GetCurrentProcess returns a valid pseudo-handle.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut handles) };
    let mut threads = 0u32;
    let pid = std::process::id();
    // SAFETY: Standard ToolHelp thread snapshot.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snap != windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
        // SAFETY: THREADENTRY32 is a plain Win32 POD struct.
        let mut te: THREADENTRY32 = unsafe { std::mem::zeroed() };
        te.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        // SAFETY: `snap` is valid and `te.dwSize` is initialized.
        if unsafe { Thread32First(snap, &mut te) } != 0 {
            loop {
                if te.th32OwnerProcessID == pid {
                    threads += 1;
                }
                // SAFETY: `snap` is valid and `te` was populated by Thread32First/Next.
                if unsafe { Thread32Next(snap, &mut te) } == 0 {
                    break;
                }
            }
        }
        // SAFETY: Close valid snapshot handle.
        unsafe { CloseHandle(snap) };
    }
    (handles, threads)
}
