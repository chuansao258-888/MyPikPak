//! Private subtitle temp-file creation and stale-file cleanup (NAT-10).

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mypikpak_core::playback::SubtitleSource;
use mypikpak_domain::error::DomainError;

pub(crate) const SUBTITLE_TEMP_PREFIX: &str = "mypikpak-sub-";

pub(crate) fn write_private_subtitle_file(source: &SubtitleSource) -> Result<PathBuf, DomainError> {
    let ext = source.format.extension();
    let dir = std::env::temp_dir();
    for _ in 0..8 {
        let Some(token) = crate::platform::token::confirmation_token() else {
            return Err(DomainError::SubtitleUnavailable);
        };
        let path = dir.join(format!("{SUBTITLE_TEMP_PREFIX}{token}.{ext}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(mut file) => {
                if file.write_all(source.text.as_bytes()).is_err() {
                    let _ = std::fs::remove_file(&path);
                    return Err(DomainError::SubtitleUnavailable);
                }
                return Ok(path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(DomainError::SubtitleUnavailable),
        }
    }
    Err(DomainError::SubtitleUnavailable)
}

pub(crate) fn cleanup_temp_files(paths: &mut HashMap<String, PathBuf>) {
    for (_, path) in paths.drain() {
        let _ = std::fs::remove_file(path);
    }
}

pub(crate) fn cleanup_retired_files(paths: &mut Vec<PathBuf>) {
    for path in paths.drain(..) {
        let _ = std::fs::remove_file(path);
    }
}

/// Replace the file without exposing a partially written subtitle to mpv.
pub(crate) async fn replace_subtitle_file(path: &Path, text: &str) -> Result<(), DomainError> {
    let source = SubtitleSource {
        grant_id: String::new(),
        file_name: String::new(),
        format: mypikpak_domain::playback::SubtitleFormat::Srt,
        text: text.to_owned(),
    };
    let staged = write_private_subtitle_file(&source)?;
    let mut paths = (staged.clone(), path.to_owned());
    let result = mypikpak_core::retry::run_retry(
        &crate::limits::MPV_SUBTITLE_RENAME_RETRY_POLICY,
        false,
        &mypikpak_core::retry::TokioSleeper,
        &mut paths,
        |paths| Box::pin(async move { replace_file(&paths.0, &paths.1) }),
        |error| {
            if error.raw_os_error() == Some(32) {
                mypikpak_domain::http::HttpClass::Retryable {
                    retry_after_ms: None,
                }
            } else {
                mypikpak_domain::http::HttpClass::InvalidInput
            }
        },
    )
    .await;
    if result.is_err() {
        let _ = std::fs::remove_file(staged);
    }
    result.map_err(|_| DomainError::SubtitleUnavailable)
}

#[cfg(windows)]
// reuse-ignore: atomic replacement of a subtitle, not an OS folder launcher.
fn replace_file(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
    let from: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `from` and `to` are NUL-terminated UTF-16 buffers valid for the duration of the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING) } == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_file(source: &Path, target: &Path) -> std::io::Result<()> {
    std::fs::rename(source, target)
}

pub(crate) fn cleanup_stale_subtitle_temp_files() {
    cleanup_stale_subtitle_temp_files_in(
        &std::env::temp_dir(),
        crate::platform::clock::now_utc(),
        crate::limits::MPV_STALE_SUBTITLE_FILE_AGE,
    );
}

pub fn cleanup_stale_subtitle_temp_files_in(dir: &Path, now: SystemTime, max_age: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with(SUBTITLE_TEMP_PREFIX) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        if let Ok(modified) = meta.modified()
            && let Ok(age) = now.duration_since(modified)
            && age > max_age
        {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sai_r7_every_temp_file_goes_with_the_session() {
        let source = SubtitleSource {
            grant_id: "first".into(),
            file_name: "first.srt".into(),
            format: mypikpak_domain::playback::SubtitleFormat::Srt,
            text: "one".into(),
        };
        let first = write_private_subtitle_file(&source).expect("first temporary subtitle");
        let second = write_private_subtitle_file(&source).expect("second temporary subtitle");
        let mut paths = HashMap::from([
            ("first".into(), first.clone()),
            ("second".into(), second.clone()),
        ]);
        cleanup_temp_files(&mut paths);
        assert!(paths.is_empty());
        assert!(!first.exists());
        assert!(!second.exists());
    }
}
