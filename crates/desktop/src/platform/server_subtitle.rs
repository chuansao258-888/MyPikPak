//! Server subtitle download: the signed link is fetched into a private file
//! under `<temp>/pikpak/subtitle` and read back through the same limited
//! reader as a picked file. Neither the link nor the path leaves `platform/`.

use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use mypikpak_core::playback::{
    PickedSubtitle, PinFuture, SUBTITLE_MAX_BYTES, ServerSubtitleFetcher,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{ServerSubtitleMatch, SubtitleFormat},
};

use super::{
    mpv::subtitle_fs::{SUBTITLE_TEMP_PREFIX, cleanup_stale_subtitle_temp_files_in},
    subtitle_picker::read_limited_bytes,
};

use crate::platform::limits::{
    MPV_STALE_SUBTITLE_FILE_AGE as STALE_DOWNLOAD_AGE, SUBTITLE_FETCH_TIMEOUT as FETCH_TIMEOUT,
};

/// One plain GET of a presigned link, without any account header. Returns the
/// whole body, failing once it exceeds `max_bytes`. The composition root
/// adapts the provider's content plane to this seam.
pub trait SubtitleLinkReader: Send + Sync {
    fn read<'a>(
        &'a self,
        url: &'a str,
        max_bytes: usize,
    ) -> PinFuture<'a, Result<Vec<u8>, DomainError>>;
}

pub struct DownloadingSubtitleFetcher {
    links: Arc<dyn SubtitleLinkReader>,
    directory: PathBuf,
    timeout: Duration,
}

/// Removes the downloaded file on every exit path.
struct TempDownload(PathBuf);

impl Drop for TempDownload {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl DownloadingSubtitleFetcher {
    pub fn new(links: Arc<dyn SubtitleLinkReader>) -> Self {
        let directory = std::env::temp_dir().join("pikpak").join("subtitle");
        Self::with_directory(links, directory, FETCH_TIMEOUT)
    }

    pub fn with_directory(
        links: Arc<dyn SubtitleLinkReader>,
        directory: PathBuf,
        timeout: Duration,
    ) -> Self {
        Self {
            links,
            directory,
            timeout,
        }
    }

    async fn download(&self, found: &ServerSubtitleMatch) -> Result<PickedSubtitle, DomainError> {
        // The server's name never becomes part of a local path; only the
        // allow-listed extension does.
        let format =
            SubtitleFormat::from_extension(&found.ext).ok_or(DomainError::SubtitleUnavailable)?;
        let read = self.links.read(&found.url, SUBTITLE_MAX_BYTES);
        let bytes = tokio::time::timeout(self.timeout, read)
            .await
            .map_err(|_| DomainError::NetworkFailed)??;
        if bytes.is_empty() || bytes.len() > SUBTITLE_MAX_BYTES {
            return Err(DomainError::SubtitleUnavailable);
        }
        let directory = self.directory.clone();
        let file_name = format!("{}.{}", found.name, format.extension());
        tokio::task::spawn_blocking(move || {
            let file = write_download(&directory, format, &bytes)?;
            let bytes = read_limited_bytes(&file.0)?;
            Ok(PickedSubtitle { file_name, bytes })
        })
        .await
        .map_err(|_| DomainError::SubtitleUnavailable)?
    }
}

fn write_download(
    directory: &Path,
    format: SubtitleFormat,
    bytes: &[u8],
) -> Result<TempDownload, DomainError> {
    let failed = |_| DomainError::SubtitleUnavailable;
    std::fs::create_dir_all(directory).map_err(failed)?;
    cleanup_stale_subtitle_temp_files_in(
        directory,
        crate::platform::clock::now_utc(),
        STALE_DOWNLOAD_AGE,
    );
    let token = super::token::confirmation_token().ok_or(DomainError::SubtitleUnavailable)?;
    let path = directory.join(format!(
        "{SUBTITLE_TEMP_PREFIX}{token}.{}",
        format.extension()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(failed)?;
    let download = TempDownload(path);
    file.write_all(bytes).map_err(failed)?;
    Ok(download)
}

impl ServerSubtitleFetcher for DownloadingSubtitleFetcher {
    fn fetch<'a>(
        &'a self,
        subtitle: &'a ServerSubtitleMatch,
    ) -> PinFuture<'a, Result<PickedSubtitle, DomainError>> {
        Box::pin(self.download(subtitle))
    }
}
