use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, SessionKey},
    session::AccountScope,
};

use super::{
    PlaybackService, STREAM_RESOLVE_OPERATION,
    image_cache::{ImageCacheKey, ImageCacheKind},
    ports::{
        BootstrappedPlayback, IMAGE_MAX_BYTES, MediaBytes, THUMB_MAX_BYTES,
        WORK_COVER_ORIGINAL_MAX_BYTES,
    },
    session::{DomainErrorKind, SessionRecord},
};

impl PlaybackService {
    /// Returns the active session snapshot and owning login session id for
    /// `window` (M8-R39). Fails with `SessionChanged` if the login session
    /// changed after open, or `StaleSession` if the window has no live session.
    pub fn bootstrap(&self, window: &str) -> Result<BootstrappedPlayback, DomainError> {
        if window.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let Some(record) = self.slot(window) else {
            return Err(DomainError::StaleSession);
        };
        if let Err(kind) = self.still_owned(&record) {
            return Err(match kind {
                DomainErrorKind::Closed => DomainError::StaleSession,
                DomainErrorKind::Changed => DomainError::SessionChanged,
            });
        }
        let mut opened = Self::snapshot(&record);
        opened.resume_from_ms = record.resume_from_ms();
        Ok(BootstrappedPlayback {
            opened,
            expected_session_id: record.login_session.clone(),
        })
    }

