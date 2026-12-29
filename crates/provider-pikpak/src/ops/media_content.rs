//! P-6b: image and thumbnail content for the viewer (PV-37..PV-39, M8-R32).
//!
//! Both reads resolve DRV-04, hand the signed link to the injected content
//! plane and stream back at most the registered budget. Nothing is cached:
//! a link exists only for the duration of one read (PV-12, SEC-01).

use std::sync::Arc;

use mypikpak_core::playback::ports::{
    IMAGE_MAX_BYTES, MediaBytes, MediaContent, PinFuture, TEXT_MAX_BYTES, THUMB_MAX_BYTES,
    TextBytes,
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
    playback::{StreamGrant, is_text_like_name},
};
use serde_json::Value;

use crate::ops::client::Client;
use crate::ops::download::{expired_status, parse_content_range};
use crate::ops::file_source;
use crate::ops::media_parallel::{PARALLEL_THRESHOLD_BYTES, download_parallel};
use crate::ops::shared_files::SharedFiles;
use crate::transport::{
    ApiTransport, ContentBody, ContentTransport, SecretText, Sleeper, TokioSleeper,
};
use crate::wire::links;
use crate::wire::{decode_entry, decode_file};

/// First buffer reservation: the read grows on demand instead of trusting a
/// server number (PV-40).
const INITIAL_BUFFER_BYTES: u64 = crate::transport::tuning::INITIAL_BUFFER_BYTES;

/// Which content was asked for: it fixes the DRV-04 `usage` parameter, the
/// link family and the byte budget (PV-37/PV-38).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    Image,
    Thumbnail,
    LargeThumbnail,
    Text,
}

impl Purpose {
    fn budget(self) -> u64 {
        let bytes = match self {
            Purpose::Image | Purpose::LargeThumbnail => IMAGE_MAX_BYTES,
            Purpose::Thumbnail => THUMB_MAX_BYTES,
            Purpose::Text => TEXT_MAX_BYTES,
        };
        u64::try_from(bytes).unwrap_or(u64::MAX)
    }
}

/// One resolved link plus the size that may be refused before downloading.
pub(super) struct ContentLink {
    pub(super) url: SecretText,
    /// Thumbnails have no declared size of their own: the entry `size` is the
    /// original image and must never veto a small thumbnail (PV-38).
    pub(super) declared_size: Option<u64>,
}

pub trait ContentGrantResolver: Send + Sync {
    fn resolve_content_grant(
        &self,
        account: &str,
        grant: &StreamGrant,
    ) -> Result<(SecretText, Option<u64>), DomainError>;
}

pub struct PikPakMediaContent<
    T: ApiTransport,
    CT: ContentTransport + ?Sized,
    S: Sleeper = TokioSleeper,
> {
    client: Client<T, S>,
    content: Arc<CT>,
    grant_resolver: Option<Arc<dyn ContentGrantResolver>>,
    shared_files: Arc<SharedFiles>,
}

impl<T: ApiTransport, CT: ContentTransport + ?Sized> PikPakMediaContent<T, CT, TokioSleeper> {
    pub fn new(transport: T, content: Arc<CT>) -> Self {
        Self::with_sleeper(transport, content, TokioSleeper)
    }
}

impl<T: ApiTransport, CT: ContentTransport + ?Sized, S: Sleeper> PikPakMediaContent<T, CT, S> {
    pub fn with_sleeper(transport: T, content: Arc<CT>, sleeper: S) -> Self {
        Self {
            client: Client::with_sleeper(transport, sleeper),
            content,
            grant_resolver: None,
            shared_files: Arc::new(SharedFiles::new()),
        }
    }

    pub fn with_grant_resolver(mut self, resolver: Arc<dyn ContentGrantResolver>) -> Self {
        self.grant_resolver = Some(resolver);
        self
    }

    pub fn with_shared_files(mut self, shares: Arc<SharedFiles>) -> Self {
        self.shared_files = shares;
        self
    }

    pub(super) fn content_transport(&self) -> &CT {
        &self.content
    }

