//! One native open-file dialog for the desktop host. Callers supply the
//! title, filter set and error class; the dialog maps a failed dialog to that
//! class and logs the failure with a fixed shape. `show` does the same for
//! another native dialog of the host.

use mypikpak_domain::error::DomainError;
use tokio::sync::oneshot;

use super::diag::{DiagEvent, LogLevel, log_event};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogErrorClass {
    Upload,
    Torrent,
    Wallpaper,
    Subtitle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogFailure {
    BufferTooSmall,
    /// The dialog did not open, with the `CommDlgExtendedError` number if the
    /// dialog itself failed.
    Unavailable(Option<u32>),
    EmptySelection,
}

/// `FNERR_BUFFERTOOSMALL`.
const BUFFER_TOO_SMALL: u32 = 0x3003;

impl DialogFailure {
    fn code(self) -> &'static str {
        match self {
            Self::BufferTooSmall => "buffer_too_small",
            Self::Unavailable(_) => "unavailable",
            Self::EmptySelection => "empty_selection",
        }
    }

    fn win32_error(self) -> Option<u32> {
        match self {
            Self::BufferTooSmall => Some(BUFFER_TOO_SMALL),
            Self::Unavailable(number) => number,
            Self::EmptySelection => None,
        }
    }
}

impl DialogErrorClass {
    fn class_label(self) -> &'static str {
        match self {
            Self::Upload => "upload",
            Self::Torrent => "torrent",
            Self::Wallpaper => "wallpaper",
            Self::Subtitle => "subtitle",
        }
    }

    pub(crate) fn error(self, failure: DialogFailure) -> DomainError {
        match (self, failure) {
            (Self::Upload, DialogFailure::BufferTooSmall) => DomainError::UploadLimitExceeded,
            _ => DomainError::FileDialogUnavailable,
        }
    }
}

pub(crate) struct OpenFileDialog<'a> {
    pub(crate) title: &'a str,
    pub(crate) filter: &'a [(&'a str, &'a str)],
    pub(crate) allow_multiple: bool,
    pub(crate) error_class: DialogErrorClass,
}

pub(crate) fn dialog_failure(class: DialogErrorClass, failure: DialogFailure) -> DomainError {
    let number = failure
        .win32_error()
        .map_or_else(|| "none".to_owned(), |number| format!("{number:#06x}"));
    log_event(
        LogLevel::Warn,
        "platform",
        &DiagEvent {
            op: "platform.open_file",
            code: failure.code(),
            elapsed_ms: None,
            fields: &[("class", class.class_label()), ("win32", &number)],
        },
    );
    class.error(failure)
}

/// The answer of a dialog that `post` hands to the main thread. No answer
/// means that no dialog was there.
async fn answer<T>(
    class: DialogErrorClass,
    post: impl FnOnce(oneshot::Sender<T>) -> tauri::Result<()>,
) -> Result<T, DomainError> {
    let (tx, rx) = oneshot::channel();
    if post(tx).is_err() {
        return Err(dialog_failure(class, DialogFailure::Unavailable(None)));
    }
    rx.await
        .map_err(|_| dialog_failure(class, DialogFailure::Unavailable(None)))
}

#[cfg(windows)]
mod windows_dialog {
    use std::{os::windows::ffi::OsStringExt, path::PathBuf};

    use mypikpak_domain::error::DomainError;
    use windows_sys::Win32::Foundation::HWND;

    use super::{
        BUFFER_TOO_SMALL, DialogErrorClass, DialogFailure, OpenFileDialog, answer, dialog_failure,
    };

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

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Reads what the dialog left in its buffer: one full path, or with
    /// several files the folder followed by the names, each closed by a NUL.
    pub(super) fn parse_selection(
        buffer: &[u16],
        allow_multiple: bool,
    ) -> Result<Vec<PathBuf>, DialogFailure> {
        let mut parts = buffer
            .split(|unit| *unit == 0)
            .take_while(|part| !part.is_empty());
        let Some(first) = parts.next() else {
            return Err(DialogFailure::EmptySelection);
        };
        let root = PathBuf::from(std::ffi::OsString::from_wide(first));
        if !allow_multiple {
            return Ok(vec![root]);
        }
        let files: Vec<_> = parts
            .map(|part| root.join(std::ffi::OsString::from_wide(part)))
            .collect();
        Ok(if files.is_empty() { vec![root] } else { files })
    }

