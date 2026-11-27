use std::{collections::VecDeque, sync::Mutex};

use mypikpak_core::thumbnails::{ThumbnailCancelToken, normalize_modified_at};
use mypikpak_domain::{drive::EntryId, session::AccountScope};

use super::media_handles::is_valid_media_handle;

pub const THUMB_HANDLE_MAX_ITEMS: usize = 4_096;

#[derive(Clone)]
pub struct ThumbHandleTarget {
    pub handle: String,
    pub window_label: String,
    pub session_id: String,
    pub account: AccountScope,
    pub entry_id: EntryId,
    pub modified_at: Option<String>,
    pub cancel_token: ThumbnailCancelToken,
}

#[derive(Default)]
pub struct ThumbnailHandleRegistry {
    entries: Mutex<VecDeque<ThumbHandleTarget>>,
}

impl ThumbnailHandleRegistry {
    /// Registers a handle for (window, session, entry, normalised modified time).
    /// R59-F C2: while a matching registration is alive the SAME handle is
    /// returned, so the thumbnail URL is stable and WebView2's HTTP cache (the
    /// protocol answers with a long max-age) can reuse the decoded image.
    pub fn insert(
        &self,
        window_label: &str,
        session_id: &str,
        account: AccountScope,
        entry_id: EntryId,
        modified_at: Option<String>,
        cancel_token: ThumbnailCancelToken,
    ) -> Option<String> {
        let modified_at = normalize_modified_at(modified_at.as_deref());
        let mut entries = self.entries.lock().unwrap();
        if let Some(pos) = entries.iter().position(|entry| {
            entry.window_label == window_label
                && entry.session_id == session_id
                && entry.entry_id == entry_id
                && entry.modified_at == modified_at
        }) {
            let entry = entries.remove(pos).expect("position from iter");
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
            cancel_token,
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
        self.entries
            .lock()
            .unwrap()
            .iter()
            .find(|entry| entry.handle == handle && entry.window_label == requester_window)
            .cloned()
    }

    pub fn cancel_entries(&self, window_label: &str, entry_ids: &[EntryId]) {
        let mut entries = self.entries.lock().unwrap();
        let mut kept = VecDeque::with_capacity(entries.len());
        while let Some(entry) = entries.pop_front() {
            if entry.window_label == window_label
                && entry_ids.iter().any(|id| id == &entry.entry_id)
            {
                entry.cancel_token.cancel();
            } else {
                kept.push_back(entry);
            }
        }
        *entries = kept;
    }

    pub fn remove_window(&self, window_label: &str) {
        let mut entries = self.entries.lock().unwrap();
        let mut kept = VecDeque::with_capacity(entries.len());
        while let Some(entry) = entries.pop_front() {
            if entry.window_label == window_label {
                entry.cancel_token.cancel();
            } else {
                kept.push_back(entry);
            }
        }
        *entries = kept;
    }

    pub fn clear_all(&self) {
        let mut entries = self.entries.lock().unwrap();
        while let Some(entry) = entries.pop_front() {
            entry.cancel_token.cancel();
        }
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
