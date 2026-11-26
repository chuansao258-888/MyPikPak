use std::{fs::File, io::Read, path::Path};

use mypikpak_core::playback::{PickedSubtitle, SUBTITLE_MAX_BYTES};
use mypikpak_domain::error::DomainError;

/// Reads at most `SUBTITLE_MAX_BYTES + 1` bytes from `path` (`.srt` / `.vtt`),
/// returning only the file name and bytes so no local path leaves `platform/`.
pub fn read_limited_subtitle_file(path: &Path) -> Result<PickedSubtitle, DomainError> {
    let ext_ok = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("srt") || ext.eq_ignore_ascii_case("vtt"));
    if !ext_ok {
        return Err(DomainError::SubtitleUnavailable);
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .ok_or(DomainError::SubtitleUnavailable)?
        .to_owned();
    let bytes = read_limited_bytes(path)?;
    Ok(PickedSubtitle { file_name, bytes })
}

/// The bounded read shared by picked and downloaded subtitle files.
pub(crate) fn read_limited_bytes(path: &Path) -> Result<Vec<u8>, DomainError> {
    let file = File::open(path).map_err(|_| DomainError::SubtitleUnavailable)?;
    let mut bytes = Vec::new();
    file.take((SUBTITLE_MAX_BYTES as u64) + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| DomainError::SubtitleUnavailable)?;
    if bytes.is_empty() || bytes.len() > SUBTITLE_MAX_BYTES {
        return Err(DomainError::SubtitleUnavailable);
    }
    Ok(bytes)
}

#[cfg(windows)]
pub use windows::WindowsSubtitlePicker;

#[cfg(windows)]
mod windows {
    use std::path::PathBuf;

    use mypikpak_core::playback::{PickedSubtitle, PinFuture, SubtitlePicker};
    use mypikpak_domain::error::DomainError;
    use tauri::{AppHandle, Manager, Runtime};
    use windows_sys::Win32::Foundation::HWND;

    use super::read_limited_subtitle_file;

    #[repr(C)]
    struct OpenFileName {
        size: u32,
        owner: HWND,
        instance: *mut std::ffi::c_void,
        filter: *const u16,
        custom_filter: *mut u16,
        max_custom_filter: u32,
        filter_index: u32,
        file: *mut u16,
        max_file: u32,
        file_title: *mut u16,
        max_file_title: u32,
        initial_directory: *const u16,
        title: *const u16,
        flags: u32,
        file_offset: u16,
        extension_offset: u16,
        default_extension: *const u16,
        custom_data: isize,
        hook: Option<unsafe extern "system" fn(HWND, u32, usize, isize) -> usize>,
        template: *const u16,
        reserved: *mut std::ffi::c_void,
        reserved_flags: u32,
        extended_flags: u32,
    }

    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn GetOpenFileNameW(parameters: *mut OpenFileName) -> i32;
        fn CommDlgExtendedError() -> u32;
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn browse_subtitle(owner: HWND) -> Result<Option<PathBuf>, DomainError> {
        const EXPLORER: u32 = 0x0008_0000;
        const FILE_MUST_EXIST: u32 = 0x0000_1000;
        const NO_DEREFERENCE_LINKS: u32 = 0x0010_0000;
        const NO_CHANGE_DIR: u32 = 0x0000_0008;
        const DONT_ADD_TO_RECENT: u32 = 0x0200_0000;
        let mut buffer = vec![0_u16; 32_768];
        let title = wide("选择字幕文件");
        let mut filter: Vec<u16> = Vec::new();
        for part in ["字幕文件 (*.srt;*.vtt)", "*.srt;*.vtt"] {
            filter.extend(wide(part));
        }
        filter.push(0);
        let mut options: OpenFileName = unsafe { std::mem::zeroed() };
        options.size = std::mem::size_of::<OpenFileName>() as u32;
        options.owner = owner;
        options.filter = filter.as_ptr();
        options.filter_index = 1;
        options.title = title.as_ptr();
        options.file = buffer.as_mut_ptr();
        options.max_file = buffer.len() as u32;
        options.flags =
            EXPLORER | FILE_MUST_EXIST | NO_DEREFERENCE_LINKS | NO_CHANGE_DIR | DONT_ADD_TO_RECENT;
        if unsafe { GetOpenFileNameW(&mut options) } == 0 {
            return match unsafe { CommDlgExtendedError() } {
                0 => Ok(None),
                _ => Err(DomainError::SubtitleUnavailable),
            };
        }
        let len = buffer.iter().position(|&unit| unit == 0).unwrap_or(0);
        if len == 0 {
            return Err(DomainError::SubtitleUnavailable);
        }
        Ok(Some(PathBuf::from(String::from_utf16_lossy(
            &buffer[..len],
        ))))
    }

    pub struct WindowsSubtitlePicker<R: Runtime> {
        handle: AppHandle<R>,
    }

    impl<R: Runtime> WindowsSubtitlePicker<R> {
        pub fn new(handle: AppHandle<R>) -> Self {
            Self { handle }
        }
    }

    impl<R: Runtime> SubtitlePicker for WindowsSubtitlePicker<R> {
        fn pick<'a>(
            &'a self,
            window_label: &'a str,
        ) -> PinFuture<'a, Result<Option<PickedSubtitle>, DomainError>> {
            let handle = self.handle.clone();
            Box::pin(async move {
                let win = handle
                    .get_webview_window(window_label)
                    .ok_or(DomainError::SourceUnreadable)?;
                let owner_hwnd = win.hwnd().map_err(|_| DomainError::SourceUnreadable)?.0 as usize;
                let (tx, rx) = tokio::sync::oneshot::channel();
                win.run_on_main_thread(move || {
                    let _ = tx.send(browse_subtitle(owner_hwnd as HWND));
                })
                .map_err(|_| DomainError::SourceUnreadable)?;
                let Some(path) = rx.await.map_err(|_| DomainError::SourceUnreadable)?? else {
                    return Ok(None);
                };
                read_limited_subtitle_file(&path).map(Some)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn picker_reads_at_most_the_limit() {
        let dir = tempfile::tempdir().unwrap();

        let ok_path = dir.path().join("valid.srt");
        {
            let mut f = File::create(&ok_path).unwrap();
            f.write_all(&vec![b'a'; SUBTITLE_MAX_BYTES]).unwrap();
        }
        let picked = read_limited_subtitle_file(&ok_path).unwrap();
        assert_eq!(picked.file_name, "valid.srt");
        assert_eq!(picked.bytes.len(), SUBTITLE_MAX_BYTES);

        let big_path = dir.path().join("too_big.vtt");
        {
            let mut f = File::create(&big_path).unwrap();
            f.write_all(&vec![b'b'; SUBTITLE_MAX_BYTES + 1024]).unwrap();
        }
        assert_eq!(
            read_limited_subtitle_file(&big_path).unwrap_err(),
            DomainError::SubtitleUnavailable
        );

        let bad_ext = dir.path().join("bad.ass");
        File::create(&bad_ext).unwrap().write_all(b"x").unwrap();
        assert_eq!(
            read_limited_subtitle_file(&bad_ext).unwrap_err(),
            DomainError::SubtitleUnavailable
        );
    }
}
