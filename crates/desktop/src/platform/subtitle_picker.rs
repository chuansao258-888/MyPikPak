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
    use mypikpak_core::playback::{PickedSubtitle, PinFuture, SubtitlePicker};
    use mypikpak_domain::error::DomainError;
    use tauri::{AppHandle, Manager, Runtime};

    use super::read_limited_subtitle_file;
    use crate::platform::file_dialog::{
        DialogErrorClass, DialogFailure, OpenFileDialog, dialog_failure, open_files,
    };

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
            Box::pin(async move {
                let error_class = DialogErrorClass::Subtitle;
                let window = self
                    .handle
                    .get_webview_window(window_label)
                    .ok_or_else(|| dialog_failure(error_class, DialogFailure::Unavailable(None)))?;
                let mut paths = open_files(
                    &window,
                    OpenFileDialog {
                        title: "选择字幕文件",
                        filter: &[("字幕文件 (*.srt;*.vtt)", "*.srt;*.vtt")],
                        allow_multiple: false,
                        error_class,
                    },
                )
                .await?;
                match paths.pop() {
                    Some(path) => read_limited_subtitle_file(&path).map(Some),
                    None => Ok(None),
                }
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
