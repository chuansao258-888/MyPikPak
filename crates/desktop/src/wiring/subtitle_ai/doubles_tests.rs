//! Stand-ins of the subtitle service for the life tests and the workspace tests.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use mypikpak_core::playback::{
    PinFuture,
    subtitle_ai::{
        LanguageCode, PARTS, PartId, PartPlace, PartState, PartStatus, Piece, RunKey, StartOutcome,
        StartRequest, StoredRun, SubtitleAiDeps, SubtitleAiService, TranslateBlock,
        ports::{PartSpace, PartStore, RunStore, SoundFile, SoundSource, TranslateEngine},
    },
};
use mypikpak_domain::{error::DomainError, playback::EntryId};

use super::{SubtitleAiRuntime, listener::WorkspaceRunListener, offline};
use crate::platform::credentials::FakeCredentialStore;
use crate::wiring::{playback::PlaybackAssembly, state::AppState};
#[cfg(any(debug_assertions, feature = "dev-fake"))]
use mypikpak_provider_fake::auth::{Account, FakeAuth as SyntheticAuth};

use super::view::playback_doubles::{StubController, StubFilms, StubHost, StubOpener, StubRemote};

pub(crate) const TEST_ACCOUNT: &str = "synthetic-a";

pub(crate) async fn signed_in_state() -> (AppState, String) {
    let cred = Account::A.credential();
    let state = AppState::with_playback_services(
        "sai-wire".into(),
        Some(Arc::new(SyntheticAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(cred))),
        None,
        PlaybackAssembly {
            remote: Some(Arc::new(StubRemote)),
            history_remote: None,
            film_source: Some(Arc::new(StubFilms)),
            controller: Some(Arc::new(StubController::default())),
            media_content: None,
            subtitle_choice_store: None,
            opener: Some(Arc::new(StubOpener)),
            host_sink: Some(Arc::new(StubHost)),
            viewer_windows: None,
            subtitle_picker: None,
            subtitle_fetcher: None,
            external_launcher: None,
            grant_resolver: None,
            allow_file_in_debug: false,
            controller_events: None,
            proxy_option: None,
        },
    )
    .unwrap();
    let session_id = state
        .session
        .restore_or_get_session()
        .await
        .unwrap()
        .session
        .unwrap()
        .session_id;
    (state, session_id)
}

pub(crate) struct LifeDoubles {
    pub(crate) events: tokio::sync::watch::Sender<Vec<&'static str>>,
    parts: tokio::sync::watch::Sender<Vec<PartStatus>>,
    pub(crate) clear_gate: tokio::sync::Semaphore,
    pub(crate) detect_gate: tokio::sync::Semaphore,
    runs: Arc<dyn RunStore>,
    pub(crate) run_reads: AtomicUsize,
}

impl LifeDoubles {
    pub(crate) fn new() -> Self {
        Self {
            events: tokio::sync::watch::Sender::new(Vec::new()),
            parts: tokio::sync::watch::Sender::new(
                PARTS
                    .iter()
                    .map(|part| PartStatus {
                        id: part.id,
                        state: PartState::Ready(PartPlace::Own),
                    })
                    .collect(),
            ),
            clear_gate: tokio::sync::Semaphore::new(0),
            detect_gate: tokio::sync::Semaphore::new(0),
            runs: offline::memory_runs(),
            run_reads: AtomicUsize::new(0),
        }
    }

    pub(crate) fn note(&self, event: &'static str) {
        self.events.send_modify(|events| events.push(event));
    }

    pub(crate) async fn until(&self, event: &'static str) {
        let mut events = self.events.subscribe();
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            events.wait_for(|events| events.contains(&event)),
        )
        .await
        .unwrap()
        .unwrap();
    }
}

impl SoundSource for LifeDoubles {
    fn length_ms<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
        _audio_track: Option<&'a str>,
    ) -> PinFuture<'a, Result<u64, DomainError>> {
        Box::pin(async move {
            self.note("length");
            std::future::pending().await
        })
    }
    fn piece<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
        _audio_track: Option<&'a str>,
        _piece: Piece,
    ) -> PinFuture<'a, Result<SoundFile, DomainError>> {
        Box::pin(async move {
            self.note("piece");
            std::future::pending().await
        })
    }
    fn clear(&self) -> PinFuture<'_, ()> {
        Box::pin(async move {
            self.note("startup");
            self.clear_gate.acquire().await.unwrap().forget();
        })
    }
}

impl TranslateEngine for LifeDoubles {
    fn translate<'a>(
        &'a self,
        _block: &'a TranslateBlock,
    ) -> PinFuture<'a, Result<String, DomainError>> {
        Box::pin(std::future::pending())
    }
    fn release(&self) -> PinFuture<'_, ()> {
        Box::pin(async move {
            self.note("release");
        })
    }
}

