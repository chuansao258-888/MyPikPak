//! Builds `SubtitleAiService` from its adapters and implements `SubtitleUpload`
//! over the library.

#[cfg(windows)]
pub mod grants;
#[cfg(windows)]
pub mod http;
pub mod life;
pub mod listener;
#[cfg(windows)]
pub mod llama;
pub mod offline;
pub mod sound;
pub mod upload;
pub mod view;

#[cfg(test)]
#[cfg(any(debug_assertions, feature = "dev-fake"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(crate) mod doubles_tests;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use tokio::sync::watch;

use mypikpak_core::{
    drive::DriveService,
    library::{
        LibraryService,
        ports::{CloudWritePort, StagingPort},
    },
    playback::subtitle_ai::{
        SubtitleAiDeps, SubtitleAiService,
        ports::{PartStore, RunStore, SoundSource, SubtitleUpload},
    },
    session::SessionService,
    sync::lock,
    tasks::TaskRegistry,
};
use mypikpak_domain::error::DomainError;
use mypikpak_provider_pikpak::transport::proxy::ProxyRule;

use super::playback::WorkspaceFeedbackHub;
use listener::WorkspaceRunListener;
use upload::LibrarySubtitleUpload;
use view::PlayerSubtitleView;

#[cfg(windows)]
pub use grants::Grants;
#[cfg(not(windows))]
pub use offline::Grants;

/// What the service needs from outside the adapters it builds.
pub struct SubtitleAiParts {
    pub session: Arc<SessionService>,
    pub upload: Arc<dyn SubtitleUpload>,
    pub runs: Arc<dyn RunStore>,
    pub data_folder: PathBuf,
    pub proxy: ProxyRule,
    pub hub: Arc<WorkspaceFeedbackHub>,
    pub tasks: TaskRegistry,
    pub sound: Arc<dyn SoundSource>,
}

/// Held by `AppState`; the commands of the next step read these four.
pub struct SubtitleAiRuntime {
    pub service: Arc<SubtitleAiService>,
    pub store: Arc<dyn PartStore>,
    pub grants: Arc<Grants>,
    pub view: Arc<PlayerSubtitleView>,
    pub runs: Arc<dyn RunStore>,
    /// SAI-R9: the last start of this entry was refused for a low battery.
    pub low_battery: watch::Sender<Option<String>>,
    pub(crate) late_upload: Option<Arc<LateUpload>>,
}

/// Upload that starts empty and is filled once the library write ports exist.
pub struct LateUpload {
    inner: Mutex<Option<Arc<dyn SubtitleUpload>>>,
}

impl LateUpload {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    // reuse-ignore: fills the upload after the library write ports exist
    pub fn attach(&self, upload: Arc<dyn SubtitleUpload>) {
        *lock(&self.inner) = Some(upload);
    }

    // reuse-ignore: reads the upload attached after assembly
    fn current(&self) -> Result<Arc<dyn SubtitleUpload>, DomainError> {
        lock(&self.inner)
            .clone()
            .ok_or(DomainError::UnsupportedCapability)
    }
}

impl Default for LateUpload {
    fn default() -> Self {
        Self::new()
    }
}

impl SubtitleUpload for LateUpload {
    // reuse-ignore: SubtitleUpload port method
    fn taken_names<'a>(
        &'a self,
        account: &'a str,
        parent: Option<&'a mypikpak_domain::drive::EntryId>,
        names: &'a [String],
    ) -> mypikpak_core::playback::PinFuture<'a, Result<Vec<String>, DomainError>> {
        Box::pin(async move { self.current()?.taken_names(account, parent, names).await })
    }

    // reuse-ignore: SubtitleUpload port method
    fn put<'a>(
        &'a self,
        account: &'a str,
        parent: Option<&'a mypikpak_domain::drive::EntryId>,
        name: &'a str,
        bytes: Vec<u8>,
        request_id: &'a str,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<mypikpak_domain::drive::EntryId, DomainError>>
    {
        Box::pin(async move {
            self.current()?
                .put(account, parent, name, bytes, request_id)
                .await
        })
    }

    // reuse-ignore: SubtitleUpload port method
    fn outcome<'a>(
        &'a self,
        account: &'a str,
        request_id: &'a str,
    ) -> mypikpak_core::playback::PinFuture<
        'a,
        Result<Option<mypikpak_domain::drive::EntryId>, DomainError>,
    > {
        Box::pin(async move { self.current()?.outcome(account, request_id).await })
    }
}