    /// PV-39: an expired link is resolved again exactly once; a second
    /// expiry is reported and no link is carried between attempts.
    /// A large thumbnail that is not generated yet gets the same single
    /// DRV-04 refresh before the format counts as unsupported (R58-D).
    async fn read(&self, entry: &EntryId, purpose: Purpose) -> Result<MediaBytes, DomainError> {
        if purpose == Purpose::Image {
            let link = self.resolve(entry, Purpose::Image).await?;
            let budget = Purpose::Image.budget();
            if let Some(total) = link.declared_size
                && total > PARALLEL_THRESHOLD_BYTES
            {
                return download_parallel(self, entry, link, total, budget).await;
            }
            return match self.download_single(link, budget).await {
                Err(DomainError::TransferSourceExpired) => self.read_once(entry, purpose).await,
                other => other,
            };
        }
        let first = self.read_once(entry, purpose).await;
        match first {
            Err(DomainError::TransferSourceExpired) => self.read_once(entry, purpose).await,
            Err(DomainError::PreviewUnsupported) if purpose == Purpose::LargeThumbnail => {
                self.read_once(entry, purpose).await
            }
            _ => first,
        }
    }

    async fn read_once(
        &self,
        entry: &EntryId,
        purpose: Purpose,
    ) -> Result<MediaBytes, DomainError> {
        let link = self.resolve(entry, purpose).await?;
        self.download_single(link, purpose.budget()).await
    }

    /// COL-3g-3: the same image read as `Purpose::Image`, but the declared
    /// size is refused against a tighter budget before any byte is pulled.
    /// THC-B06 slice behaviour is unchanged.
    async fn read_image_capped(
        &self,
        entry: &EntryId,
        budget: u64,
    ) -> Result<MediaBytes, DomainError> {
        let link = self.resolve(entry, Purpose::Image).await?;
        if let Some(total) = link.declared_size {
            if total > budget {
                return Err(DomainError::SourceUnreadable);
            }
            if total > PARALLEL_THRESHOLD_BYTES {
                return download_parallel(self, entry, link, total, budget).await;
            }
        }
        match self.download_single(link, budget).await {
            Err(DomainError::TransferSourceExpired) => {
                let link = self.resolve(entry, Purpose::Image).await?;
                if link.declared_size.is_some_and(|total| total > budget) {
                    return Err(DomainError::SourceUnreadable);
                }
                self.download_single(link, budget).await
            }
            other => other,
        }
    }

    async fn read_text_once(&self, entry: &EntryId) -> Result<TextBytes, DomainError> {
        let link = self.resolve(entry, Purpose::Text).await?;
        self.download_text(link).await
    }

    async fn read_image_with_grant(
        &self,
        account: &str,
        entry: &EntryId,
        grant: Option<&StreamGrant>,
    ) -> Result<MediaBytes, DomainError> {
        if let (Some(resolver), Some(grant)) = (&self.grant_resolver, grant)
            && let Ok((url, declared_size)) = resolver.resolve_content_grant(account, grant)
        {
            let link = ContentLink { url, declared_size };
            let budget = Purpose::Image.budget();
            if let Some(total) = link.declared_size
                && total > PARALLEL_THRESHOLD_BYTES
            {
                return download_parallel(self, entry, link, total, budget).await;
            }
            match self.download_single(link, budget).await {
                Ok(bytes) => return Ok(bytes),
                Err(DomainError::TransferSourceExpired) => {
                    return self.read_once(entry, Purpose::Image).await;
                }
                Err(err) => return Err(err),
            }
        }
        self.read(entry, Purpose::Image).await
    }

    async fn read_text_with_grant(
        &self,
        account: &str,
        entry: &EntryId,
        grant: Option<&StreamGrant>,
    ) -> Result<TextBytes, DomainError> {
        if let (Some(resolver), Some(grant)) = (&self.grant_resolver, grant)
            && let Ok((url, declared_size)) = resolver.resolve_content_grant(account, grant)
        {
            let link = ContentLink { url, declared_size };
            match self.download_text(link).await {
                Ok(bytes) => return Ok(bytes),
                Err(DomainError::TransferSourceExpired) => {
                    return self.read_text_once(entry).await;
                }
                Err(err) => return Err(err),
            }
        }
        let first = self.read_text_once(entry).await;
        if matches!(first, Err(DomainError::TransferSourceExpired)) {
            self.read_text_once(entry).await
        } else {
            first
        }
    }

