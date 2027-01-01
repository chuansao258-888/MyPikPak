//! Stand-in set for tests and the fake provider: no program, no download, no
//! network, every part missing. Names no fake-provider type, so a release may
//! hold it.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use mypikpak_core::{
    playback::{
        PinFuture, PlaybackClock,
        subtitle_ai::{
            Heard, LanguageCode, PARTS, PartId, PartState, PartStatus, Piece, RunKey, RunState,
            StoredRun, TranslateBlock,
            ports::{
                Computer, PartSpace, PartStore, RunStore, SoundFile, SoundSource, SpeechEngine,
                SubtitleUpload, TranslateEngine,
            },
        },
    },
    session::SessionService,
    sync::lock,
    tasks::TaskRegistry,
};
use mypikpak_domain::{drive::EntryId, error::DomainError};
use tokio::sync::watch;

use super::{SubtitleAiRuntime, listener::WorkspaceRunListener, view::PlayerSubtitleView};
use crate::wiring::playback::WorkspaceFeedbackHub;
use mypikpak_core::playback::subtitle_ai::{SubtitleAiDeps, SubtitleAiService};

/// Empty grant table used when the Windows dialog grants are not compiled.
#[cfg(not(windows))]
#[derive(Default)]
// reuse-ignore: non-Windows stand-in of wiring::subtitle_ai::grants::Grants
pub struct Grants {
    _keep: Mutex<()>,
}

struct MissingParts {
    state: watch::Sender<Vec<PartStatus>>,
}

impl MissingParts {
    fn new() -> Self {
        let items = PARTS
            .iter()
            .map(|part| PartStatus {
                id: part.id,
                state: PartState::Missing,
            })
            .collect();
        let (state, _) = watch::channel(items);
        Self { state }
    }
}

impl PartStore for MissingParts {
    // reuse-ignore: PartStore port method
    fn watch(&self) -> watch::Receiver<Vec<PartStatus>> {
        self.state.subscribe()
    }

    // reuse-ignore: PartStore port method
    fn detect(&self) -> PinFuture<'_, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    // reuse-ignore: PartStore port method
    fn space<'a>(
        &'a self,
        _folder: Option<&'a str>,
    ) -> PinFuture<'a, Result<PartSpace, DomainError>> {
        Box::pin(async {
            Ok(PartSpace {
                free_bytes: 0,
                needed_bytes: 0,
            })
        })
    }

    // reuse-ignore: PartStore port method
    fn download<'a>(&'a self, _folder: Option<&'a str>) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    // reuse-ignore: PartStore port method
    fn use_picked<'a>(
        &'a self,
        _part: PartId,
        _file: &'a str,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    // reuse-ignore: PartStore port method
    fn delete_downloaded(&self) -> PinFuture<'_, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

struct MemoryRuns {
    rows: Mutex<HashMap<RunKey, StoredRun>>,
}

impl MemoryRuns {
    fn new() -> Self {
        Self {
            rows: Mutex::new(HashMap::new()),
        }
    }
}

impl RunStore for MemoryRuns {
    // reuse-ignore: RunStore port method
    fn load_run(&self, key: &RunKey) -> Result<Option<StoredRun>, DomainError> {
        Ok(lock(&self.rows).get(key).cloned())
    }

    // reuse-ignore: RunStore port method
    fn load_runs_of_entry(
        &self,
        account: &str,
        entry: &EntryId,
    ) -> Result<Vec<StoredRun>, DomainError> {
        Ok(lock(&self.rows)
            .values()
            .filter(|run| run.key.account == account && run.key.entry == *entry)
            .cloned()
            .collect())
    }

    // reuse-ignore: RunStore port method
    fn save_run(&self, run: &StoredRun) -> Result<(), DomainError> {
        lock(&self.rows).insert(run.key.clone(), run.clone());
        Ok(())
    }

    // reuse-ignore: RunStore port method
    fn list_open_uploads(&self, account: &str) -> Result<Vec<StoredRun>, DomainError> {
        Ok(lock(&self.rows)
            .values()
            .filter(|run| {
                run.key.account == account
                    && matches!(run.state, RunState::Uploading | RunState::UploadFailed)
            })
            .cloned()
            .collect())
    }

    // reuse-ignore: RunStore port method
    fn delete_runs_before(&self, _updated_at_ms: i64) -> Result<(), DomainError> {
        Ok(())
    }
}

struct MissingSound;

impl SoundSource for MissingSound {
    // reuse-ignore: SoundSource port method
    fn length_ms<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
        _audio_track: Option<&'a str>,
    ) -> PinFuture<'a, Result<u64, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    // reuse-ignore: SoundSource port method
    fn piece<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
        _audio_track: Option<&'a str>,
        _piece: Piece,
    ) -> PinFuture<'a, Result<SoundFile, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    // reuse-ignore: SoundSource port method
    fn clear(&self) -> PinFuture<'_, ()> {
        Box::pin(async {})
    }
}

pub(super) struct MissingSpeech;

impl SpeechEngine for MissingSpeech {
    // reuse-ignore: SpeechEngine port method
    fn find_language<'a>(
        &'a self,
        _sound: &'a SoundFile,
    ) -> PinFuture<'a, Result<Vec<(LanguageCode, f32)>, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    // reuse-ignore: SpeechEngine port method
    fn listen<'a>(
        &'a self,
        _sound: &'a SoundFile,
        _language: Option<&'a LanguageCode>,
        _pieces: &'a [Piece],
    ) -> PinFuture<'a, Result<Heard, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

