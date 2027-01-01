//! One world behind every port: it writes down what it is asked for, and can
//! hold, refuse or lose a step that a test names.

use super::super::super::{
    Heard, HeardLine, LanguageCode, PartId, PartPlace, PartState, PartStatus, Piece, RunKey,
    RunState, StoredRun, TranslateBlock, ports::*,
};
use crate::{
    playback::{PinFuture, PlaybackClock},
    shared::sync::lock,
};
use mypikpak_domain::{drive::EntryId, error::DomainError};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};
use tokio::sync::watch;

/// One line stands at every step of the film.
pub const LINE_EVERY_MS: u64 = 10_000;

pub struct World {
    pub events: watch::Sender<Vec<String>>,
    pub parts: watch::Sender<Vec<PartStatus>>,
    held: watch::Sender<Option<String>>,
    pub refused: Mutex<Option<(String, DomainError)>>,
    pub stored: Mutex<HashMap<RunKey, StoredRun>>,
    pub notices: Mutex<Vec<(RunNotice, String)>>,
    /// By the request id of the run.
    pub files: Mutex<HashMap<String, EntryId>>,
    pub taken: Mutex<Vec<String>>,
    pub silent: AtomicBool,
    /// The language of everything before this place is English, not Japanese.
    pub english_until: AtomicU64,
    /// The language each listening asked for.
    pub asked: Mutex<Vec<Option<String>>>,
    /// Optional per-round votes returned when no language is asked; otherwise
    /// defaults to `[(found, 1.0)]` (empty when silent).
    pub votes_queue: Mutex<VecDeque<Vec<(LanguageCode, f32)>>>,
    /// Each line is spoken for 6 s, not for 2 s.
    pub talkative: AtomicBool,
    pub engines_fit: AtomicBool,
    /// The file arrives, its answer does not.
    pub answer_lost: AtomicBool,
    pub battery: Mutex<Option<u8>>,
    pub length_calls: AtomicUsize,
    pub length_ms: Mutex<Result<u64, DomainError>>,
}

impl World {
    pub fn new() -> Self {
        Self {
            events: watch::Sender::new(Vec::new()),
            parts: watch::Sender::new(vec![part(PartState::Ready(PartPlace::Own))]),
            held: watch::Sender::new(None),
            refused: Mutex::default(),
            stored: Mutex::default(),
            notices: Mutex::default(),
            files: Mutex::default(),
            taken: Mutex::default(),
            silent: AtomicBool::new(false),
            english_until: AtomicU64::new(0),
            asked: Mutex::default(),
            votes_queue: Mutex::default(),
            talkative: AtomicBool::new(false),
            engines_fit: AtomicBool::new(true),
            answer_lost: AtomicBool::new(false),
            battery: Mutex::default(),
            length_calls: AtomicUsize::new(0),
            length_ms: Mutex::new(Ok(super::FILM_MS)),
        }
    }

    pub fn hold(&self, event: &str) {
        self.held.send_replace(Some(event.to_owned()));
    }

    pub fn let_go(&self) {
        self.held.send_replace(None);
    }

    /// The events that begin with one of `steps`.
    pub fn log(&self, steps: &[&str]) -> Vec<String> {
        self.events
            .borrow()
            .iter()
            .filter(|event| steps.iter().any(|step| event.starts_with(step)))
            .cloned()
            .collect()
    }

    pub fn only_run(&self) -> StoredRun {
        let stored = lock(&self.stored);
        assert_eq!(stored.len(), 1);
        stored.values().next().unwrap().clone()
    }

    fn note(&self, event: String) {
        self.events.send_modify(|events| events.push(event));
    }

    async fn pass(&self, event: String) -> Result<(), DomainError> {
        self.note(event.clone());
        let mut held = self.held.subscribe();
        let _ = held
            .wait_for(|held| held.as_deref() != Some(event.as_str()))
            .await;
        match &*lock(&self.refused) {
            Some((refused, error)) if *refused == event => Err(*error),
            _ => Ok(()),
        }
    }
}

pub fn part(state: PartState) -> PartStatus {
    PartStatus {
        id: PartId::HyMt3,
        state,
    }
}

