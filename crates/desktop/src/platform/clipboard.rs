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
