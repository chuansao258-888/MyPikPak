use mypikpak_core::sync::lock;
use std::{
    collections::VecDeque,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};

use mypikpak_core::thumbnails::{ThumbnailCancelToken, ThumbnailSize, normalize_modified_at};
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    http::{ErrorSignal, HttpClass, classify_http},
    limits::THUMBNAIL_MAX_BYTES,
    session::AccountScope,
    settings::SecretText,
};
use mypikpak_provider_pikpak::ContentTransport;

use super::media_handles::is_valid_media_handle;

pub use crate::limits::THUMB_HANDLE_MAX_ITEMS;
/// CLIP-3b: a preview card image is small by contract, and the budget is what
/// keeps a hostile or oversized link from buffering into memory.
pub const PREVIEW_IMAGE_MAX_BYTES: usize = THUMBNAIL_MAX_BYTES as usize;

/// One preview fetch: bytes out, or a domain error. The link never returns.
pub type PreviewFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<u8>, DomainError>> + Send + 'a>>;

/// Fetches the bytes behind a provider-signed preview link. The link is a
/// `SecretText` and stays inside the desktop process: only bytes cross back.
pub trait PreviewImageSource: Send + Sync {
    fn fetch<'a>(&'a self, url: &'a SecretText, max_bytes: usize) -> PreviewFuture<'a>;
}

/// The real-PikPak source: the provider's content plane, deliberately without
/// account headers (PV-20/PV-28), mirroring the subtitle link reader.
pub struct ContentPreviewImages(pub(super) Arc<dyn ContentTransport>);

impl PreviewImageSource for ContentPreviewImages {
    fn fetch<'a>(&'a self, url: &'a SecretText, max_bytes: usize) -> PreviewFuture<'a> {
        Box::pin(async move {
            let link = mypikpak_provider_pikpak::SecretText::new(url.expose().to_owned());
            // One byte past the budget makes an oversized body detectable.
            let window = (max_bytes as u64).saturating_add(1);
            let mut response = self
                .0
                .get_range(&link, 0, window)
                .await
                .map_err(|_| DomainError::NetworkFailed)?;
            let signal = ErrorSignal {
                status: response.status,
                ..ErrorSignal::default()
            };
            if !matches!(
                classify_http(&signal, false),
                HttpClass::Success | HttpClass::PartialContent
            ) {
                return Err(DomainError::SourceUnreadable);
            }
            let mut bytes = Vec::new();
            while bytes.len() <= max_bytes {
                let want = max_bytes + 1 - bytes.len();
                match response.body.next(want).await {
                    Err(_) => return Err(DomainError::NetworkFailed),
                    Ok(None) => return Ok(bytes),
                    Ok(Some(chunk)) => {
                        bytes.extend_from_slice(&chunk);
                        if bytes.len() > max_bytes {
                            return Err(DomainError::SourceUnreadable);
                        }
                    }
                }
            }
            Err(DomainError::SourceUnreadable)
        })
    }
}

/// APH-R1: the versioned actor-photo key (entity id + `photoAt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActorPhotoHandle {
    pub entity_id: i64,
    pub photo_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidatePictureHandle {
    pub job_id: String,
    pub folder_id: String,
    pub candidate_id: String,
}

#[derive(Clone)]
pub struct ThumbHandleTarget {
    pub handle: String,
    pub window_label: String,
    pub session_id: String,
    pub account: AccountScope,
    pub entry_id: EntryId,
    pub modified_at: Option<String>,
    /// COL-3g-4: the rendition this handle serves; part of the registration key.
    pub size: ThumbnailSize,
    pub cancel_token: ThumbnailCancelToken,
    /// CLIP-3b: a task preview is served from the provider link the create
    /// reply carried, instead of the drive entry's own thumbnail. The link is
    /// a `SecretText`, so it can never be printed or serialized.
    pub remote_url: Option<SecretText>,
    /// APH-R1: actor photo handles serve a stored photo, not a drive thumbnail.
    pub actor_photo: Option<ActorPhotoHandle>,
    /// LC84-R6: an ambiguous candidate's already-resolved cover.
    pub candidate: Option<CandidatePictureHandle>,
}