/// Builds one store, grants, view, engines, upload, computer and listener.
/// Reads no file and starts no program, task or request.
// reuse-ignore: assembly entry of SubtitleAiRuntime
pub fn build(parts: SubtitleAiParts) -> Result<SubtitleAiRuntime, DomainError> {
    #[cfg(windows)]
    {
        windows_build(parts)
    }
    #[cfg(not(windows))]
    {
        Ok(offline::runtime(parts.session, parts.hub, parts.tasks))
    }
}

#[cfg(windows)]
// reuse-ignore: Windows real assembly of SubtitleAiRuntime; offline::runtime is the stand-in
fn windows_build(parts: SubtitleAiParts) -> Result<SubtitleAiRuntime, DomainError> {
    use crate::platform::subtitle_ai::{
        computer::SystemComputer,
        store::{EnginePaths, Store},
        whisper::WhisperEngine,
    };

    let grants = Arc::new(Grants::default());
    let http = http::build_part_http(&parts.proxy)?;
    let store = Arc::new(Store::new(parts.data_folder, grants.clone(), http));
    let paths: Arc<dyn EnginePaths> = store.clone();
    let speech = Arc::new(WhisperEngine::new(paths.clone()));
    let translator = Arc::new(llama::new_engine(paths)?);
    let view = Arc::new(PlayerSubtitleView::new());
    let runs = parts.runs.clone();
    let service = Arc::new(SubtitleAiService::new(SubtitleAiDeps {
        session: parts.session,
        sound: parts.sound,
        speech,
        translator,
        parts: store.clone(),
        runs: parts.runs,
        upload: parts.upload,
        view: view.clone(),
        listener: Arc::new(WorkspaceRunListener::new(parts.hub)),
        computer: Arc::new(SystemComputer::new()),
        clock: Arc::new(WallClock),
        tasks: parts.tasks,
    }));
    Ok(SubtitleAiRuntime {
        service,
        store,
        grants,
        view,
        runs,
        low_battery: watch::channel(None).0,
        late_upload: None,
    })
}

struct WallClock;

impl mypikpak_core::playback::PlaybackClock for WallClock {
    // reuse-ignore: PlaybackClock port method
    fn now_ms(&self) -> i64 {
        crate::wiring::wall_clock_now_ms()
    }
}

/// Builds `LibrarySubtitleUpload` from the live library write ports.
// reuse-ignore: constructs LibrarySubtitleUpload for the real path
pub fn library_upload(
    session: Arc<SessionService>,
    drive: Arc<DriveService>,
    library: Arc<LibraryService>,
    staging: Arc<dyn StagingPort>,
    cloud: Arc<dyn CloudWritePort>,
) -> Arc<dyn SubtitleUpload> {
    Arc::new(LibrarySubtitleUpload::new(
        session, drive, library, staging, cloud,
    ))
}

/// Sound that loads libmpv on the first piece, so building reads no file.
#[cfg(windows)]
pub fn lazy_desktop_sound(
    remote: Arc<dyn mypikpak_core::playback::PlaybackRemote>,
    proxy: Arc<crate::wiring::stream_proxy::StreamProxy>,
    data_folder: PathBuf,
) -> Arc<dyn SoundSource> {
    Arc::new(LazyDesktopSound {
        remote,
        proxy,
        data_folder,
        inner: std::sync::OnceLock::new(),
    })
}

#[cfg(windows)]
struct LazyDesktopSound {
    remote: Arc<dyn mypikpak_core::playback::PlaybackRemote>,
    proxy: Arc<crate::wiring::stream_proxy::StreamProxy>,
    data_folder: PathBuf,
    inner: std::sync::OnceLock<sound::DesktopSoundSource>,
}

#[cfg(windows)]
impl LazyDesktopSound {
    // reuse-ignore: loads the desktop sound adapter on first use
    fn source(&self) -> Option<&sound::DesktopSoundSource> {
        if self.inner.get().is_none() {
            let api = crate::platform::mpv::MpvLib::load_from_current_exe().ok()?;
            let _ = self.inner.set(sound::DesktopSoundSource::new(
                self.remote.clone(),
                self.proxy.clone(),
                api,
                self.data_folder.clone(),
            ));
        }
        self.inner.get()
    }
}

