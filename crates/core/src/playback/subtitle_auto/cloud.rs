use std::collections::VecDeque;

use mypikpak_domain::playback::{SessionKey, SubtitleFormat};

use super::SubtitleCandidate;
use crate::playback::{PlaybackService, TEXT_MAX_BYTES, session::SessionRecord};

use super::super::{ports::TextBytes, tracks::decode_subtitle_text};

pub const AUTO_SUBTITLE_CACHE_ENTRIES: usize = 16;
pub const AUTO_SUBTITLE_CACHE_BYTES: usize = 8 * 1024 * 1024;

pub fn decode_auto_subtitle(value: TextBytes, file_name: &str) -> Option<(SubtitleFormat, String)> {
    if value.truncated || value.bytes.is_empty() || value.bytes.len() > super::super::TEXT_MAX_BYTES
    {
        return None;
    }
    let format = match file_name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "srt" => SubtitleFormat::Srt,
        "vtt" => SubtitleFormat::Vtt,
        _ => return None,
    };
    Some((format, decode_subtitle_text(&value.bytes)?))
}

#[derive(Default)]
pub struct SubtitleTextCache {
    entries: VecDeque<(String, String)>,
    bytes: usize,
}

impl SubtitleTextCache {
    pub fn get(&mut self, key: &str) -> Option<&str> {
        let index = self.entries.iter().position(|(entry, _)| entry == key)?;
        let value = self.entries.remove(index)?;
        self.entries.push_back(value);
        self.entries.back().map(|(_, text)| text.as_str())
    }

    pub fn insert(&mut self, key: String, text: String) {
        if text.len() > AUTO_SUBTITLE_CACHE_BYTES {
            return;
        }
        if let Some(index) = self.entries.iter().position(|(entry, _)| entry == &key)
            && let Some((_, old)) = self.entries.remove(index)
        {
            self.bytes = self.bytes.saturating_sub(old.len());
        }
        while self.entries.len() >= AUTO_SUBTITLE_CACHE_ENTRIES
            || self.bytes + text.len() > AUTO_SUBTITLE_CACHE_BYTES
        {
            if let Some((_, old)) = self.entries.pop_front() {
                self.bytes = self.bytes.saturating_sub(old.len());
            } else {
                break;
            }
        }
        self.bytes += text.len();
        self.entries.push_back((key, text));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

pub(super) const SUBTITLE_OVERSIZE_NOTICE: &str = "字幕文件超过 2 MB";

pub(super) enum CloudFetchError {
    Truncated,
    Unavailable,
}

impl PlaybackService {
    pub(super) async fn note_truncated_cloud(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        candidate: &str,
    ) {
        let _command = record.command_lock.lock().await;
        if record.holds(key) {
            record.set_subtitle_candidate_notice(
                candidate.to_owned(),
                SUBTITLE_OVERSIZE_NOTICE.into(),
            );
            self.send_candidates_changed(record, key);
        }
    }

    /// Fetches one cloud subtitle at most once per session (§10.9); the
    /// decoded text is reused from the LRU cache on a second request.
    pub(super) async fn fetch_cloud_subtitle(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        candidate: &SubtitleCandidate,
    ) -> Result<(SubtitleFormat, String), CloudFetchError> {
        let _fetch = record.subtitle_fetch_lock.lock().await;
        if !record.holds(key) || self.still_owned(record).is_err() {
            return Err(CloudFetchError::Unavailable);
        }
        let format = candidate
            .label
            .rsplit_once('.')
            .and_then(|(_, ext)| SubtitleFormat::from_extension(ext))
            .ok_or(CloudFetchError::Unavailable)?;
        if let Some(text) = record
            .subtitle_text_cache
            .lock()
            .unwrap()
            .get(&candidate.key)
            .map(str::to_owned)
        {
            return Ok((format, text));
        }
        {
            let mut fetched = record.subtitle_text_fetched.lock().unwrap();
            if !fetched.insert(candidate.key.clone()) {
                return Err(CloudFetchError::Unavailable);
            }
        }
        let Some(content) = &self.media_content else {
            return Err(CloudFetchError::Unavailable);
        };
        let id = mypikpak_domain::drive::EntryId(candidate.key.clone());
        let bytes = content
            .text(&record.account, &id)
            .await
            .map_err(|_| CloudFetchError::Unavailable)?;
        if !record.holds(key) || self.still_owned(record).is_err() {
            return Err(CloudFetchError::Unavailable);
        }
        if bytes.truncated || bytes.bytes.len() > TEXT_MAX_BYTES {
            return Err(CloudFetchError::Truncated);
        }
        let (format, text) =
            decode_auto_subtitle(bytes, &candidate.label).ok_or(CloudFetchError::Unavailable)?;
        record
            .subtitle_text_cache
            .lock()
            .unwrap()
            .insert(candidate.key.clone(), text.clone());
        Ok((format, text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vwr_b19_text_cap_and_gb18030() {
        let text = "字幕内容";
        let (encoded, _, _) = encoding_rs::GB18030.encode(text);
        let decoded = decode_auto_subtitle(
            TextBytes {
                bytes: encoded.into_owned(),
                truncated: false,
            },
            "a.srt",
        )
        .unwrap();
        assert_eq!(decoded.1, text);
        assert!(
            decode_auto_subtitle(
                TextBytes {
                    bytes: vec![b'x'; super::super::super::TEXT_MAX_BYTES + 1],
                    truncated: false
                },
                "a.srt"
            )
            .is_none()
        );
        assert!(
            decode_auto_subtitle(
                TextBytes {
                    bytes: b"ok".to_vec(),
                    truncated: true
                },
                "a.srt"
            )
            .is_none()
        );
    }
    #[test]
    fn vwr_b19_fetch_once_per_session() {
        let mut cache = SubtitleTextCache::default();
        cache.insert("a".into(), "one".into());
        assert_eq!(cache.get("a"), Some("one"));
        cache.insert("a".into(), "one".into());
        assert_eq!(cache.len(), 1);
        for index in 0..20 {
            cache.insert(format!("{index}"), "x".repeat(600_000));
        }
        assert!(cache.len() <= AUTO_SUBTITLE_CACHE_ENTRIES);
        assert!(cache.bytes() <= AUTO_SUBTITLE_CACHE_BYTES);
    }
}