/// THC-S14 (PR-4): one issued direct link and the (window, session, entry)
/// slot it was remembered under.
type DirectLinkKey = (String, String, String);
type DirectLinkQueue = VecDeque<(DirectLinkKey, SecretText)>;

#[derive(Default)]
pub struct ThumbnailHandleRegistry {
    entries: Mutex<VecDeque<ThumbHandleTarget>>,
    /// THC-S14 (PR-4): the signed grid links issued directly (no handle) per
    /// (window, session, entry), kept as secrets so they can never be printed;
    /// dropped with the window/session exactly like handle registrations.
    /// FIFO-bounded like `entries`.
    direct_links: Mutex<DirectLinkQueue>,
}

impl ThumbnailHandleRegistry {
    /// THC-S14 (PR-4): remember the CDN URL issued for a direct grid tile so
    /// its `retry: true` re-request can report it dead. The UI never sends a
    /// URL back; only this host-side memory makes the mapping.
    pub fn remember_direct_link(
        &self,
        window_label: &str,
        session_id: &str,
        entry_id: &str,
        url: SecretText,
    ) {
        let key = (
            window_label.to_owned(),
            session_id.to_owned(),
            entry_id.to_owned(),
        );
        let mut direct = lock(&self.direct_links);
        if let Some(pos) = direct.iter().position(|(k, _)| *k == key) {
            direct.remove(pos);
        }
        while direct.len() >= THUMB_HANDLE_MAX_ITEMS {
            direct.pop_front();
        }
        direct.push_back((key, url));
    }

    /// THC-S14 (PR-4): retire the remembered issued link for one retry entry.
    pub fn take_direct_link(
        &self,
        window_label: &str,
        session_id: &str,
        entry_id: &str,
    ) -> Option<SecretText> {
        let key = (
            window_label.to_owned(),
            session_id.to_owned(),
            entry_id.to_owned(),
        );
        let mut direct = lock(&self.direct_links);
        let pos = direct.iter().position(|(k, _)| *k == key)?;
        direct.remove(pos).map(|(_, url)| url)
    }

    /// Test hook: whether a direct link is currently remembered.
    #[doc(hidden)]
    pub fn has_direct_link_for_test(
        &self,
        window_label: &str,
        session_id: &str,
        entry_id: &str,
    ) -> bool {
        let key = (
            window_label.to_owned(),
            session_id.to_owned(),
            entry_id.to_owned(),
        );
        lock(&self.direct_links).iter().any(|(k, _)| *k == key)
    }

    /// Registers a grid-rendition handle for
    /// (window, session, entry, normalised modified time).
    pub fn insert(
        &self,
        window_label: &str,
        session_id: &str,
        account: AccountScope,
        entry_id: EntryId,
        modified_at: Option<String>,
        cancel_token: ThumbnailCancelToken,
    ) -> Option<String> {
        self.insert_sized(
            window_label,
            session_id,
            account,
            entry_id,
            modified_at,
            ThumbnailSize::Grid,
            cancel_token,
        )
    }