    pub(super) async fn resolve(
        &self,
        entry: &EntryId,
        purpose: Purpose,
    ) -> Result<ContentLink, DomainError> {
        let query = match purpose {
            // PV-37 / TRN-01: the download link family only appears with
            // `usage=ALL`; `medias` is never a source (PV-19).
            Purpose::Image => vec![("usage".to_owned(), "ALL".to_owned())],
            // PV-38 / DRV-04: the thumbnail needs metadata only, and the live
            // gateway populates `thumbnail_link` only when `thumbnail_size` is
            // non-empty (P02 phase-2 live: empty size => empty link).
            Purpose::Thumbnail => vec![("thumbnail_size".to_owned(), "SIZE_SMALL".to_owned())],
            Purpose::LargeThumbnail => vec![("thumbnail_size".to_owned(), "SIZE_LARGE".to_owned())],
            Purpose::Text => vec![("usage".to_owned(), "ALL".to_owned())],
        };
        let body = file_source::file_detail(&self.client, &self.shared_files, entry, query).await?;
        match purpose {
            Purpose::Image => image_link(&body),
            Purpose::Thumbnail | Purpose::LargeThumbnail => thumbnail_link(&body, purpose),
            Purpose::Text => text_link(&body),
        }
    }

    /// PV-20/PV-28/PV-37: the declared promise is checked against the budget
    /// before a single body byte is pulled, then the body is streamed and the
    /// mime is sniffed from the file head.
    pub(super) async fn download_single(
        &self,
        link: ContentLink,
        budget: u64,
    ) -> Result<MediaBytes, DomainError> {
        if link.declared_size.is_some_and(|size| size > budget) {
            return Err(DomainError::SourceUnreadable);
        }
        let response = match self.content.get_range(&link.url, 0, budget).await {
            Ok(response) => response,
            Err(_) => return Err(DomainError::NetworkFailed),
        };
        if expired_status(response.status) {
            // PV-39: the caller resolves DRV-04 once more.
            return Err(DomainError::TransferSourceExpired);
        }
        // P02 phase-2 live: the thumbnail server answers 200 with neither
        // Content-Length nor Content-Range (chunked whole body). There is no
        // promised window to check, so read until the body ends, capped by the
        // budget; overrun is the unreadable class, not a mismatch.
        if response.status == 200 && response.content_length.is_none() {
            let bytes = collect_to_end(response.body, budget).await?;
            let mime = sniff_mime(&bytes)?;
            return Ok(MediaBytes { bytes, mime });
        }
        let window = promised_window(
            response.status,
            response.content_range.as_deref(),
            response.content_length,
            link.declared_size,
            budget,
        )?;
        let bytes = collect_body(response.body, window, budget).await?;
        // PV-39: the mime is sniffed before the bytes are handed over.
        let mime = sniff_mime(&bytes)?;
        Ok(MediaBytes { bytes, mime })
    }

    async fn download_text(&self, link: ContentLink) -> Result<TextBytes, DomainError> {
        let budget = TEXT_MAX_BYTES as u64;
        let response = self
            .content
            .get_range(&link.url, 0, budget)
            .await
            .map_err(|_| DomainError::NetworkFailed)?;
        if expired_status(response.status) {
            return Err(DomainError::TransferSourceExpired);
        }
        match response.status {
            206 => {
                let (first, last, total) = parse_content_range(response.content_range.as_deref())
                    .ok_or(DomainError::TransferSourceMismatch)?;
                let window = last.saturating_sub(first).saturating_add(1);
                if first != 0 || window == 0 || window > budget || window != total.min(budget) {
                    return Err(DomainError::TransferSourceMismatch);
                }
                if response
                    .content_length
                    .is_some_and(|length| length != window)
                {
                    return Err(DomainError::TransferSourceMismatch);
                }
                let bytes = collect_body(response.body, window, budget).await?;
                Ok(TextBytes {
                    truncated: total > budget,
                    bytes,
                })
            }
            200 => collect_text_prefix(response.body, budget).await,
            _ => Err(DomainError::NetworkFailed),
        }
    }
}

impl<T: ApiTransport, CT: ContentTransport + ?Sized, S: Sleeper> MediaContent
    for PikPakMediaContent<T, CT, S>
{
    /// PV-37: the account is only meaningful to the `ApiTransport`
    /// implementation; the content plane never sees it (PV-20).
    fn image<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        Box::pin(async move { self.read(entry, Purpose::Image).await })
    }

    fn image_capped<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
        max_bytes: usize,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        Box::pin(async move { self.read_image_capped(entry, max_bytes as u64).await })
    }

    fn thumbnail<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        Box::pin(async move { self.read(entry, Purpose::Thumbnail).await })
    }

    fn large_thumbnail<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        Box::pin(async move { self.read(entry, Purpose::LargeThumbnail).await })
    }

    fn text<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<TextBytes, DomainError>> {
        Box::pin(async move {
            let first = self.read_text_once(entry).await;
            if matches!(first, Err(DomainError::TransferSourceExpired)) {
                self.read_text_once(entry).await
            } else {
                first
            }
        })
    }

    fn image_with_grant<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        grant: Option<&'a StreamGrant>,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        Box::pin(async move { self.read_image_with_grant(account, entry, grant).await })
    }

    fn text_with_grant<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        grant: Option<&'a StreamGrant>,
    ) -> PinFuture<'a, Result<TextBytes, DomainError>> {
        Box::pin(async move { self.read_text_with_grant(account, entry, grant).await })
    }
}