struct MissingTranslate;

impl TranslateEngine for MissingTranslate {
    // reuse-ignore: TranslateEngine port method
    fn translate<'a>(
        &'a self,
        _block: &'a TranslateBlock,
    ) -> PinFuture<'a, Result<String, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    // reuse-ignore: TranslateEngine port method
    fn release(&self) -> PinFuture<'_, ()> {
        Box::pin(async {})
    }
}

pub(super) struct MissingUpload;

impl SubtitleUpload for MissingUpload {
    // reuse-ignore: SubtitleUpload port method
    fn taken_names<'a>(
        &'a self,
        _account: &'a str,
        _parent: Option<&'a EntryId>,
        _names: &'a [String],
    ) -> PinFuture<'a, Result<Vec<String>, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    // reuse-ignore: SubtitleUpload port method
    fn put<'a>(
        &'a self,
        _account: &'a str,
        _parent: Option<&'a EntryId>,
        _name: &'a str,
        _bytes: Vec<u8>,
        _request_id: &'a str,
    ) -> PinFuture<'a, Result<EntryId, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    // reuse-ignore: SubtitleUpload port method
    fn outcome<'a>(
        &'a self,
        _account: &'a str,
        _request_id: &'a str,
    ) -> PinFuture<'a, Result<Option<EntryId>, DomainError>> {
        Box::pin(async { Ok(None) })
    }
}

pub(super) struct QuietComputer;

impl Computer for QuietComputer {
    // reuse-ignore: Computer port method
    fn engines_fit_together(&self) -> bool {
        false
    }

    // reuse-ignore: Computer port method
    fn battery_percent(&self) -> Option<u8> {
        None
    }
}

pub(super) struct WallClock;

impl PlaybackClock for WallClock {
    // reuse-ignore: PlaybackClock port method
    fn now_ms(&self) -> i64 {
        crate::wiring::wall_clock_now_ms()
    }
}

/// The place for the parts of a host that gave no data folder (tests only).
pub fn data_folder() -> std::path::PathBuf {
    std::env::temp_dir()
}

/// Sound source that never reads a link or writes a file.
pub fn missing_sound() -> Arc<dyn SoundSource> {
    Arc::new(MissingSound)
}

/// Run table kept in memory when the SQLite store is not wired.
pub fn memory_runs() -> Arc<dyn RunStore> {
    Arc::new(MemoryRuns::new())
}

/// Builds the stand-in runtime. Reads no file and starts nothing.
// reuse-ignore: offline assembly of SubtitleAiRuntime
pub fn runtime(
    session: Arc<SessionService>,
    hub: Arc<WorkspaceFeedbackHub>,
    tasks: TaskRegistry,
) -> SubtitleAiRuntime {
    let store = Arc::new(MissingParts::new());
    let view = Arc::new(PlayerSubtitleView::new());
    #[cfg(windows)]
    let grants = Arc::new(super::grants::Grants::default());
    #[cfg(not(windows))]
    let grants = Arc::new(Grants::default());
    let runs: Arc<dyn RunStore> = Arc::new(MemoryRuns::new());
    let service = Arc::new(SubtitleAiService::new(SubtitleAiDeps {
        session,
        sound: Arc::new(MissingSound),
        speech: Arc::new(MissingSpeech),
        translator: Arc::new(MissingTranslate),
        parts: store.clone(),
        runs: runs.clone(),
        upload: Arc::new(MissingUpload),
        view: view.clone(),
        listener: Arc::new(WorkspaceRunListener::new(hub)),
        computer: Arc::new(QuietComputer),
        clock: Arc::new(WallClock),
        tasks,
    }));
    SubtitleAiRuntime {
        service,
        store,
        grants,
        view,
        runs,
        low_battery: watch::channel(None).0,
        late_upload: None,
    }
}

#[cfg(not(windows))]
impl Grants {
    // reuse-ignore: matches Grants::revoke on Windows
    pub fn revoke(&self, _id: &str) {}

    // reuse-ignore: non-Windows stand-in of Grants::pick_folder
    pub async fn pick_folder(
        &self,
        _picker: &dyn crate::platform::pickers::DirectoryPicker,
    ) -> Result<Option<String>, DomainError> {
        Ok(None)
    }

    // reuse-ignore: non-Windows stand-in of Grants::pick_file
    pub async fn pick_file<R: tauri::Runtime>(
        &self,
        _window: &tauri::WebviewWindow<R>,
    ) -> Result<Option<String>, DomainError> {
        Ok(None)
    }

    pub fn folder_label(&self, _grant: &str) -> Result<String, DomainError> {
        Err(DomainError::InvalidInput)
    }

    // reuse-ignore: PartGrants port method
    pub fn folder(&self, _grant: &str) -> Result<std::path::PathBuf, DomainError> {
        Err(DomainError::InvalidInput)
    }

    // reuse-ignore: PartGrants port method
    pub fn file(&self, _grant: &str) -> Result<std::path::PathBuf, DomainError> {
        Err(DomainError::InvalidInput)
    }
}
