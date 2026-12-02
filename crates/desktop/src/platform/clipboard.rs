#[cfg(windows)]
pub fn write<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>, text: &str) -> bool {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
    };

    let Ok(owner) = window.hwnd() else {
        return false;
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
        if OpenClipboard(owner.0) == 0 {
            GlobalFree(data);
            return false;
        }
        const CF_UNICODETEXT: u32 = 13;
        let copied = EmptyClipboard() != 0 && !SetClipboardData(CF_UNICODETEXT, data).is_null();
        CloseClipboard();
        if !copied {
            GlobalFree(data);
        }
        copied
    }
}

#[cfg(not(windows))]
pub fn write<R: tauri::Runtime>(_: &tauri::WebviewWindow<R>, _: &str) -> bool {
    false
}

const MAX_CLIPBOARD_TEXT_CHARS: usize = 4096;

/// Reads the clipboard text exactly once. Content beyond the size cap is
/// discarded; nothing is logged or retained by this function.
#[cfg(windows)]
pub fn read_text() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};

    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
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
        let mut len = 0usize;
        while len <= MAX_CLIPBOARD_TEXT_CHARS && *raw.add(len) != 0 {
            len += 1;
        }
        let text = (len <= MAX_CLIPBOARD_TEXT_CHARS)
            .then(|| String::from_utf16_lossy(std::slice::from_raw_parts(raw, len)));
        GlobalUnlock(handle);
        CloseClipboard();
        text
    }
}

#[cfg(not(windows))]
pub fn read_text() -> Option<String> {
    None
}

/// Reads the clipboard exactly once for the explicit magnet action. Anything
/// that is not a plausible `magnet:` link is discarded without logging.
#[cfg(windows)]
pub fn read_magnet() -> Option<String> {
    read_text().filter(|value| is_magnet(value))
}

#[cfg(not(windows))]
pub fn read_magnet() -> Option<String> {
    None
}

fn is_magnet(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.chars().count() <= MAX_CLIPBOARD_TEXT_CHARS
        && !trimmed.chars().any(char::is_control)
        && trimmed.len() >= 8
        && trimmed[..8].eq_ignore_ascii_case("magnet:?")
}
