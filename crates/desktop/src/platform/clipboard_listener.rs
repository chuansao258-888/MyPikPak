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

#[cfg(windows)]
const CLIPBOARD_STOP_MESSAGE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 1;

pub struct ClipboardListener {
    #[cfg(windows)]
    thread_id: u32,
}

impl ClipboardListener {
    /// Posts the stop message; the thread also ends with the process.
    pub fn stop(&self) {
        #[cfg(windows)]
        if self.thread_id != 0 {
            use windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
            unsafe {
                PostThreadMessageW(self.thread_id, CLIPBOARD_STOP_MESSAGE, 0, 0);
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
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW;

    let (ready, thread_id) = std::sync::mpsc::sync_channel(1);
    let running_id = Arc::new(AtomicU32::new(0));
    let stop_id = running_id.clone();
    let spawned = crate::platform::tasks::registry().spawn_os_thread_with_stop(
        "mypikpak-clipboard",
        crate::platform::tasks::TaskScope::Global,
        move || {
            let id = stop_id.load(Ordering::SeqCst);
            if id != 0 {
                unsafe {
                    PostThreadMessageW(id, CLIPBOARD_STOP_MESSAGE, 0, 0);
                }
            }
        },
        move || windows_listener::run(on_change, ready, running_id),
    );
    if spawned.is_err() {
        return ClipboardListener { thread_id: 0 };
    }
    let thread_id = thread_id
        .recv_timeout(crate::platform::limits::CLIPBOARD_READY_TIMEOUT)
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
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::SyncSender;

    use super::CLIPBOARD_STOP_MESSAGE;
    use windows_sys::Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener},
            LibraryLoader::GetModuleHandleW,
            Threading::GetCurrentThreadId,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
            RegisterClassW, TranslateMessage, UnregisterClassW, WM_CLIPBOARDUPDATE, WNDCLASSW,
            WS_POPUP,
        },
    };

    const CLASS_NAME: &str = "MyPikPakClipboardListener";

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain([0]).collect()
    }

    pub(super) fn run(
        on_change: Arc<dyn Fn() + Send + Sync>,
        ready: SyncSender<u32>,
        running_id: Arc<AtomicU32>,
    ) {
        let class = wide(CLASS_NAME);
        let instance: HINSTANCE = unsafe { GetModuleHandleW(std::ptr::null()) };
        // SAFETY: WNDCLASSW is a C POD struct; zeroing it leaves the
        // optional handles null before the required fields are set.
        let mut window_class: WNDCLASSW = unsafe { std::mem::zeroed() };
        window_class.lpfnWndProc = Some(window_proc);
        window_class.hInstance = instance;
        window_class.lpszClassName = class.as_ptr();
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
        running_id.store(thread_id, Ordering::SeqCst);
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
                CLIPBOARD_STOP_MESSAGE => break,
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