    /// Synchronous triple + login-session check (used after inserting media handles
    /// and before fitting viewer windows).
    pub fn verify_session_active(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<(), DomainError> {
        let (account, _) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        if !record.holds(key) || !Self::owns(&record, &account) {
            return Err(DomainError::StaleSession);
        }
        Ok(())
    }

    /// Reads the current image bytes for the owning viewer session, fenced
    /// before and after the content port await (M8-R32).
    /// Non-web image formats (e.g. HEIC/HEIF) use the server-rendered large
    /// thumbnail instead of the original bytes.
    pub async fn read_image(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<MediaBytes, DomainError> {
        let _fg = self.foreground_gate.enter();
        let (account, epoch, record, entry_id) =
            self.fence_media_read(key, expected_session_id, None)?;
        let content = self
            .media_content
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let entry = record.current_entry();
        let use_large_thumb = uses_large_thumbnail_for_view(&entry.entry_name);
        let cache_key = ImageCacheKey {
            account: account.clone(),
            login_epoch: epoch,
            entry_id: entry_id.clone(),
            modified_at: entry.modified_at.clone(),
            kind: if use_large_thumb {
                ImageCacheKind::LargeThumbnail
            } else {
                ImageCacheKind::Original
            },
        };
        if let Some(cached) = self.cached_image(&cache_key) {
            return Ok(cached);
        }
        let media = if use_large_thumb {
            content.large_thumbnail(&account, &entry_id).await?
        } else {
            let cached_grant = record.cached_grant();
            match content
                .image_with_grant(&account, &entry_id, cached_grant.as_ref())
                .await
            {
                Ok(media) => media,
                Err(error) => {
                    if matches!(error, DomainError::TransferSourceExpired) {
                        // PERF-R8: an expired grant must not surface as a read
                        // failure; refresh once and retry before giving up.
                        record.clear_cached_grant();
                        match content.image_with_grant(&account, &entry_id, None).await {
                            Ok(media) => media,
                            Err(retry_error) => return Err(retry_error),
                        }
                    } else {
                        return Err(error);
                    }
                }
            }
        };
        self.verify_media_read_after(key, expected_session_id, &account, epoch, &record)?;
        validate_media_bytes(&media, IMAGE_MAX_BYTES)?;
        self.store_cached_image(cache_key, media.clone());
        Ok(media)
    }

    /// Reads an adjacent image entry inside the current session's film queue
    /// for idle prefetching, fenced before and after the content port await.
    pub async fn read_image_entry(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        entry_id: &EntryId,
    ) -> Result<MediaBytes, DomainError> {
        if entry_id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (account, epoch, record, current_entry) =
            self.fence_media_read(key, expected_session_id, Some(entry_id))?;
        let content = self
            .media_content
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let item = record
            .current_film()
            .items
            .into_iter()
            .find(|item| item.entry_id == *entry_id);
        let use_large_thumb = item
            .as_ref()
            .is_some_and(|item| uses_large_thumbnail_for_view(&item.entry_name));
        let modified_at = item.and_then(|item| item.modified_at);
        let cache_key = ImageCacheKey {
            account: account.clone(),
            login_epoch: epoch,
            entry_id: entry_id.clone(),
            modified_at,
            kind: if use_large_thumb {
                ImageCacheKind::LargeThumbnail
            } else {
                ImageCacheKind::Original
            },
        };
        if let Some(cached) = self.cached_image(&cache_key) {
            return Ok(cached);
        }
        let media = if use_large_thumb {
            content.large_thumbnail(&account, entry_id).await?
        } else {
            let cached_grant = if *entry_id == current_entry {
                record.cached_grant()
            } else {
                None
            };
            content
                .image_with_grant(&account, entry_id, cached_grant.as_ref())
                .await?
        };
        validate_media_bytes(&media, IMAGE_MAX_BYTES)?;
        // VWR-FS-02: keep validated bytes for the same login epoch even when the generation
        // fence below rejects, so the UI fallback read_image hits cache without re-downloading.
        if self
            .fence(expected_session_id)
            .is_ok_and(|(committed_account, committed_epoch)| {
                committed_account == account && committed_epoch == epoch
            })
        {
            self.store_cached_image(cache_key, media.clone());
        }
        self.verify_media_read_after(key, expected_session_id, &account, epoch, &record)?;
        Ok(media)
    }

    /// COL-3g: session-fenced cover read for the workspace window. Reuses the
    /// image-viewer original pipeline (THC-B06: refresh-once on expiry,
    /// parallel Range slices > 2 MiB, the bounded image byte cache) with a
    /// 32 MiB original cap. An oversized, undecodable or failed original
    /// falls back to the server SIZE_LARGE rendition; that failure is the
    /// caller's signal to keep the grid thumbnail (COL-3g-3). No viewer
    /// session or film queue is required — only the committed login session.
    pub async fn read_work_cover_image(
        &self,
        expected_session_id: &str,
        entry_id: &EntryId,
        modified_at: Option<String>,
    ) -> Result<MediaBytes, DomainError> {
        if entry_id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        self.capability.require_enabled(STREAM_RESOLVE_OPERATION)?;
        let (account, epoch) = self.fence(expected_session_id)?;
        let content = self
            .media_content
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let original_key = ImageCacheKey {
            account: account.clone(),
            login_epoch: epoch,
            entry_id: entry_id.clone(),
            modified_at: modified_at.clone(),
            kind: ImageCacheKind::Original,
        };
        if let Some(cached) = self.cached_image(&original_key) {
            return Ok(cached);
        }
        let original = content
            .image_capped(&account, entry_id, WORK_COVER_ORIGINAL_MAX_BYTES)
            .await;
        match original {
            Ok(media) if validate_media_bytes(&media, WORK_COVER_ORIGINAL_MAX_BYTES).is_ok() => {
                self.verify_cover_read_after(expected_session_id, &account, epoch)?;
                self.store_cached_image(original_key, media.clone());
                return Ok(media);
            }
            Err(error)
                if matches!(error, DomainError::SessionChanged | DomainError::AuthDenied) =>
            {
                return Err(error);
            }
            _ => {}
        }
        // COL-3g-3: oversized / undecodable / failed original → SIZE_LARGE.
        let large_key = ImageCacheKey {
            account: account.clone(),
            login_epoch: epoch,
            entry_id: entry_id.clone(),
            modified_at,
            kind: ImageCacheKind::LargeThumbnail,
        };
        if let Some(cached) = self.cached_image(&large_key) {
            return Ok(cached);
        }
        let media = content.large_thumbnail(&account, entry_id).await?;
        self.verify_cover_read_after(expected_session_id, &account, epoch)?;
        validate_media_bytes(&media, IMAGE_MAX_BYTES)?;
        self.store_cached_image(large_key, media.clone());
        Ok(media)
    }

    fn verify_cover_read_after(
        &self,
        expected_session_id: &str,
        account: &str,
        epoch: u64,
    ) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, committed| {
                if committed == account {
                    Ok(())
                } else {
                    Err(DomainError::SessionChanged)
                }
            })
    }

    fn cached_image(&self, key: &ImageCacheKey) -> Option<MediaBytes> {
        let cached = crate::shared::sync::lock(&self.image_cache).get(key)?;
        Some(cached.as_ref().clone())
    }

    fn store_cached_image(&self, key: ImageCacheKey, media: MediaBytes) {
        crate::shared::sync::lock(&self.image_cache).insert(key, media);
    }

