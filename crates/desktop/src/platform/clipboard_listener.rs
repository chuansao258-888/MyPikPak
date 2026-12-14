//! CLD-POP-1 (R-CLD1): the one clipboard detector — a native
//! `AddClipboardFormatListener` + `WM_CLIPBOARDUPDATE` listener on a hidden
//! message window in its own thread. Never polled. The callback runs with no
//! clipboard access of its own; the gating (preference, session) and the single
//! text read happen in `AppState`, so this module cannot read a clipboard on
//! its own and is never exercised by unit tests.
//!
//! Non-Windows hosts get a no-op handle; the caller wires the same entry point.

#[cfg(windows)]
use std::sync::Arc;

pub struct ClipboardListener {
    #[cfg(windows)]
    thread_id: u32,
}

impl ClipboardListener {
    /// Posts the stop message; the thread also ends with the process.
    pub fn stop(&self) {
        #[cfg(windows)]
        if self.thread_id != 0 {
            use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};
            let stop = WM_APP + 1;
            unsafe {
                PostThreadMessageW(self.thread_id, stop, 0, 0);
            }
        }
    }
}

impl Drop for ClipboardListener {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts the native listener. The returned handle stops it on drop.
#[cfg(windows)]
pub fn start(on_change: Arc<dyn Fn() + Send + Sync>) -> ClipboardListener {
    let (ready, thread_id) = std::sync::mpsc::sync_channel(1);
    let spawned = std::thread::Builder::new()
        .name("mypikpak-clipboard".into())
        .spawn(move || windows_listener::run(on_change, ready));
    if spawned.is_err() {
        return ClipboardListener { thread_id: 0 };
    }
    let thread_id = thread_id
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap_or(0);
    ClipboardListener { thread_id }
}

#[cfg(not(windows))]
pub fn start(_on_change: std::sync::Arc<dyn Fn() + Send + Sync>) -> ClipboardListener {
    ClipboardListener {}
}

#[cfg(windows)]
mod windows_listener {
    use std::sync::Arc;
    use std::sync::mpsc::SyncSender;

    use windows_sys::Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener},
            LibraryLoader::GetModuleHandleW,
            Threading::GetCurrentThreadId,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
            RegisterClassW, TranslateMessage, UnregisterClassW, WM_APP, WM_CLIPBOARDUPDATE,
            WNDCLASSW, WS_POPUP,
        },
    };

    const CLASS_NAME: &str = "MyPikPakClipboardListener";
    const STOP_MESSAGE: u32 = WM_APP + 1;

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain([0]).collect()
    }

    pub(super) fn run(on_change: Arc<dyn Fn() + Send + Sync>, ready: SyncSender<u32>) {
        let class = wide(CLASS_NAME);
        let instance: HINSTANCE = unsafe { GetModuleHandleW(std::ptr::null()) };
        let window_class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
        };
        unsafe {
            let _ = RegisterClassW(&window_class);
        }
        let window: HWND = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        let thread_id = unsafe { GetCurrentThreadId() };
        let _ = ready.send(thread_id);
        if window.is_null() {
            return;
        }
        unsafe {
            let _ = AddClipboardFormatListener(window);
        }
        let mut message = MSG::default();
        loop {
            let received = unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
            if received <= 0 {
                break;
            }
            match message.message {
                WM_CLIPBOARDUPDATE => on_change(),
                STOP_MESSAGE => break,
                _ => unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                },
            }
        }
        unsafe {
            let _ = RemoveClipboardFormatListener(window);
            let _ = DestroyWindow(window);
            let _ = UnregisterClassW(class.as_ptr(), instance);
        }
    }

    unsafe extern "system" fn window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
}
