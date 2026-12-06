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
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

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

#[cfg(not(windows))]
pub fn read_text() -> Option<String> {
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
