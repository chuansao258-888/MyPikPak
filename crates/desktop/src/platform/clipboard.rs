use std::sync::atomic::{AtomicU32, Ordering};
#[cfg(windows)]
use std::sync::{Mutex, MutexGuard, OnceLock};

/// LC-115 R3: sequence number recorded after this app writes clipboard text.
/// Zero means none (Win32 clipboard sequence numbers start at 1).
static LAST_OWN_SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// Records the clipboard sequence number produced by this app's own write.
pub fn record_own_sequence(sequence: u32) {
    if sequence != 0 {
        LAST_OWN_SEQUENCE.store(sequence, Ordering::Release);
    }
}

/// Returns the sequence number of this app's last clipboard write, if any.
pub fn last_own_sequence() -> Option<u32> {
    let sequence = LAST_OWN_SEQUENCE.load(Ordering::Acquire);
    (sequence != 0).then_some(sequence)
}

/// CLIP-WIN-2: Win32 clipboard access is process-wide exclusive. Every
/// `OpenClipboard`..`CloseClipboard` section runs under this lock, so the
/// clipboard owner and the WebThreatDefense clipboard monitor never observe
/// overlapping opens from worker threads.
#[cfg(windows)]
static CLIPBOARD_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[cfg(windows)]
fn clipboard_lock() -> MutexGuard<'static, ()> {
    mypikpak_core::sync::lock(CLIPBOARD_LOCK.get_or_init(|| Mutex::new(())))
}

#[cfg(windows)]
use crate::limits::{CLIPBOARD_MARSHAL_TIMEOUT, MAX_CLIPBOARD_TEXT_CHARS};

#[cfg(windows)]
const CF_UNICODETEXT: u32 = 13;

/// CLIP-WIN-1: writes while running on the window's own UI/STA thread. Off
/// that thread the call is marshalled and bounded, so shutdown can never hang.
#[cfg(windows)]
pub fn write<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>, text: &str) -> bool {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    let Ok(owner) = window.hwnd() else {
        return false;
    };
    let owner_raw = owner.0 as isize;
    let owner_tid = unsafe { GetWindowThreadProcessId(owner.0, std::ptr::null_mut()) };
    if owner_tid == 0 || owner_tid == unsafe { GetCurrentThreadId() } {
        return write_with_owner(owner_raw as _, text);
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(0);
    let payload = text.to_owned();
    let dispatched = window.run_on_main_thread(move || {
        let _ = tx.send(write_with_owner(owner_raw as _, &payload));
    });
    if dispatched.is_err() {
        return false;
    }
    rx.recv_timeout(CLIPBOARD_MARSHAL_TIMEOUT).unwrap_or(false)
}

#[cfg(not(windows))]
pub fn write<R: tauri::Runtime>(_: &tauri::WebviewWindow<R>, _: &str) -> bool {
    false
}

#[cfg(windows)]
fn write_with_owner(owner: windows_sys::Win32::Foundation::HWND, text: &str) -> bool {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
    };

    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // Windows owns the movable buffer only after SetClipboardData succeeds.
    unsafe {
        let data = GlobalAlloc(GMEM_MOVEABLE, units.len() * size_of::<u16>());
        if data.is_null() {
            return false;
        }
        let destination = GlobalLock(data).cast::<u16>();
        if destination.is_null() {
            GlobalFree(data);
            return false;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), destination, units.len());
        GlobalUnlock(data);
        let _guard = clipboard_lock();
        if OpenClipboard(owner) == 0 {
            GlobalFree(data);
            return false;
        }
        let copied = EmptyClipboard() != 0 && !SetClipboardData(CF_UNICODETEXT, data).is_null();
        CloseClipboard();
        if copied {
            if let Some(sequence) = sequence_number() {
                record_own_sequence(sequence);
            }
        } else {
            GlobalFree(data);
        }
        copied
    }
}

/// CLIP-WIN-1: reads the clipboard on the window's own UI/STA thread. Off that
/// thread the work is marshalled to the main thread with a bounded wait.
#[cfg(windows)]
pub async fn read_text_on_window<R: tauri::Runtime>(
    window: &tauri::WebviewWindow<R>,
) -> Option<String> {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    let owner = window.hwnd().ok()?;
    let owner_raw = owner.0 as isize;
    let owner_tid = unsafe { GetWindowThreadProcessId(owner.0, std::ptr::null_mut()) };
    if owner_tid == 0 || owner_tid == unsafe { GetCurrentThreadId() } {
        return read_text_with_owner(owner_raw as _);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .run_on_main_thread(move || {
            let _ = tx.send(read_text_with_owner(owner_raw as _));
        })
        .ok()?;
    tokio::time::timeout(CLIPBOARD_MARSHAL_TIMEOUT, rx)
        .await
        .ok()?
        .ok()?
}

#[cfg(not(windows))]
pub async fn read_text_on_window<R: tauri::Runtime>(_: &tauri::WebviewWindow<R>) -> Option<String> {
    None
}

/// Reads the clipboard text exactly once. Content beyond the size cap is
/// discarded; nothing is logged or retained by this function.
#[cfg(windows)]
pub fn read_text() -> Option<String> {
    read_text_with_owner(std::ptr::null_mut())
}

#[cfg(not(windows))]
pub fn read_text() -> Option<String> {
    None
}

#[cfg(windows)]
fn read_text_with_owner(owner: windows_sys::Win32::Foundation::HWND) -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    unsafe {
        // CLIP-WIN-2: a cheap probe avoids opening the clipboard at all when
        // no text is present, keeping the monitor interaction to a minimum.
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return None;
        }
        let _guard = clipboard_lock();
        if OpenClipboard(owner) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        if handle.is_null() {
            CloseClipboard();
            return None;
        }
        let raw = GlobalLock(handle).cast::<u16>();
        if raw.is_null() {
            CloseClipboard();
            return None;
        }
        // A malformed block may lack a NUL terminator; never read past the
        // allocation reported by `GlobalSize` or the configured character cap.
        let max_units = (GlobalSize(handle) / size_of::<u16>()).min(MAX_CLIPBOARD_TEXT_CHARS + 1);
        let mut len = 0usize;
        while len < max_units && *raw.add(len) != 0 {
            len += 1;
        }
        let text = (len <= MAX_CLIPBOARD_TEXT_CHARS && len < max_units)
            .then(|| String::from_utf16_lossy(std::slice::from_raw_parts(raw, len)));
        GlobalUnlock(handle);
        CloseClipboard();
        text
    }
}

/// CLIP-WIN-3: change counter for the clipboard contents. Callers retain only
/// this number to skip unchanged reads; clipboard text itself is never cached.
#[cfg(windows)]
pub fn sequence_number() -> Option<u32> {
    use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;

    let sequence = unsafe { GetClipboardSequenceNumber() };
    (sequence != 0).then_some(sequence)
}

#[cfg(not(windows))]
pub fn sequence_number() -> Option<u32> {
    None
}

/// Reads the clipboard exactly once for the explicit magnet action, reusing the
/// shared CLIP-2a parser so embedded and multi-line magnet text is recognized.
/// Content without a plausible `magnet:` link is discarded without logging.
#[cfg(windows)]
pub fn read_magnet() -> Option<mypikpak_core::clipboard::MagnetLink> {
    read_text()
        .as_deref()
        .and_then(mypikpak_core::clipboard::parse_magnet_link)
}

#[cfg(not(windows))]
pub fn read_magnet() -> Option<mypikpak_core::clipboard::MagnetLink> {
    None
}
