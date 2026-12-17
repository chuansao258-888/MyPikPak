//! CLD-PV-2/5: third-party link preview behind a port. The adapter (scrape)
//! owns HTTP and parsing; this module owns the switch, the silent failure
//! policy and the sanitizing of untrusted third-party data (R1, R3).

use std::sync::Arc;

use super::{links::sanitize_display, ports::CloudFuture};

/// An absurd file count is dropped rather than shown.
pub use crate::limits::PREVIEW_MAX_FILE_COUNT;
/// A byte size above 2^53 cannot survive a JavaScript number; it is dropped.
pub use crate::limits::PREVIEW_MAX_SAFE_INTEGER;
/// Display cap for a third-party file name (R3: hints keep their 64).
pub use crate::limits::PREVIEW_NAME_MAX_CHARS;
/// R1/R6: the cover never exceeds this; the adapter streams with the same cap.
pub const PREVIEW_MAX_COVER_BYTES: usize = mypikpak_domain::limits::THUMBNAIL_MAX_BYTES as usize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewCover {
    /// Whitelisted MIME (`image/jpeg`, `image/png`, `image/webp`), sniffed
    /// from the magic number only — never decoded (R8).
    pub mime: &'static str,
    /// PV-CR-9: shared so a cache hit never copies up to 2 MiB.
    pub bytes: Arc<[u8]>,
}

/// What the adapter hands back before any sanitizing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawLinkPreview {
    pub name: String,
    pub size_bytes: Option<u64>,
    pub file_count: Option<u64>,
    pub is_folder: bool,
    pub cover: Option<PreviewCover>,
}

/// The sanitized preview the desktop layer turns into an IPC DTO.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkPreview {
    pub name: Option<String>,
    pub size_bytes: Option<u64>,
    pub file_count: Option<u32>,
    pub is_folder: bool,
    pub cover: Option<PreviewCover>,
}

/// R1: the adapter port. One call performs at most the JSON request plus one
/// cover download; the service never retries.
pub trait LinkPreviewSource: Send + Sync {
    fn preview(&self, link: &str) -> CloudFuture<'_, Option<RawLinkPreview>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkPreviewOutcome {
    /// Switch off or no adapter assembled: nothing was requested.
    Disabled,
    /// The adapter answered but had no preview (`UNKNOWN`, empty response).
    Missing,
    /// The adapter or transport failed; the caller stays silent.
    Failed,
    Found(LinkPreview),
}

/// CLD-PV-2: applies the setting and sanitizes whatever the adapter said. The
/// on/off switch lives in the desktop layer (PV-CR-3): with no adapter
/// assembled this reports `Disabled` and sends nothing.
pub struct LinkPreviewService {
    source: Option<Arc<dyn LinkPreviewSource>>,
}

impl LinkPreviewService {
    pub fn new(source: Option<Arc<dyn LinkPreviewSource>>) -> Self {
        Self { source }
    }

    pub async fn preview(&self, link: &str) -> LinkPreviewOutcome {
        let Some(source) = &self.source else {
            return LinkPreviewOutcome::Disabled;
        };
        match source.preview(link).await {
            Ok(Some(raw)) => LinkPreviewOutcome::Found(Self::finish(raw)),
            Ok(None) => LinkPreviewOutcome::Missing,
            Err(_) => LinkPreviewOutcome::Failed,
        }
    }