impl SoundSource for World {
    fn length_ms<'a>(
        &'a self,
        _: &'a str,
        entry: &'a EntryId,
        _: Option<&'a str>,
    ) -> PinFuture<'a, Result<u64, DomainError>> {
        Box::pin(async move {
            self.length_calls.fetch_add(1, Ordering::SeqCst);
            self.pass(format!("length {}", entry.0)).await?;
            *lock(&self.length_ms)
        })
    }

    fn piece<'a>(
        &'a self,
        _: &'a str,
        entry: &'a EntryId,
        _: Option<&'a str>,
        piece: Piece,
    ) -> PinFuture<'a, Result<SoundFile, DomainError>> {
        Box::pin(async move {
            self.pass(format!("sound {} {}", entry.0, piece.start_ms))
                .await?;
            Ok(SoundFile {
                piece,
                path: "sound.wav".into(),
            })
        })
    }

    fn clear(&self) -> PinFuture<'_, ()> {
        Box::pin(async { self.note("clear".into()) })
    }
}

impl SpeechEngine for World {
    fn find_language<'a>(
        &'a self,
        sound: &'a SoundFile,
    ) -> PinFuture<'a, Result<Vec<(LanguageCode, f32)>, DomainError>> {
        Box::pin(async move {
            self.pass(format!("find_language {}", sound.piece.start_ms))
                .await?;
            if let Some(queued) = lock(&self.votes_queue).pop_front() {
                return Ok(queued);
            }
            if self.silent.load(Ordering::Relaxed) {
                return Ok(Vec::new());
            }
            let found = if sound.piece.start_ms < self.english_until.load(Ordering::Relaxed) {
                "en"
            } else {
                "ja"
            };
            Ok(vec![(LanguageCode::parse(found).unwrap(), 1.0)])
        })
    }

    fn listen<'a>(
        &'a self,
        sound: &'a SoundFile,
        language: Option<&'a LanguageCode>,
        _: &'a [Piece],
    ) -> PinFuture<'a, Result<Heard, DomainError>> {
        Box::pin(async move {
            self.pass(format!("listen {}", sound.piece.start_ms))
                .await?;
            lock(&self.asked).push(language.map(|code| code.as_str().to_owned()));
            let found = if sound.piece.start_ms < self.english_until.load(Ordering::Relaxed) {
                "en"
            } else {
                "ja"
            };
            let is_silent = self.silent.load(Ordering::Relaxed);
            let speaks_ms = if self.talkative.load(Ordering::Relaxed) {
                6_000
            } else {
                2_000
            };
            let lines: Vec<HeardLine> = (0..)
                .map(|index| index * LINE_EVERY_MS)
                .skip_while(|at| *at < sound.piece.start_ms)
                .take_while(|at| !is_silent && *at < sound.piece.end_ms())
                .map(|at| HeardLine {
                    start_ms: at,
                    end_ms: at + speaks_ms,
                    text: format!("SENTINEL heard {at}"),
                    confidence: -0.1,
                    signs: Vec::new(),
                })
                .collect();
            let voices = lines
                .iter()
                .map(|line| {
                    let end = line.end_ms.min(sound.piece.end_ms());
                    Piece::between(line.start_ms, end)
                })
                .collect();
            let detected = LanguageCode::parse(found).unwrap();
            Ok(Heard {
                language: language.cloned().unwrap_or(detected),
                lines,
                voices,
            })
        })
    }
}

impl TranslateEngine for World {
    fn translate<'a>(
        &'a self,
        block: &'a TranslateBlock,
    ) -> PinFuture<'a, Result<String, DomainError>> {
        Box::pin(async move {
            let first = block.lines[0].trim_start_matches("SENTINEL heard ");
            self.pass(format!("translate {first}")).await?;
            Ok(block
                .lines
                .iter()
                .enumerate()
                .map(|(index, line)| format!("[{}] SENTINEL said {line}\n", index + 1))
                .collect())
        })
    }

    fn release(&self) -> PinFuture<'_, ()> {
        Box::pin(async { self.note("release".into()) })
    }
}

impl PartStore for World {
    fn watch(&self) -> watch::Receiver<Vec<PartStatus>> {
        self.parts.subscribe()
    }