    /// Registers a handle for (window, session, entry, normalised modified
    /// time, rendition size). THC-B02 (amended 2026-12-10, supersedes R59-F
    /// C2): while a matching registration is in the registry the SAME handle
    /// is returned — INCLUDING across cancel_entries — so the thumbnail URL
    /// is stable and WebView2's HTTP cache (the protocol answers with a long
    /// max-age) can reuse the decoded image. A re-insert re-arms the
    /// registration with the fresh cancel token.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_sized(
        &self,
        window_label: &str,
        session_id: &str,
        account: AccountScope,
        entry_id: EntryId,
        modified_at: Option<String>,
        size: ThumbnailSize,
        cancel_token: ThumbnailCancelToken,
    ) -> Option<String> {
        let modified_at = normalize_modified_at(modified_at.as_deref());
        let key_entry = entry_id.clone();
        let key_modified = modified_at.clone();
        self.insert_target(
            window_label,
            session_id,
            account,
            entry_id,
            modified_at,
            size,
            None,
            None,
            cancel_token,
            |entry| {
                entry.window_label == window_label
                    && entry.session_id == session_id
                    && entry.entry_id == key_entry
                    && entry.modified_at == key_modified
                    && entry.size == size
            },
        )
    }

    /// APH-R1: register a stored actor photo under the versioned key
    /// (window, session, entity id, `photoAt`); the same photo keeps its
    /// handle, a new `photoAt` gets a new handle.
    pub fn insert_actor_photo(
        &self,
        window_label: &str,
        session_id: &str,
        account: AccountScope,
        entity_id: i64,
        photo_at: i64,
        cancel_token: ThumbnailCancelToken,
    ) -> Option<String> {
        let key = ActorPhotoHandle {
            entity_id,
            photo_at,
        };
        self.insert_target(
            window_label,
            session_id,
            account,
            EntryId(format!("actor-photo:{entity_id}:{photo_at}")),
            Some(photo_at.to_string()),
            ThumbnailSize::Grid,
            Some(key),
            None,
            cancel_token,
            |entry| {
                entry.window_label == window_label
                    && entry.session_id == session_id
                    && entry.actor_photo == Some(key)
            },
        )
    }

    /// LC84-R6: register one ambiguous candidate's cover under its job,
    /// folder and candidate id. A repeated registration returns the same
    /// opaque handle; the address never enters the registry.
    pub fn insert_candidate_picture(
        &self,
        window_label: &str,
        session_id: &str,
        account: AccountScope,
        key: CandidatePictureHandle,
        cancel_token: ThumbnailCancelToken,
    ) -> Option<String> {
        let match_key = key.clone();
        self.insert_target(
            window_label,
            session_id,
            account,
            EntryId(format!(
                "candidate-picture:{}:{}:{}",
                key.job_id, key.folder_id, key.candidate_id
            )),
            None,
            ThumbnailSize::Grid,
            None,
            Some(key),
            cancel_token,
            |entry| {
                entry.window_label == window_label
                    && entry.session_id == session_id
                    && entry.candidate.as_ref() == Some(&match_key)
            },
        )
    }

    /// F-12: one registry insertion for both handle kinds (drive thumbnails
    /// and stored pictures): same key match, same re-arm rule, one FIFO budget.
    #[allow(clippy::too_many_arguments)]
    fn insert_target(
        &self,
        window_label: &str,
        session_id: &str,
        account: AccountScope,
        entry_id: EntryId,
        modified_at: Option<String>,
        size: ThumbnailSize,
        actor_photo: Option<ActorPhotoHandle>,
        candidate: Option<CandidatePictureHandle>,
        cancel_token: ThumbnailCancelToken,
        matches: impl Fn(&ThumbHandleTarget) -> bool,
    ) -> Option<String> {
        let mut entries = lock(&self.entries);
        if let Some(pos) = entries.iter().position(matches) {
            let mut entry = entries.remove(pos)?;
            // Re-arm only a cancelled registration. An alive token is already
            // held by every in-flight fetch that took the target, so replacing
            // it would orphan them and cancel_entries could no longer stop
            // them. The fresh token is otherwise unused by the caller.
            if entry.cancel_token.is_cancelled() {
                entry.cancel_token = cancel_token;
            }
            let handle = entry.handle.clone();
            entries.push_back(entry);
            return Some(handle);
        }
        let handle = crate::platform::token::confirmation_token()?;
        while entries.len() >= THUMB_HANDLE_MAX_ITEMS {
            let Some(evicted) = entries.pop_front() else {
                break;
            };
            evicted.cancel_token.cancel();
        }
        entries.push_back(ThumbHandleTarget {
            handle: handle.clone(),
            window_label: window_label.to_owned(),
            session_id: session_id.to_owned(),
            account,
            entry_id,
            modified_at,
            size,
            cancel_token,
            remote_url: None,
            actor_photo,
            candidate,
        });
        Some(handle)
    }

    /// CLIP-3b: registers a task preview link under the window-scoped
    /// `mypikpak-thumb://` proxy. Re-entry with the same (window, session,
    /// task, link) returns the same handle; the raw link never leaves here.
    pub fn insert_preview(
        &self,
        window_label: &str,
        session_id: &str,
        account: AccountScope,
        task_id: &str,
        remote_url: SecretText,
        cancel_token: ThumbnailCancelToken,
    ) -> Option<String> {
        let entry_id = EntryId(format!("cloud-preview:{task_id}"));
        let mut entries = lock(&self.entries);
        if let Some(pos) = entries.iter().position(|entry| {
            entry.window_label == window_label
                && entry.session_id == session_id
                && entry.entry_id == entry_id
                && entry.remote_url.as_ref().map(SecretText::expose) == Some(remote_url.expose())
        }) {
            let entry = entries.remove(pos)?;
            let handle = entry.handle.clone();
            entries.push_back(entry);
            return Some(handle);
        }
        let handle = crate::platform::token::confirmation_token()?;
        while entries.len() >= THUMB_HANDLE_MAX_ITEMS {
            let Some(evicted) = entries.pop_front() else {
                break;
            };
            evicted.cancel_token.cancel();
        }
        entries.push_back(ThumbHandleTarget {
            handle: handle.clone(),
            window_label: window_label.to_owned(),
            session_id: session_id.to_owned(),
            account,
            entry_id,
            modified_at: None,
            size: ThumbnailSize::Grid,
            cancel_token,
            remote_url: Some(remote_url),
            actor_photo: None,
            candidate: None,
        });
        Some(handle)
    }

    pub fn get_for_window(
        &self,
        handle: &str,
        requester_window: &str,
    ) -> Option<ThumbHandleTarget> {
        if !is_valid_media_handle(handle) {
            return None;
        }
        let mut entries = lock(&self.entries);
        let pos = entries
            .iter()
            .position(|entry| entry.handle == handle && entry.window_label == requester_window)?;
        let entry = entries.remove(pos)?;
        entries.push_back(entry.clone());
        Some(entry)
    }

    /// THC-B02 (amended 2026-12-10): cancelling stops the in-flight token
    /// only; the registration keeps its handle. FIFO eviction, remove_window,
    /// clear_all and a session/account change remain the only release points
    /// (THC-B11 (5)).
    pub fn cancel_entries(&self, window_label: &str, entry_ids: &[EntryId]) {
        let entries = lock(&self.entries);
        for entry in entries.iter() {
            if entry.window_label == window_label
                && entry_ids.iter().any(|id| id == &entry.entry_id)
            {
                entry.cancel_token.cancel();
            }
        }
    }

    pub fn remove_window(&self, window_label: &str) {
        let mut entries = lock(&self.entries);
        let mut kept = VecDeque::with_capacity(entries.len());
        while let Some(entry) = entries.pop_front() {
            if entry.window_label == window_label {
                entry.cancel_token.cancel();
            } else {
                kept.push_back(entry);
            }
        }
        *entries = kept;
        // THC-S14 (PR-4): the window's issued direct links die with it.
        lock(&self.direct_links).retain(|((window, _, _), _)| window != window_label);
    }

    pub fn clear_all(&self) {
        let mut entries = lock(&self.entries);
        while let Some(entry) = entries.pop_front() {
            entry.cancel_token.cancel();
        }
        lock(&self.direct_links).clear();
    }
}

pub fn thumb_handle_url(handle: &str) -> String {
    #[cfg(windows)]
    {
        format!("http://mypikpak-thumb.localhost/{handle}")
    }
    #[cfg(not(windows))]
    {
        format!("mypikpak-thumb://localhost/{handle}")
    }
}

pub fn extract_thumb_handle(uri: &tauri::http::Uri) -> Option<&str> {
    if uri.query().is_some() {
        return None;
    }
    let path = uri.path();
    if path.contains("..") || path.contains('\\') {
        return None;
    }
    let scheme = uri.scheme_str()?;
    let host = uri.host()?;
    let allowed_origin = (scheme == "http" && host == "mypikpak-thumb.localhost")
        || (scheme == "mypikpak-thumb" && host == "localhost");
    if !allowed_origin {
        return None;
    }
    let trimmed = path.strip_prefix('/')?;
    if trimmed.contains('/') {
        return None;
    }
    is_valid_media_handle(trimmed).then_some(trimmed)
}

pub fn sniff_thumbnail_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(b"BM") {
        "image/bmp"
    } else {
        "application/octet-stream"
    }
}
