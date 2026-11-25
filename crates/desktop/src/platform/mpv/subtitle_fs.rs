//! Private subtitle temp-file creation and stale-file cleanup (NAT-10).

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mypikpak_core::playback::SubtitleSource;
use mypikpak_domain::{error::DomainError, playback::SubtitleFormat};

const SUBTITLE_TEMP_PREFIX: &str = "mypikpak-sub-";
const STALE_SUBTITLE_AGE: Duration = Duration::from_secs(24 * 60 * 60);

pub(crate) fn write_private_subtitle_file(source: &SubtitleSource) -> Result<PathBuf, DomainError> {
    let ext = match source.format {
        SubtitleFormat::Srt => "srt",
        SubtitleFormat::Vtt => "vtt",
    };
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

pub(crate) fn cleanup_temp_files(paths: &mut Vec<PathBuf>) {
    for path in paths.drain(..) {
        let _ = std::fs::remove_file(path);
    }
}

pub(crate) fn cleanup_stale_subtitle_temp_files() {
    cleanup_stale_subtitle_temp_files_in(
        &std::env::temp_dir(),
        SystemTime::now(),
        STALE_SUBTITLE_AGE,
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