    /// Reads a thumbnail for an entry inside the current session's film queue,
    /// fenced before and after the content port await (M8-R32).
    pub async fn read_thumbnail(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        entry_id: &EntryId,
    ) -> Result<MediaBytes, DomainError> {
        if entry_id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (account, epoch, record, _) =
            self.fence_media_read(key, expected_session_id, Some(entry_id))?;
        let modified_at = record
            .current_film()
            .items
            .iter()
            .find(|item| item.entry_id == *entry_id)
            .and_then(|item| item.modified_at.clone());
        let media = if let Some(thumbnails) = &self.thumbnail_service {
            let bytes = thumbnails
                .fetch_thumbnail(
                    &AccountScope::from(account.as_str()),
                    entry_id,
                    modified_at.as_deref(),
                    None,
                )
                .await?;
            MediaBytes {
                mime: thumbnail_mime(&bytes)
                    .ok_or(DomainError::InvalidInput)?
                    .to_owned(),
                bytes,
            }
        } else {
            let content = self
                .media_content
                .as_ref()
                .ok_or(DomainError::UnsupportedCapability)?;
            content.thumbnail(&account, entry_id).await?
        };
        self.verify_media_read_after(key, expected_session_id, &account, epoch, &record)?;
        validate_media_bytes(&media, THUMB_MAX_BYTES)?;
        Ok(media)
    }

    /// Reads the `SIZE_LARGE` server thumbnail for an entry inside the current
    /// session's film queue, used as a stage placeholder before the original
    /// finishes downloading (I1-a).
    pub async fn read_large_thumbnail(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        entry_id: &EntryId,
    ) -> Result<MediaBytes, DomainError> {
        if entry_id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (account, epoch, record, _) =
            self.fence_media_read(key, expected_session_id, Some(entry_id))?;
        let content = self
            .media_content
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let media = content.large_thumbnail(&account, entry_id).await?;
        self.verify_media_read_after(key, expected_session_id, &account, epoch, &record)?;
        validate_media_bytes(&media, IMAGE_MAX_BYTES)?;
        Ok(media)
    }

    pub(super) fn fence_media_read(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        thumb_entry: Option<&EntryId>,
    ) -> Result<(String, u64, Arc<SessionRecord>, EntryId), DomainError> {
        self.capability.require_enabled(STREAM_RESOLVE_OPERATION)?;
        let (account, epoch) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        if !record.holds(key) || !Self::owns(&record, &account) {
            return Err(DomainError::StaleSession);
        }
        if let Some(entry_id) = thumb_entry {
            let in_queue = record
                .current_film()
                .items
                .iter()
                .any(|item| item.entry_id == *entry_id);
            if !in_queue {
                return Err(DomainError::InvalidInput);
            }
        }
        let current_entry = record.current_entry().entry_id;
        Ok((account, epoch, record, current_entry))
    }

    pub(super) fn verify_media_read_after(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        account: &str,
        epoch: u64,
        record: &Arc<SessionRecord>,
    ) -> Result<(), DomainError> {
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, committed| {
                if committed == account {
                    Ok(())
                } else {
                    Err(DomainError::SessionChanged)
                }
            })?;
        let Some(current) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        if !Arc::ptr_eq(record, &current) || !record.holds(key) || !Self::owns(record, account) {
            return Err(DomainError::StaleSession);
        }
        Ok(())
    }
}

fn thumbnail_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else if has_avif_brand(bytes) {
        Some("image/avif")
    } else if is_svg_markup(bytes) {
        Some("image/svg+xml")
    } else if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        Some("image/x-icon")
    } else {
        None
    }
}

pub(crate) fn uses_large_thumbnail_for_view(entry_name: &str) -> bool {
    let Some((_, ext)) = entry_name.rsplit_once('.') else {
        return false;
    };
    !matches!(
        ext.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "avif" | "svg" | "ico"
    )
}

pub(crate) fn validate_media_bytes(
    media: &MediaBytes,
    max_bytes: usize,
) -> Result<(), DomainError> {
    if media.bytes.is_empty() || media.bytes.len() > max_bytes {
        return Err(DomainError::InvalidInput);
    }
    let valid_magic = match media.mime.as_str() {
        "image/png" => media.bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => media.bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        "image/webp" => {
            media.bytes.len() >= 12
                && &media.bytes[0..4] == b"RIFF"
                && &media.bytes[8..12] == b"WEBP"
        }
        "image/gif" => media.bytes.starts_with(b"GIF87a") || media.bytes.starts_with(b"GIF89a"),
        "image/bmp" => media.bytes.starts_with(b"BM"),
        "image/avif" => has_avif_brand(&media.bytes),
        "image/svg+xml" => is_svg_markup(&media.bytes),
        "image/x-icon" => media.bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]),
        _ => false,
    };
    if valid_magic {
        Ok(())
    } else {
        Err(DomainError::InvalidInput)
    }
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