/// PV-37: only an image entry may be read as an image, decided before the
/// link is used, and the link rule is PV-19 (`octet-stream` first,
/// `web_content_link` as the fallback, `medias` never).
fn image_link(body: &Value) -> Result<ContentLink, DomainError> {
    let wire = decode_file(body).map_err(|_| DomainError::DriveInvalidResponse)?;
    let entry = decode_entry(&wire).map_err(|_| DomainError::DriveInvalidResponse)?;
    if entry.category != EntryCategory::Image {
        return Err(DomainError::InvalidInput);
    }
    let link = links::parse_download(body).map_err(|_| DomainError::DriveInvalidResponse)?;
    let url = https_link(link.link_url.ok_or(DomainError::DriveInvalidResponse)?)?;
    Ok(ContentLink {
        url,
        declared_size: link.size,
    })
}

/// PV-38: `thumbnail_link` only; a missing link is an unreadable source and
/// must never fall back to the original image. For the viewer's large
/// thumbnail a missing link means the server cannot render this format at
/// all — a distinct, non-transient code (R58-D).
fn thumbnail_link(body: &Value, purpose: Purpose) -> Result<ContentLink, DomainError> {
    let missing = match purpose {
        Purpose::LargeThumbnail => DomainError::PreviewUnsupported,
        _ => DomainError::SourceUnreadable,
    };
    let link = links::thumbnail_url(body).ok_or(missing)?;
    Ok(ContentLink {
        url: https_link(link)?,
        declared_size: None,
    })
}

fn text_link(body: &Value) -> Result<ContentLink, DomainError> {
    let wire = decode_file(body).map_err(|_| DomainError::DriveInvalidResponse)?;
    let entry = decode_entry(&wire).map_err(|_| DomainError::DriveInvalidResponse)?;
    if !is_text_like_name(&entry.name) {
        return Err(DomainError::InvalidInput);
    }
    let link = links::parse_download(body).map_err(|_| DomainError::DriveInvalidResponse)?;
    let url = https_link(link.link_url.ok_or(DomainError::DriveInvalidResponse)?)?;
    Ok(ContentLink {
        url,
        declared_size: link.size,
    })
}

/// PV-20: the content plane only ever receives an https link without
/// userinfo; an unusable link shape is a bad server answer.
fn https_link(url: SecretText) -> Result<SecretText, DomainError> {
    links::is_downloadable(url.expose())
        .then_some(url)
        .ok_or(DomainError::DriveInvalidResponse)
}

/// PV-20/PV-40: what the answer promises. A 206 must cover the whole object
/// (`last + 1 == total`) from offset 0, and an original image must match the
/// size its entry declared; either way the read is refused before any body
/// byte is drawn.
fn promised_window(
    status: u16,
    content_range: Option<&str>,
    content_length: Option<u64>,
    declared_size: Option<u64>,
    budget: u64,
) -> Result<u64, DomainError> {
    let mismatch = DomainError::TransferSourceMismatch;
    let (window, total) = match status {
        206 => {
            let Some((first, last, total)) = parse_content_range(content_range) else {
                return Err(mismatch);
            };
            if first != 0 || last < first {
                return Err(mismatch);
            }
            (last.saturating_add(1), total)
        }
        // PV-28: a whole-body answer is judged by `content_length` alone.
        200 => {
            let Some(total) = content_length else {
                return Err(mismatch);
            };
            (total, total)
        }
        // PV-20: any other status is transient; the link stays usable.
        _ => return Err(DomainError::NetworkFailed),
    };
    if total > budget || window > budget {
        return Err(DomainError::SourceUnreadable);
    }
    if window != total {
        return Err(mismatch);
    }
    if declared_size.is_some_and(|size| size != total) {
        return Err(mismatch);
    }
    Ok(window)
}