#[cfg(windows)]
impl SoundSource for LazyDesktopSound {
    // reuse-ignore: SoundSource port method
    fn length_ms<'a>(
        &'a self,
        account: &'a str,
        entry: &'a mypikpak_domain::drive::EntryId,
        audio_track: Option<&'a str>,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<u64, DomainError>> {
        Box::pin(async move {
            let Some(source) = self.source() else {
                return Err(DomainError::UnsupportedCapability);
            };
            source.length_ms(account, entry, audio_track).await
        })
    }

    // reuse-ignore: SoundSource port method
    fn piece<'a>(
        &'a self,
        account: &'a str,
        entry: &'a mypikpak_domain::drive::EntryId,
        audio_track: Option<&'a str>,
        piece: mypikpak_core::playback::subtitle_ai::Piece,
    ) -> mypikpak_core::playback::PinFuture<
        'a,
        Result<mypikpak_core::playback::subtitle_ai::ports::SoundFile, DomainError>,
    > {
        Box::pin(async move {
            let Some(source) = self.source() else {
                return Err(DomainError::UnsupportedCapability);
            };
            source.piece(account, entry, audio_track, piece).await
        })
    }

    // reuse-ignore: SoundSource port method
    fn clear(&self) -> mypikpak_core::playback::PinFuture<'_, ()> {
        Box::pin(async move {
            if let Some(source) = self.inner.get() {
                source.clear().await;
            } else {
                sound::clear_sound_files(self.data_folder.clone()).await;
            }
        })
    }
}

/// Real or stand-in runtime for one `AppState`.
pub fn runtime_for_state(
    real: bool,
    parts: Option<SubtitleAiParts>,
    session: Arc<SessionService>,
    hub: Arc<WorkspaceFeedbackHub>,
    tasks: TaskRegistry,
) -> Result<SubtitleAiRuntime, DomainError> {
    if real {
        match parts {
            Some(parts) => build(parts),
            None => Ok(offline::runtime(session, hub, tasks)),
        }
    } else {
        Ok(offline::runtime(session, hub, tasks))
    }
}