    // reuse-ignore: native open-file dialog; the folder shell browser is a different dialog and entry point
    fn browse_open_files(
        owner: HWND,
        title: &str,
        filter: &[(&str, &str)],
        allow_multiple: bool,
    ) -> Result<Vec<PathBuf>, DialogFailure> {
        const EXPLORER: u32 = 0x0008_0000;
        const ALLOW_MULTISELECT: u32 = 0x0000_0200;
        const FILE_MUST_EXIST: u32 = 0x0000_1000;
        const NO_DEREFERENCE_LINKS: u32 = 0x0010_0000;
        const NO_CHANGE_DIR: u32 = 0x0000_0008;
        const DONT_ADD_TO_RECENT: u32 = 0x0200_0000;
        let buffer_units = if allow_multiple { 1 << 20 } else { 32_768 };
        let mut buffer = vec![0_u16; buffer_units];
        let title = wide(title);
        let mut filter_buffer: Vec<u16> = Vec::new();
        for (label, pattern) in filter {
            filter_buffer.extend(wide(label));
            filter_buffer.extend(wide(pattern));
        }
        if !filter.is_empty() {
            filter_buffer.push(0);
        }
        let mut options: OpenFileName = unsafe { std::mem::zeroed() };
        options.size = std::mem::size_of::<OpenFileName>() as u32;
        options.owner = owner;
        options.title = title.as_ptr();
        options.file = buffer.as_mut_ptr();
        options.max_file = buffer.len() as u32;
        if !filter.is_empty() {
            options.filter = filter_buffer.as_ptr();
            options.filter_index = 1;
        }
        options.flags = EXPLORER
            | FILE_MUST_EXIST
            | NO_DEREFERENCE_LINKS
            | NO_CHANGE_DIR
            | DONT_ADD_TO_RECENT
            | if allow_multiple { ALLOW_MULTISELECT } else { 0 };
        // The dialog fills the caller-owned UTF-16 buffer before returning.
        if unsafe { GetOpenFileNameW(&mut options) } == 0 {
            return match unsafe { CommDlgExtendedError() } {
                0 => Ok(Vec::new()),
                BUFFER_TOO_SMALL => Err(DialogFailure::BufferTooSmall),
                number => Err(DialogFailure::Unavailable(Some(number))),
            };
        }
        parse_selection(&buffer, allow_multiple)
    }

    /// Shows a native dialog, owned by `window`, on the main thread.
    // reuse-ignore: runs any dialog of the host; pick() is the port of the download folder
    pub(crate) async fn show<R: tauri::Runtime, T: Send + 'static>(
        window: &tauri::WebviewWindow<R>,
        class: DialogErrorClass,
        dialog: impl FnOnce(HWND) -> T + Send + 'static,
    ) -> Result<T, DomainError> {
        // HWND is a raw pointer (!Send); cross the thread boundary as usize.
        let owner = window
            .hwnd()
            .map_err(|_| dialog_failure(class, DialogFailure::Unavailable(None)))?
            .0 as usize;
        answer(class, |tx| {
            window.run_on_main_thread(move || {
                let _ = tx.send(dialog(owner as HWND));
            })
        })
        .await
    }

    // reuse-ignore: shared native open-file dialog for upload, torrent, wallpaper and subtitle pickers; pick() is the folder picker port
    pub(crate) async fn open_files<R: tauri::Runtime>(
        window: &tauri::WebviewWindow<R>,
        request: OpenFileDialog<'_>,
    ) -> Result<Vec<PathBuf>, DomainError> {
        let class = request.error_class;
        let title = request.title.to_owned();
        let filter: Vec<(String, String)> = request
            .filter
            .iter()
            .map(|(label, pattern)| ((*label).to_owned(), (*pattern).to_owned()))
            .collect();
        let allow_multiple = request.allow_multiple;
        show(window, class, move |owner| {
            let filter_refs: Vec<(&str, &str)> = filter
                .iter()
                .map(|(label, pattern)| (label.as_str(), pattern.as_str()))
                .collect();
            browse_open_files(owner, &title, &filter_refs, allow_multiple)
        })
        .await?
        .map_err(|failure| dialog_failure(class, failure))
    }
}