impl PartStore for LifeDoubles {
    fn watch(&self) -> tokio::sync::watch::Receiver<Vec<PartStatus>> {
        self.parts.subscribe()
    }
    fn detect(&self) -> PinFuture<'_, Result<(), DomainError>> {
        Box::pin(async move {
            self.note("detect");
            self.detect_gate.acquire().await.unwrap().forget();
            Ok(())
        })
    }
    fn space<'a>(
        &'a self,
        _folder: Option<&'a str>,
    ) -> PinFuture<'a, Result<PartSpace, DomainError>> {
        refused()
    }
    fn download<'a>(&'a self, _folder: Option<&'a str>) -> PinFuture<'a, Result<(), DomainError>> {
        refused()
    }
    fn use_picked<'a>(
        &'a self,
        _part: PartId,
        _file: &'a str,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        refused()
    }
    fn delete_downloaded(&self) -> PinFuture<'_, Result<(), DomainError>> {
        Box::pin(async {
            self.note("delete");
            Ok(())
        })
    }
}

impl RunStore for LifeDoubles {
    fn load_run(&self, key: &RunKey) -> Result<Option<StoredRun>, DomainError> {
        self.runs.load_run(key)
    }
    fn load_runs_of_entry(
        &self,
        account: &str,
        entry: &EntryId,
    ) -> Result<Vec<StoredRun>, DomainError> {
        self.run_reads.fetch_add(1, Ordering::SeqCst);
        self.runs.load_runs_of_entry(account, entry)
    }
    fn save_run(&self, run: &StoredRun) -> Result<(), DomainError> {
        self.runs.save_run(run)
    }
    fn list_open_uploads(&self, account: &str) -> Result<Vec<StoredRun>, DomainError> {
        self.note("resume");
        self.runs.list_open_uploads(account)
    }
    fn delete_runs_before(&self, at: i64) -> Result<(), DomainError> {
        self.runs.delete_runs_before(at)
    }
}

fn refused<T: Send + 'static>() -> PinFuture<'static, Result<T, DomainError>> {
    Box::pin(async { Err(DomainError::RequestConflict) })
}

pub(crate) fn install_doubles(state: &mut AppState, doubles: Arc<LifeDoubles>) {
    let old = &state.subtitle_ai;
    let service = Arc::new(SubtitleAiService::new(SubtitleAiDeps {
        session: state.session.clone(),
        sound: doubles.clone(),
        speech: Arc::new(offline::MissingSpeech),
        translator: doubles.clone(),
        parts: doubles.clone(),
        runs: doubles.clone(),
        upload: Arc::new(offline::MissingUpload),
        view: old.view.clone(),
        listener: Arc::new(WorkspaceRunListener::new(state.feedback_hub.clone())),
        computer: Arc::new(offline::QuietComputer),
        clock: Arc::new(offline::WallClock),
        tasks: state.tasks.clone(),
    }));
    state.playback.set_ai_subtitles(service.clone());
    state.subtitle_ai = Arc::new(SubtitleAiRuntime {
        service,
        store: doubles.clone(),
        grants: old.grants.clone(),
        view: old.view.clone(),
        runs: doubles,
        low_battery: tokio::sync::watch::channel(None).0,
        late_upload: None,
    });
}

/// Signed-in state whose subtitle service uses the life stand-ins.
pub(crate) async fn life_ready() -> (AppState, String, Arc<LifeDoubles>) {
    let (mut state, session) = signed_in_state().await;
    let doubles = Arc::new(LifeDoubles::new());
    let account = state.session.committed_account(&session).unwrap();
    state.tasks.open_account(&account);
    install_doubles(&mut state, doubles.clone());
    (state, session, doubles)
}

pub(crate) fn film_request(ignore_battery: bool) -> StartRequest {
    StartRequest {
        entry: EntryId("v1".into()),
        target: LanguageCode::parse("zh").unwrap(),
        source: None,
        audio_track: None,
        position_ms: 0,
        duration_ms: 60_000,
        video_name: "film.mp4".into(),
        parent: None,
        shared: false,
        from_player: true,
        ignore_battery,
    }
}

/// Starts a run that stays on its first sound piece.
pub(crate) async fn start_held_film(
    state: &AppState,
    session: &str,
    doubles: &LifeDoubles,
    ignore_battery: bool,
) {
    doubles.clear_gate.add_permits(1);
    let started = state
        .subtitle_ai
        .service
        .start(session, film_request(ignore_battery))
        .await
        .unwrap();
    assert!(matches!(started, StartOutcome::Started(_)));
    doubles.until("piece").await;
    doubles.clear_gate.add_permits(1);
}

/// Checks that the NVIDIA probe runs once per program across store instances (F2).
#[cfg(windows)]
pub(crate) async fn assert_card_probed_once() {
    use crate::platform::subtitle_ai::graphics::NVIDIA_PROBES;
    use crate::platform::subtitle_ai::store::{ClosedGrants, ClosedHttp, Store};

    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(
        dir.path().to_path_buf(),
        Arc::new(ClosedGrants),
        Arc::new(ClosedHttp),
    );
    let _ = PartStore::detect(&store).await;
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while NVIDIA_PROBES.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let after_first = NVIDIA_PROBES.load(Ordering::SeqCst);
    let _ = PartStore::card(&store);
    let other = Store::new(
        dir.path().to_path_buf(),
        Arc::new(ClosedGrants),
        Arc::new(ClosedHttp),
    );
    let _ = PartStore::card(&other);
    assert_eq!(NVIDIA_PROBES.load(Ordering::SeqCst), after_first);
}