    fn detect(&self) -> PinFuture<'_, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn space<'a>(&'a self, _: Option<&'a str>) -> PinFuture<'a, Result<PartSpace, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn download<'a>(&'a self, _: Option<&'a str>) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async {
            self.pass("download".into()).await?;
            self.parts
                .send_replace(vec![part(PartState::Ready(PartPlace::Own))]);
            Ok(())
        })
    }

    fn use_picked<'a>(&'a self, _: PartId, _: &'a str) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn delete_downloaded(&self) -> PinFuture<'_, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

impl RunStore for World {
    fn load_run(&self, key: &RunKey) -> Result<Option<StoredRun>, DomainError> {
        Ok(lock(&self.stored).get(key).cloned())
    }

    fn load_runs_of_entry(
        &self,
        account: &str,
        entry: &EntryId,
    ) -> Result<Vec<StoredRun>, DomainError> {
        Ok(lock(&self.stored)
            .values()
            .filter(|run| run.key.account == account && run.key.entry == *entry)
            .cloned()
            .collect())
    }

    fn save_run(&self, run: &StoredRun) -> Result<(), DomainError> {
        lock(&self.stored).insert(run.key.clone(), run.clone());
        self.note(format!("save {}", run.lines.len()));
        Ok(())
    }

    fn list_open_uploads(&self, account: &str) -> Result<Vec<StoredRun>, DomainError> {
        Ok(lock(&self.stored)
            .values()
            .filter(|run| {
                run.key.account == account
                    && matches!(run.state, RunState::Uploading | RunState::UploadFailed)
            })
            .cloned()
            .collect())
    }

    fn delete_runs_before(&self, updated_at_ms: i64) -> Result<(), DomainError> {
        lock(&self.stored).retain(|_, run| run.updated_at_ms >= updated_at_ms);
        Ok(())
    }
}

/// The user has chosen another subtitle: nothing can be shown.
impl SubtitleView for World {
    fn show<'a>(
        &'a self,
        _: &'a RunKey,
        srt_text: &'a str,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async move {
            self.note(format!("show {}", srt_text.matches("-->").count()));
            Err(DomainError::SubtitleUnavailable)
        })
    }
}

impl Computer for World {
    fn engines_fit_together(&self) -> bool {
        self.engines_fit.load(Ordering::Relaxed)
    }

    fn battery_percent(&self) -> Option<u8> {
        *lock(&self.battery)
    }
}

impl RunListener for World {
    fn notice(&self, notice: RunNotice, run_id: &str, _: &str) {
        lock(&self.notices).push((notice, run_id.to_owned()));
        self.note(format!("notice {notice:?}"));
    }
}

impl PlaybackClock for World {
    fn now_ms(&self) -> i64 {
        1_800_000_000_000
    }
}

impl SubtitleUpload for World {
    fn taken_names<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a EntryId>,
        names: &'a [String],
    ) -> PinFuture<'a, Result<Vec<String>, DomainError>> {
        Box::pin(async move {
            self.pass("names".into()).await?;
            let taken = lock(&self.taken);
            Ok(names
                .iter()
                .filter(|name| taken.contains(name))
                .cloned()
                .collect())
        })
    }

    fn put<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a EntryId>,
        name: &'a str,
        _: Vec<u8>,
        request_id: &'a str,
    ) -> PinFuture<'a, Result<EntryId, DomainError>> {
        Box::pin(async move {
            self.pass(format!("put {name}")).await?;
            let file = EntryId(format!("file of {request_id}"));
            lock(&self.files).insert(request_id.to_owned(), file.clone());
            lock(&self.taken).push(name.to_owned());
            if self.answer_lost.load(Ordering::Relaxed) {
                return Err(DomainError::NetworkFailed);
            }
            Ok(file)
        })
    }

    fn outcome<'a>(
        &'a self,
        _: &'a str,
        request_id: &'a str,
    ) -> PinFuture<'a, Result<Option<EntryId>, DomainError>> {
        Box::pin(async move {
            self.pass("outcome".into()).await?;
            Ok(lock(&self.files).get(request_id).cloned())
        })
    }
}
