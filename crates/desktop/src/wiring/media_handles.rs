use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use mypikpak_domain::playback::SessionKey;

pub const MEDIA_HANDLE_MAX_ITEMS: usize = 512;
pub const MEDIA_HANDLE_MAX_BYTES: usize = 256 * 1024 * 1024;
/// COL-3g-R1: work-cover handles get their own budget inside the registry:
/// per workspace window at most this many handles and this many bytes.
pub const WORK_COVER_MAX_HANDLES: usize = 4;
pub const WORK_COVER_MAX_BYTES: usize = 64 * 1024 * 1024;

/// What a registered handle belongs to. Inserting or evicting a `WorkCover`
/// handle must never touch a `Session` (viewer) handle (COL-3g-R1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaHandleKind {
    Session,
    WorkCover,
}

#[derive(Clone)]
struct HandleEntry {
    handle: String,
    window_label: String,
    session_key: Option<SessionKey>,
    kind: MediaHandleKind,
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
            session_key: Some(session_key),
            kind: MediaHandleKind::Session,
            bytes: arc_bytes,
            mime,
        });
        Some(handle)
    }

    /// COL-3g-R1: register a work-cover handle under its own budget: at most
    /// `WORK_COVER_MAX_HANDLES` handles / `WORK_COVER_MAX_BYTES` bytes per
    /// window. A new cover evicts only the OLDEST cover handle; viewer and
    /// other session handles are never evicted by a cover insert — if only
    /// session bytes remain over the global budget, the cover is refused.
    pub fn insert_work_cover(
        &self,
        window_label: &str,
        bytes: Vec<u8>,
        mime: String,
    ) -> Option<String> {
        if bytes.is_empty() || bytes.len() > WORK_COVER_MAX_BYTES {
            return None;
        }
        let handle = crate::platform::token::confirmation_token()?;
        let arc_bytes: Arc<[u8]> = Arc::from(bytes);
        let byte_len = arc_bytes.len();
        let mut inner = self.inner.lock().unwrap();
        let is_window_cover = |entry: &HandleEntry| {
            entry.kind == MediaHandleKind::WorkCover && entry.window_label == window_label
        };
        loop {
            let count = inner.entries.iter().filter(|e| is_window_cover(e)).count();
            let used: usize = inner
                .entries
                .iter()
                .filter(|e| is_window_cover(e))
                .map(|e| e.bytes.len())
                .sum();
            if count < WORK_COVER_MAX_HANDLES
                && used.saturating_add(byte_len) <= WORK_COVER_MAX_BYTES
            {
                break;
            }
            let Some(pos) = inner.entries.iter().position(is_window_cover) else {
                break;
            };
            if let Some(evicted) = inner.entries.remove(pos) {
                inner.total_bytes = inner.total_bytes.saturating_sub(evicted.bytes.len());
            }
        }
        while inner.entries.len() >= MEDIA_HANDLE_MAX_ITEMS
            || inner.total_bytes.saturating_add(byte_len) > MEDIA_HANDLE_MAX_BYTES
        {
            let pos = inner
                .entries
                .iter()
                .position(|e| e.kind == MediaHandleKind::WorkCover)?;
            if let Some(evicted) = inner.entries.remove(pos) {
                inner.total_bytes = inner.total_bytes.saturating_sub(evicted.bytes.len());
            }
        }
        inner.total_bytes = inner.total_bytes.saturating_add(byte_len);
        inner.entries.push_back(HandleEntry {
            handle: handle.clone(),
            window_label: window_label.to_owned(),
            session_key: None,
            kind: MediaHandleKind::WorkCover,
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
            // COL-3g-R1: cover handles carry no session key and are never
            // released through this path.
            let belongs_to_session = entry
                .session_key
                .as_ref()
                .is_some_and(|existing| existing.playback_id == key.playback_id)
                && entry.window_label == key.window_label.0;
            if !belongs_to_session {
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

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::playback::{PlaybackId, WindowLabel};

    #[test]
    fn col3g_r1_cover_handles_evict_only_cover_handles() {
        let registry = MediaHandleRegistry::default();
        let viewer_key = SessionKey {
            playback_id: PlaybackId("p-1".to_owned()),
            window_label: WindowLabel("viewer-1".to_owned()),
            generation: 1,
        };
        let viewer = registry
            .insert(
                "viewer-1",
                viewer_key.clone(),
                vec![7u8; 1024],
                "video/mp4".to_owned(),
            )
            .unwrap();
        let mut covers = Vec::new();
        for _ in 0..5 {
            covers.push(
                registry
                    .insert_work_cover(
                        "workspace",
                        vec![9u8; 20 * 1024 * 1024],
                        "image/png".to_owned(),
                    )
                    .expect("a 20 MiB cover fits its own budget"),
            );
        }

        assert!(
            registry.get_for_window(&viewer, "viewer-1").is_some(),
            "a cover insert must never evict a viewer/session handle"
        );
        assert!(
            registry.get_for_window(&covers[0], "workspace").is_none(),
            "the oldest cover is the one evicted"
        );
        assert!(
            registry.get_for_window(&covers[4], "workspace").is_some(),
            "the newest cover survives"
        );
        let inner = registry.inner.lock().unwrap();
        let live_covers: Vec<&HandleEntry> = inner
            .entries
            .iter()
            .filter(|entry| entry.kind == MediaHandleKind::WorkCover)
            .collect();
        assert!(
            live_covers.len() <= WORK_COVER_MAX_HANDLES,
            "at most {WORK_COVER_MAX_HANDLES} cover handles ({} live)",
            live_covers.len()
        );
        let cover_bytes: usize = live_covers.iter().map(|entry| entry.bytes.len()).sum();
        assert!(
            cover_bytes <= WORK_COVER_MAX_BYTES,
            "cover bytes {cover_bytes} exceed the {WORK_COVER_MAX_BYTES} budget"
        );
        // Release the registry lock before calling back into the registry.
        drop(inner);
        assert!(
            registry.get_for_window(&covers[1], "workspace").is_none(),
            "covers evict oldest-first"
        );
        assert!(registry.get_for_window(&covers[2], "workspace").is_some());
        // Session release never drops a cover handle, and vice versa the cover
        // budget never reaches into session entries.
        registry.remove_session(&viewer_key);
        assert!(registry.get_for_window(&viewer, "viewer-1").is_none());
        let before = registry.len();
        registry
            .insert_work_cover("workspace", vec![1u8; 1024], "image/png".to_owned())
            .unwrap();
        assert_eq!(registry.len(), before + 1);
    }

    #[test]
    fn col3g_r1_oversized_cover_is_refused() {
        let registry = MediaHandleRegistry::default();
        assert!(
            registry
                .insert_work_cover(
                    "workspace",
                    vec![0u8; WORK_COVER_MAX_BYTES + 1],
                    "image/png".to_owned(),
                )
                .is_none()
        );
    }
}