/// PV-28/PV-37/PV-40: pulls lazily up to the promised window and no further.
/// A chunk larger than the request, or any byte past the window, is content
/// past the promise; a dead connection or a body ending inside the window is
/// the retryable network class. The buffer grows on demand.
pub(super) async fn collect_body(
    mut body: Box<dyn ContentBody>,
    window: u64,
    budget: u64,
) -> Result<Vec<u8>, DomainError> {
    let seed = usize::try_from(window.min(INITIAL_BUFFER_BYTES)).unwrap_or(0);
    let mut bytes = Vec::with_capacity(seed);
    while (bytes.len() as u64) < window {
        let want = usize::try_from(window - bytes.len() as u64).unwrap_or(usize::MAX);
        match body.next(want).await {
            // PV5-08 reasoning applies here too: an answer that cannot
            // deliver the promised bytes is treated as a lost connection.
            Err(_) | Ok(None) => return Err(DomainError::NetworkFailed),
            Ok(Some(chunk)) if chunk.is_empty() => return Err(DomainError::NetworkFailed),
            Ok(Some(chunk)) if chunk.len() > want => return Err(past_promise(window, budget)),
            Ok(Some(chunk)) => bytes.extend_from_slice(&chunk),
        }
    }
    match body.next(1).await {
        Err(_) => Err(DomainError::NetworkFailed),
        Ok(None) => Ok(bytes),
        Ok(Some(extra)) if extra.is_empty() => Ok(bytes),
        Ok(Some(_)) => Err(past_promise(window, budget)),
    }
}

/// Chunked whole-body answer (200, no Content-Length): read until the body
/// ends, capped by the budget. Overrun is the unreadable class.
async fn collect_to_end(
    mut body: Box<dyn ContentBody>,
    budget: u64,
) -> Result<Vec<u8>, DomainError> {
    let mut bytes = Vec::new();
    while (bytes.len() as u64) <= budget {
        let want = usize::try_from(budget - bytes.len() as u64 + 1).unwrap_or(usize::MAX);
        match body.next(want).await {
            Err(_) => return Err(DomainError::NetworkFailed),
            Ok(None) => return Ok(bytes),
            Ok(Some(chunk)) => {
                bytes.extend_from_slice(&chunk);
                if (bytes.len() as u64) > budget {
                    return Err(DomainError::SourceUnreadable);
                }
            }
        }
    }
    Err(DomainError::SourceUnreadable)
}

async fn collect_text_prefix(
    mut body: Box<dyn ContentBody>,
    budget: u64,
) -> Result<TextBytes, DomainError> {
    let mut bytes = Vec::new();
    while (bytes.len() as u64) <= budget {
        let want = usize::try_from(budget - bytes.len() as u64 + 1).unwrap_or(usize::MAX);
        match body.next(want).await {
            Err(_) => return Err(DomainError::NetworkFailed),
            Ok(None) => {
                return Ok(TextBytes {
                    bytes,
                    truncated: false,
                });
            }
            Ok(Some(chunk)) if chunk.is_empty() => return Err(DomainError::NetworkFailed),
            Ok(Some(chunk)) => bytes.extend_from_slice(&chunk),
        }
    }
    bytes.truncate(budget as usize);
    Ok(TextBytes {
        bytes,
        truncated: true,
    })
}

/// PV-37/PV-40: content that overruns the registered budget does not fit the
/// image; content past a smaller promise is a broken answer.
fn past_promise(window: u64, budget: u64) -> DomainError {
    if window >= budget {
        DomainError::SourceUnreadable
    } else {
        DomainError::TransferSourceMismatch
    }
}

/// PV-39: the mime comes from the file head alone; the server's `mime_type`
/// and link `type` fields are never trusted. Unrecognised magic is refused.
pub(super) fn sniff_mime(bytes: &[u8]) -> Result<String, DomainError> {
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(b"BM") {
        "image/bmp"
    } else if has_avif_brand(bytes) {
        "image/avif"
    } else if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        "image/x-icon"
    } else if is_svg_markup(bytes) {
        "image/svg+xml"
    } else {
        return Err(DomainError::SourceUnreadable);
    };
    Ok(mime.to_owned())
}

fn has_avif_brand(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[4..8] != b"ftyp" {
        return false;
    }
    let box_len = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let end = box_len.min(bytes.len()).max(12);
    let (brands, _) = bytes[8..end].as_chunks::<4>();
    brands
        .iter()
        .any(|brand| brand == b"avif" || brand == b"avis")
}

fn is_svg_markup(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let head = text.trim_start_matches('\u{feff}').trim_start();
    head.starts_with("<svg") || (head.starts_with("<?xml") && text.contains("<svg"))
}
