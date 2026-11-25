use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use mypikpak_domain::playback::SessionKey;

pub const MEDIA_HANDLE_MAX_ITEMS: usize = 512;
pub const MEDIA_HANDLE_MAX_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone)]
struct HandleEntry {
    handle: String,
    window_label: String,
    session_key: SessionKey,
    bytes: Arc<[u8]>,
    mime: String,
}

#[derive(Default)]
struct RegistryInner {
    entries: VecDeque<HandleEntry>,
    total_bytes: usize,
}

#[derive(Default)]
pub struct MediaHandleRegistry {
    inner: Mutex<RegistryInner>,
}

impl MediaHandleRegistry {
    pub fn insert(
        &self,
        window_label: &str,
        session_key: SessionKey,
        bytes: Vec<u8>,
        mime: String,
    ) -> Option<String> {
        if bytes.is_empty() || bytes.len() > MEDIA_HANDLE_MAX_BYTES {
            return None;
        }
        let handle = crate::platform::token::confirmation_token()?;
        let arc_bytes: Arc<[u8]> = Arc::from(bytes);
        let byte_len = arc_bytes.len();
        let mut inner = self.inner.lock().unwrap();
        while inner.entries.len() >= MEDIA_HANDLE_MAX_ITEMS
            || inner.total_bytes.saturating_add(byte_len) > MEDIA_HANDLE_MAX_BYTES
        {
            let Some(evicted) = inner.entries.pop_front() else {
                break;
            };
            inner.total_bytes = inner.total_bytes.saturating_sub(evicted.bytes.len());
        }
        inner.total_bytes = inner.total_bytes.saturating_add(byte_len);
        inner.entries.push_back(HandleEntry {
            handle: handle.clone(),
            window_label: window_label.to_owned(),
            session_key,
            bytes: arc_bytes,
            mime,
        });
        Some(handle)
    }

    pub fn get_for_window(
        &self,
        handle: &str,
        requester_window: &str,
    ) -> Option<(Arc<[u8]>, String)> {
        if !is_valid_media_handle(handle) {
            return None;
        }
        let inner = self.inner.lock().unwrap();
        inner
            .entries
            .iter()
            .find(|entry| entry.handle == handle && entry.window_label == requester_window)
            .map(|entry| (Arc::clone(&entry.bytes), entry.mime.clone()))
    }

    pub fn remove_handle(&self, handle: &str) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(pos) = inner
            .entries
            .iter()
            .position(|entry| entry.handle == handle)
            && let Some(removed) = inner.entries.remove(pos)
        {
            inner.total_bytes = inner.total_bytes.saturating_sub(removed.bytes.len());
        }
    }

    pub fn release_by_url(&self, url: &str, requester_window: &str) -> bool {
        let Ok(uri) = url.parse::<tauri::http::Uri>() else {
            return false;
        };
        let Some(handle) = extract_media_handle(&uri) else {
            return false;
        };
        let mut inner = self.inner.lock().unwrap();
        let Some(pos) = inner
            .entries
            .iter()
            .position(|entry| entry.handle == handle && entry.window_label == requester_window)
        else {
            return false;
        };
        if let Some(removed) = inner.entries.remove(pos) {
            inner.total_bytes = inner.total_bytes.saturating_sub(removed.bytes.len());
            true
        } else {
            false
        }
    }

    pub fn remove_window(&self, window_label: &str) {
        let mut inner = self.inner.lock().unwrap();
        let mut kept = VecDeque::with_capacity(inner.entries.len());
        let mut total = 0usize;
        while let Some(entry) = inner.entries.pop_front() {
            if entry.window_label != window_label {
                total = total.saturating_add(entry.bytes.len());
                kept.push_back(entry);
            }
        }
        inner.entries = kept;
        inner.total_bytes = total;
    }

    pub fn remove_windows(&self, window_labels: &[String]) {
        if window_labels.is_empty() {
            return;
        }
        let mut inner = self.inner.lock().unwrap();
        let mut kept = VecDeque::with_capacity(inner.entries.len());
        let mut total = 0usize;
        while let Some(entry) = inner.entries.pop_front() {
            if !window_labels.contains(&entry.window_label) {
                total = total.saturating_add(entry.bytes.len());
                kept.push_back(entry);
            }
        }
        inner.entries = kept;
        inner.total_bytes = total;
    }

    pub fn remove_session(&self, key: &SessionKey) {
        let mut inner = self.inner.lock().unwrap();
        let mut kept = VecDeque::with_capacity(inner.entries.len());
        let mut total = 0usize;
        while let Some(entry) = inner.entries.pop_front() {
            if entry.session_key.playback_id != key.playback_id
                || entry.window_label != key.window_label.0
            {
                total = total.saturating_add(entry.bytes.len());
                kept.push_back(entry);
            }
        }
        inner.entries = kept;
        inner.total_bytes = total;
    }

    pub fn clear_all(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.entries.clear();
        inner.total_bytes = 0;
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn total_bytes(&self) -> usize {
        self.inner.lock().unwrap().total_bytes
    }
}

pub fn media_handle_url(handle: &str) -> String {
    #[cfg(windows)]
    {
        format!("http://mypikpak-media.localhost/{handle}")
    }
    #[cfg(not(windows))]
    {
        format!("mypikpak-media://localhost/{handle}")
    }
}

pub fn is_valid_media_handle(handle: &str) -> bool {
    handle.len() == 64
        && handle
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn extract_media_handle(uri: &tauri::http::Uri) -> Option<&str> {
    if uri.query().is_some() {
        return None;
    }
    let path = uri.path();
    if path.contains("..") || path.contains('\\') {
        return None;
    }
    let scheme = uri.scheme_str()?;
    let host = uri.host()?;
    let allowed_origin = (scheme == "http" && host == "mypikpak-media.localhost")
        || (scheme == "mypikpak-media" && host == "localhost");
    if !allowed_origin {
        return None;
    }
    let trimmed = path.strip_prefix('/')?;
    if trimmed.contains('/') {
        return None;
    }
    is_valid_media_handle(trimmed).then_some(trimmed)
}