#[cfg(windows)]
pub(crate) use windows_dialog::{open_files, show};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r5_torrent_dialog_failure_is_not_a_bad_file() {
        for (failure, number) in [
            (DialogFailure::BufferTooSmall, "win32=0x3003"),
            (DialogFailure::Unavailable(Some(2)), "win32=0x0002"),
            (DialogFailure::Unavailable(None), "win32=none"),
            (DialogFailure::EmptySelection, "win32=none"),
        ] {
            let (error, events) = crate::platform::diag::capture_events(|| {
                dialog_failure(DialogErrorClass::Torrent, failure)
            });
            let shown = crate::ipc::error::IpcError::from(error);
            assert_eq!(
                (shown.code, shown.message_key),
                ("file_dialog_unavailable", "ipc.file_dialog_unavailable"),
                "{failure:?}"
            );
            assert!(
                events.iter().any(|(_, target, line)| {
                    target == "platform"
                        && line.contains("op=platform.open_file")
                        && line.contains("class=torrent")
                        && line.contains(number)
                }),
                "dialog failure must be logged: {events:?}"
            );
        }
        let (upload_small, _) = crate::platform::diag::capture_events(|| {
            dialog_failure(DialogErrorClass::Upload, DialogFailure::BufferTooSmall)
        });
        assert_eq!(upload_small, DomainError::UploadLimitExceeded);
        assert_eq!(
            DialogErrorClass::Upload.error(DialogFailure::Unavailable(None)),
            DomainError::FileDialogUnavailable
        );
        assert_eq!(
            DialogErrorClass::Wallpaper.error(DialogFailure::Unavailable(None)),
            DomainError::FileDialogUnavailable
        );
    }

    /// S11: the folder window of the upload has no error number of its own, so
    /// this is all that can go wrong with it.
    #[tokio::test]
    async fn s11_a_dialog_without_an_answer_is_not_an_unreadable_file() {
        for class in [DialogErrorClass::Upload, DialogErrorClass::Subtitle] {
            let not_posted: Result<(), _> =
                answer(class, |_| Err(tauri::Error::InvalidWindowHandle)).await;
            assert_eq!(not_posted, Err(DomainError::FileDialogUnavailable));
            let not_answered: Result<(), _> = answer(class, |tx| {
                drop(tx);
                Ok(())
            })
            .await;
            assert_eq!(not_answered, Err(DomainError::FileDialogUnavailable));
            let answered = answer(class, |tx| {
                tx.send(7).unwrap();
                Ok(())
            })
            .await;
            assert_eq!(answered, Ok(7));
        }
    }

    #[cfg(windows)]
    #[test]
    fn k12_selection_buffer_holds_one_file_several_files_or_nothing() {
        use super::windows_dialog::parse_selection;
        use std::path::PathBuf;

        // The dialog fills the start of a longer, zeroed buffer.
        let filled = |text: &str| -> Vec<u16> {
            let mut buffer: Vec<u16> = text.encode_utf16().collect();
            buffer.resize(text.len() + 16, 0);
            buffer
        };
        let one = filled("D:\\种子\\a.torrent");
        for allow_multiple in [false, true] {
            assert_eq!(
                parse_selection(&one, allow_multiple),
                Ok(vec![PathBuf::from("D:\\种子\\a.torrent")])
            );
        }
        assert_eq!(
            parse_selection(&filled("D:\\files\0a.bin\0b c.bin"), true),
            Ok(vec![
                PathBuf::from("D:\\files\\a.bin"),
                PathBuf::from("D:\\files\\b c.bin")
            ])
        );
        for allow_multiple in [false, true] {
            assert_eq!(
                parse_selection(&filled(""), allow_multiple),
                Err(DialogFailure::EmptySelection)
            );
        }
    }
}
