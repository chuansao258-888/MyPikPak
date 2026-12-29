//! SCRX R5: the ports the background subtitle worker depends on. The web and
//! server sources live behind `SubtitleSourcePort`; a presigned download link
//! never crosses this boundary, so it cannot be persisted or logged.

use super::super::ports::{CloudWritePort, LibraryFuture, StagingPort, SubtitleJob};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

/// A presigned subtitle link. It only lives in memory; `Debug` is redacted so a
/// stray `{:?}` can never put it in a log line (SEC-01).
pub struct PresignedUrl(String);

impl PresignedUrl {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for PresignedUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PresignedUrl([REDACTED])")
    }
}

/// What a source needs to look a subtitle up. `content_hash`/`duration_ms`
/// enable the server source; when either is missing it is skipped (R4).
#[derive(Clone, Debug)]
pub struct SubtitleQuery<'a> {
    pub account: &'a str,
    pub code: &'a str,
    pub video_name: &'a str,
    pub content_hash: Option<&'a str>,
    pub duration_ms: Option<u64>,
}

/// A subtitle ready to upload. No URL: the bytes are already downloaded.
#[derive(Clone, PartialEq, Eq)]
pub struct PickedSubtitle {
    /// Source name recorded on the job row (`server`/`xunlei`/`subtitlecat`).
    pub source: String,
    /// `zh-Hans` / `zh-Hant` / `und`.
    pub lang: String,
    /// `srt` / `ass` / `ssa` / `vtt`.
    pub ext: String,
    pub bytes: Vec<u8>,
}

impl PickedSubtitle {
    /// SCRX-S4: `<main video stem>.<lang>.<ext>`.
    pub fn file_name(&self, video_name: &str) -> String {
        let stem = video_name
            .rsplit_once('.')
            .map_or(video_name, |(stem, _)| stem);
        format!("{stem}.{}.{}", self.lang, self.ext)
    }
}

impl std::fmt::Debug for PickedSubtitle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PickedSubtitle")
            .field("source", &self.source)
            .field("lang", &self.lang)
            .field("ext", &self.ext)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// SCRX-S2: tries the sources in order and returns the first hit. A transient
/// failure is `Err` (the worker retries); "no source had it" is `Ok(None)`.
pub trait SubtitleSourcePort: Send + Sync {
    fn find<'a>(&'a self, query: SubtitleQuery<'a>) -> LibraryFuture<'a, Option<PickedSubtitle>>;
}

pub struct SubtitlePorts {
    pub sources: Arc<dyn SubtitleSourcePort>,
    pub cloud: Arc<dyn CloudWritePort>,
    pub staging: Arc<dyn StagingPort>,
    pub events: UnboundedSender<SubtitleJob>,
}

#[derive(Clone)]
pub(crate) struct SubtitleEventSink {
    pub session_id: String,
    pub account: String,
    pub events: UnboundedSender<SubtitleJob>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_presigned_url_never_logged() {
        let url = PresignedUrl::new("https://signed.example/secret-token.srt");
        let debug = format!("{url:?}");
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains("secret-token"));
        assert!(!debug.contains("https"));
        // The raw value stays reachable only through the accessor.
        assert_eq!(url.as_str(), "https://signed.example/secret-token.srt");
    }

    #[test]
    fn picked_subtitle_file_name_uses_video_stem() {
        let pick = PickedSubtitle {
            source: "xunlei".into(),
            lang: "zh-Hans".into(),
            ext: "srt".into(),
            bytes: vec![],
        };
        assert_eq!(pick.file_name("SSIS-001.mp4"), "SSIS-001.zh-Hans.srt");
        assert_eq!(pick.file_name("SSIS-001"), "SSIS-001.zh-Hans.srt");
    }
}