#[cfg(test)]
#[cfg(any(debug_assertions, feature = "dev-fake"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::platform::credentials::FakeCredentialStore;
    use crate::wiring::subtitle_ai::doubles_tests::{
        TEST_ACCOUNT, life_ready, signed_in_state, start_held_film,
    };
    use mypikpak_core::{
        capability::{AdapterKind, CapabilityService},
        session::SessionService,
    };
    use mypikpak_domain::playback::EntryId;
    use view::playback_doubles::StubRemote;

    #[tokio::test]
    async fn sai_r12_the_service_hears_the_player() {
        let (state, session_id) = signed_in_state().await;
        let opened = state
            .playback
            .open(&session_id, "viewer", EntryId("v1".into()))
            .await
            .unwrap();
        let key = mypikpak_core::playback::subtitle_ai::RunKey {
            account: TEST_ACCOUNT.into(),
            entry: EntryId("v1".into()),
            target: mypikpak_core::playback::subtitle_ai::LanguageCode::parse("zh").unwrap(),
        };
        state
            .subtitle_ai
            .view
            .claim(&opened.key, &session_id, key)
            .await
            .unwrap();
        assert!(
            state
                .subtitle_ai
                .service
                .player_is_open(&opened.key.playback_id)
        );
        assert!(
            state
                .subtitle_ai
                .view
                .holds_session(&opened.key.playback_id)
        );
        state.playback.close_window("viewer").await;
        assert!(
            !state
                .subtitle_ai
                .service
                .player_is_open(&opened.key.playback_id)
        );
        assert!(
            !state
                .subtitle_ai
                .view
                .holds_session(&opened.key.playback_id)
        );
    }

    #[tokio::test]
    async fn sai_r7_the_player_of_the_app_reads_the_lines_of_the_service() {
        let (state, session_id) = signed_in_state().await;
        let account = state.session.committed_account(&session_id).unwrap();
        state
            .subtitle_ai
            .runs
            .save_run(&mypikpak_core::playback::subtitle_ai::StoredRun {
                request_id: "stored-1".into(),
                key: mypikpak_core::playback::subtitle_ai::RunKey {
                    account,
                    entry: EntryId("v1".into()),
                    target: mypikpak_core::playback::subtitle_ai::LanguageCode::parse("zh")
                        .unwrap(),
                },
                asked_source: None,
                source: Some(
                    mypikpak_core::playback::subtitle_ai::LanguageCode::parse("ja").unwrap(),
                ),
                audio_track: None,
                video_name: "video-v1.mp4".into(),
                parent: None,
                duration_ms: 4_000,
                done_pieces: vec![],
                lines: vec![mypikpak_core::playback::subtitle_ai::TranslatedLine {
                    start_ms: 0,
                    end_ms: 1_000,
                    source: "hello".into(),
                    text: "你好".into(),
                }],
                state: mypikpak_core::playback::subtitle_ai::RunState::Done,
                uploaded: None,
                uploaded_name: Some("video-v1.zh.srt".into()),
                updated_at_ms: 1,
            })
            .unwrap();
        let opened = state
            .playback
            .open(&session_id, "viewer", EntryId("v1".into()))
            .await
            .unwrap();
        let list = state
            .playback
            .subtitle_candidates(&opened.key, &session_id)
            .await
            .unwrap();
        let labels: Vec<_> = list
            .groups
            .iter()
            .flat_map(|group| group.items.iter().map(|item| item.label.as_str()))
            .filter(|label| *label == "AI 字幕")
            .collect();
        assert_eq!(labels, ["AI 字幕"]);
    }

    #[test]
    fn sai_r9_building_the_service_starts_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("keep.txt");
        std::fs::write(&marker, b"keep").unwrap();
        let before: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();

        let runtime = offline::runtime(
            Arc::new(SessionService::new(
                "sai-r9".into(),
                Arc::new(
                    CapabilityService::new(
                        include_str!("../../../../../specs/providers/pikpak/catalog.json"),
                        &[("auth.session.login", AdapterKind::Fake)],
                    )
                    .unwrap(),
                ),
                None,
                Arc::new(FakeCredentialStore::new(None)),
            )),
            Arc::new(WorkspaceFeedbackHub::default()),
            TaskRegistry::new(),
        );
        let parts = runtime.store.watch();
        assert!(!parts.borrow().is_empty());
        assert!(
            parts
                .borrow()
                .iter()
                .all(|part| part.state == mypikpak_core::playback::subtitle_ai::PartState::Missing)
        );

        #[cfg(windows)]
        {
            let built = build(SubtitleAiParts {
                session: Arc::new(SessionService::new(
                    "sai-r9-real".into(),
                    Arc::new(
                        CapabilityService::new(
                            include_str!("../../../../../specs/providers/pikpak/catalog.json"),
                            &[("auth.session.login", AdapterKind::Fake)],
                        )
                        .unwrap(),
                    ),
                    None,
                    Arc::new(FakeCredentialStore::new(None)),
                )),
                upload: Arc::new(LateUpload::new()),
                runs: offline::memory_runs(),
                data_folder: dir.path().to_path_buf(),
                proxy: ProxyRule::Direct,
                hub: Arc::new(WorkspaceFeedbackHub::default()),
                tasks: TaskRegistry::new(),
                sound: offline::missing_sound(),
            })
            .unwrap();
            assert!(built.store.watch().borrow().is_empty());
        }

        assert_eq!(std::fs::read(marker).unwrap(), b"keep");
        let after: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(before, after);
        drop(runtime);
    }
    #[tokio::test]
    async fn sai_r9_the_start_of_the_app_looks_for_nothing() {
        let (state, session, doubles) = life_ready().await;
        let account = state.session.committed_account(&session).unwrap();
        assert!(doubles.events.borrow().is_empty());
        let (ready, receiver) = tokio::sync::watch::channel(false);
        life::resume(
            state.subtitle_ai.clone(),
            &state.tasks,
            receiver,
            session,
            &account,
        );
        tokio::task::yield_now().await;
        assert!(doubles.events.borrow().is_empty());
        life::start(state.subtitle_ai.clone(), &state.tasks, ready);
        doubles.until("startup").await;
        assert_eq!(&*doubles.events.borrow(), &["startup"]);
        doubles.clear_gate.add_permits(1);
        doubles.until("detect").await;
        assert_eq!(&*doubles.events.borrow(), &["startup", "detect"]);
        doubles.detect_gate.add_permits(1);
        doubles.until("resume").await;
        assert_eq!(&*doubles.events.borrow(), &["startup", "detect", "resume"]);
    }

    #[tokio::test]
    async fn sai_r9_signing_out_ends_run_and_engines() {
        let (state, session, doubles) = life_ready().await;
        start_held_film(&state, &session, &doubles, false).await;
        state.sync_playback_login_session(None).await;
        assert!(state.subtitle_ai.service.watch().borrow().is_empty());
        assert!(doubles.events.borrow().contains(&"release"));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn sai_r9_clearing_the_sound_loads_no_library() {
        let dir = tempfile::tempdir().unwrap();
        let folder = sound::sound_directory(dir.path());
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join(format!("sound-{}.wav", "a".repeat(64)));
        std::fs::write(&file, b"sound").unwrap();
        let source = LazyDesktopSound {
            remote: Arc::new(StubRemote),
            proxy: crate::wiring::stream_proxy::StreamProxy::for_test(Arc::new(
                crate::wiring::stream_proxy::standins::NoContent,
            )),
            data_folder: dir.path().to_path_buf(),
            inner: std::sync::OnceLock::new(),
        };
        source.clear().await;
        assert!(source.inner.get().is_none());
        assert!(!file.exists());
    }
}
