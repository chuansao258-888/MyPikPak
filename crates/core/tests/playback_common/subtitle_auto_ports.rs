//! Fake media content, local folder film source and remembered-choice store
//! for VWR-B19 runner tests.

use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use mypikpak_core::playback::{
    MediaBytes, MediaContent, PinFuture, PlaybackDiag, RememberedSubtitleChoice,
    SubtitleChoiceStore,
    ports::{LocalFilmSource, LocalFolderFilm, TextBytes},
};
use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, HistoryClearScope, MediaCategory, StreamGrant},
};

use super::Latch;

#[derive(Default)]
pub struct MediaRecorder {
    pub texts: Mutex<HashMap<String, TextBytes>>,
    pub text_calls: Mutex<Vec<String>>,
    pub text_gate: Mutex<Option<Arc<Latch>>>,
}

impl MediaRecorder {
    pub fn set_text(&self, entry: &str, bytes: &[u8]) {
        self.texts.lock().unwrap().insert(
            entry.to_owned(),
            TextBytes {
                bytes: bytes.to_vec(),
                truncated: false,
            },
        );
    }

    pub fn set_truncated(&self, entry: &str) {
        self.texts.lock().unwrap().insert(
            entry.to_owned(),
            TextBytes {
                bytes: b"partial".to_vec(),
                truncated: true,
            },
        );
    }

    pub fn text_calls(&self) -> Vec<String> {
        self.text_calls.lock().unwrap().clone()
    }
}

impl MediaContent for MediaRecorder {
    fn image<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        Box::pin(async {
            Ok(MediaBytes {
                bytes: Vec::new(),
                mime: "image/png".into(),
            })
        })
    }

    fn thumbnail<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        Box::pin(async {
            Ok(MediaBytes {
                bytes: Vec::new(),
                mime: "image/png".into(),
            })
        })
    }

    fn text<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<TextBytes, DomainError>> {
        self.text_calls.lock().unwrap().push(entry.0.clone());
        let found = self.texts.lock().unwrap().get(&entry.0).cloned();
        let gate = self.text_gate.lock().unwrap().take();
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.park().await;
            }
            found.ok_or(DomainError::SourceUnreadable)
        })
    }
}

#[derive(Default)]
pub struct LocalFilmRecorder {
    pub video: Mutex<Option<LocalFolderFilm>>,
    pub text: Mutex<Option<LocalFolderFilm>>,
    pub calls: AtomicUsize,
}

impl LocalFilmRecorder {
    pub fn cover(&self, items: Vec<mypikpak_domain::playback::MediaEntryRef>) {
        self.text.lock().unwrap().replace(LocalFolderFilm {
            complete: true,
            items,
        });
    }

    pub fn cover_video(&self, items: Vec<mypikpak_domain::playback::MediaEntryRef>) {
        self.video.lock().unwrap().replace(LocalFolderFilm {
            complete: true,
            items,
        });
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

impl LocalFilmSource for LocalFilmRecorder {
    fn folder_film(
        &self,
        _account: &str,
        _parent_id: Option<&EntryId>,
        category: MediaCategory,
    ) -> Option<LocalFolderFilm> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let slot = match category {
            MediaCategory::Text => &self.text,
            _ => &self.video,
        };
        slot.lock().unwrap().clone()
    }
}

#[derive(Default)]
pub struct ChoiceRecorder {
    pub choices: Mutex<HashMap<(String, String), RememberedSubtitleChoice>>,
    pub sets: AtomicUsize,
}

impl ChoiceRecorder {
    pub fn set_choice(&self, account: &str, entry: &str, kind: &str, key: &str) {
        self.choices.lock().unwrap().insert(
            (account.to_owned(), entry.to_owned()),
            RememberedSubtitleChoice {
                kind: kind.into(),
                key: key.into(),
            },
        );
    }

    pub fn set_calls(&self) -> usize {
        self.sets.load(Ordering::Relaxed)
    }
}

impl SubtitleChoiceStore for ChoiceRecorder {
    fn get(
        &self,
        account: &str,
        entry_id: &EntryId,
    ) -> Result<Option<RememberedSubtitleChoice>, DomainError> {
        Ok(self
            .choices
            .lock()
            .unwrap()
            .get(&(account.to_owned(), entry_id.0.clone()))
            .cloned())
    }

    fn set(
        &self,
        account: &str,
        entry_id: &EntryId,
        choice: &RememberedSubtitleChoice,
    ) -> Result<(), DomainError> {
        self.sets.fetch_add(1, Ordering::Relaxed);
        self.choices
            .lock()
            .unwrap()
            .insert((account.to_owned(), entry_id.0.clone()), choice.clone());
        Ok(())
    }

    fn clear(&self, account: &str, scope: &HistoryClearScope) -> Result<(), DomainError> {
        let mut choices = self.choices.lock().unwrap();
        match scope {
            HistoryClearScope::All => choices.retain(|(owner, _), _| owner != account),
            HistoryClearScope::Entry(entry) => {
                choices.remove(&(account.to_owned(), entry.0.clone()));
            }
        }
        Ok(())
    }
}

/// Grants are never used by the subtitle paths; this keeps the port complete.
pub fn grant() -> StreamGrant {
    StreamGrant::new("synthetic-auto".into())
}

#[derive(Default)]
pub struct TestDiag {
    pub marks: Mutex<Vec<&'static str>>,
}

impl PlaybackDiag for TestDiag {
    fn switch_resolve_done(&self, _window: &str, _source: &'static str) {}
    fn switch_started(&self, _window: &str) {}
    fn switch_committed(&self, _window: &str) {}
    fn switch_old_released(&self, _window: &str) {}
    fn subtitle_auto_done(&self, _key: &mypikpak_domain::playback::SessionKey) {
        self.marks.lock().unwrap().push("subtitle_auto_done");
    }
}

#[allow(dead_code)]
pub fn arc<T: 'static>(value: T) -> Arc<T> {
    Arc::new(value)
}