    /// R3: pure sanitizing boundary for third-party data.
    pub fn finish(raw: RawLinkPreview) -> LinkPreview {
        let name = sanitize_display(&raw.name, PREVIEW_NAME_MAX_CHARS);
        LinkPreview {
            name: (!name.trim().is_empty()).then_some(name),
            size_bytes: raw
                .size_bytes
                .filter(|size| *size <= PREVIEW_MAX_SAFE_INTEGER),
            file_count: raw
                .file_count
                .filter(|count| *count <= PREVIEW_MAX_FILE_COUNT)
                .map(|count| count as u32),
            is_folder: raw.is_folder,
            cover: raw
                .cover
                .filter(|cover| cover.bytes.len() <= PREVIEW_MAX_COVER_BYTES),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use mypikpak_domain::error::DomainError;

    use super::*;

    /// Models the adapter contract: one JSON request, plus one cover request
    /// when the preview carries a screenshot. Counts what a real request burst
    /// would be so the service's no-retry rule is observable.
    #[derive(Default)]
    struct ScriptedSource {
        calls: AtomicUsize,
        requests: AtomicUsize,
        fail: bool,
        missing: bool,
        oversized_cover: bool,
    }

    impl LinkPreviewSource for ScriptedSource {
        fn preview(&self, _link: &str) -> CloudFuture<'_, Option<RawLinkPreview>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::Relaxed);
                self.requests.fetch_add(1, Ordering::Relaxed);
                if self.fail {
                    return Err(DomainError::NetworkFailed);
                }
                if self.missing {
                    return Ok(None);
                }
                self.requests.fetch_add(1, Ordering::Relaxed);
                Ok(Some(RawLinkPreview {
                    name: "示例视频.mkv".into(),
                    size_bytes: Some(1024),
                    file_count: Some(1),
                    is_folder: false,
                    cover: Some(PreviewCover {
                        mime: "image/png",
                        bytes: if self.oversized_cover {
                            vec![0_u8; PREVIEW_MAX_COVER_BYTES + 1].into()
                        } else {
                            vec![0x89, b'P', b'N', b'G'].into()
                        },
                    }),
                }))
            })
        }
    }

    fn build(source: ScriptedSource) -> (Arc<ScriptedSource>, LinkPreviewService) {
        let source = Arc::new(source);
        let service = LinkPreviewService::new(Some(source.clone() as Arc<dyn LinkPreviewSource>));
        (source, service)
    }

    #[tokio::test]
    async fn no_source_is_disabled() {
        let service = LinkPreviewService::new(None);
        assert_eq!(
            service.preview("magnet:?xt=urn:btih:demo").await,
            LinkPreviewOutcome::Disabled
        );
    }

    #[tokio::test]
    async fn json_timeout_is_silent_failure() {
        let (_source, service) = build(ScriptedSource {
            fail: true,
            ..ScriptedSource::default()
        });
        assert_eq!(
            service.preview("magnet:?xt=urn:btih:demo").await,
            LinkPreviewOutcome::Failed
        );
    }

    #[tokio::test]
    async fn image_too_large_drops_cover_keeps_name() {
        let (_source, service) = build(ScriptedSource {
            oversized_cover: true,
            ..ScriptedSource::default()
        });
        let LinkPreviewOutcome::Found(preview) = service.preview("magnet:?xt=urn:btih:demo").await
        else {
            panic!("expected a preview");
        };
        assert!(preview.cover.is_none());
        assert_eq!(preview.name.as_deref(), Some("示例视频.mkv"));
        assert_eq!(preview.size_bytes, Some(1024));
    }

    #[tokio::test]
    async fn at_most_two_whatslink_requests() {
        let (source, service) = build(ScriptedSource::default());
        assert!(matches!(
            service.preview("magnet:?xt=urn:btih:demo").await,
            LinkPreviewOutcome::Found(_)
        ));
        assert_eq!(source.calls.load(Ordering::Relaxed), 1);
        assert_eq!(source.requests.load(Ordering::Relaxed), 2);

        let (failing, failing_service) = build(ScriptedSource {
            fail: true,
            ..ScriptedSource::default()
        });
        assert_eq!(
            failing_service.preview("magnet:?xt=urn:btih:demo").await,
            LinkPreviewOutcome::Failed
        );
        // A failure is never retried: one JSON request, nothing else.
        assert_eq!(failing.calls.load(Ordering::Relaxed), 1);
        assert_eq!(failing.requests.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn whatslink_caps_name_and_numbers() {
        let outcome = LinkPreviewService::finish(RawLinkPreview {
            name: format!("{}\u{1}", "名".repeat(300)),
            size_bytes: Some(PREVIEW_MAX_SAFE_INTEGER + 1),
            file_count: Some(PREVIEW_MAX_FILE_COUNT + 1),
            is_folder: true,
            cover: None,
        });
        let name = outcome.name.expect("name survives truncation");
        assert_eq!(name.chars().count(), PREVIEW_NAME_MAX_CHARS);
        assert!(name.chars().all(|c| c != '\u{1}'));
        assert_eq!(outcome.size_bytes, None);
        assert_eq!(outcome.file_count, None);
        assert!(outcome.is_folder);

        let blank = LinkPreviewService::finish(RawLinkPreview {
            name: "  ".into(),
            size_bytes: Some(2048),
            file_count: Some(3),
            is_folder: true,
            cover: None,
        });
        assert_eq!(blank.name, None);
        assert_eq!(blank.file_count, Some(3));
    }
}
