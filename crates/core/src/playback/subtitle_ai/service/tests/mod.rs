//! The service with fakes of every port and paused time.

mod fakes;
mod runs;
mod uploads;

use super::super::{
    LanguageCode, RunSnapshot, RunState,
    ports::{
        Computer, PartStore, RunListener, RunStore, SoundSource, SpeechEngine, SubtitleUpload,
        SubtitleView, TranslateEngine,
    },
};
use super::{StartOutcome, StartRequest, SubtitleAiDeps, SubtitleAiService};
use crate::{
    capability::{AdapterKind, CapabilityService},
    playback::{PlaybackClock, PlaybackObserver},
    session::{
        AuthRemote, LOGIN_OPERATION, LogoutInput, SessionService,
        test_support::{StubAuth, StubCredentialStore},
    },
    shared::tasks::TaskRegistry,
};
use fakes::World;
use mypikpak_domain::{
    drive::EntryId,
    playback::{MediaCategory, MediaEntryRef, PlaybackId, SessionKey, WindowLabel},
};
use std::{sync::Arc, time::Duration};

/// A film of four minutes: a round of one minute and one of three.
const FILM_MS: u64 = 240_000;
/// Far beyond every wait of the service, so that a test ends by itself.
const PATIENCE: Duration = Duration::from_secs(3_600);

struct Bench {
    world: Arc<World>,
    session: Arc<SessionService>,
    login: String,
    service: Arc<SubtitleAiService>,
}

impl Bench {
    async fn new() -> Self {
        Self::after_a_restart(Arc::new(World::new())).await
    }

    /// A new app with the table and the drive of the one before.
    async fn after_a_restart(world: Arc<World>) -> Self {
        let (session, login) = signed_in().await;
        let service = Arc::new(SubtitleAiService::new(SubtitleAiDeps {
            session: Arc::clone(&session),
            sound: Arc::clone(&world) as Arc<dyn SoundSource>,
            speech: Arc::clone(&world) as Arc<dyn SpeechEngine>,
            translator: Arc::clone(&world) as Arc<dyn TranslateEngine>,
            parts: Arc::clone(&world) as Arc<dyn PartStore>,
            runs: Arc::clone(&world) as Arc<dyn RunStore>,
            upload: Arc::clone(&world) as Arc<dyn SubtitleUpload>,
            view: Arc::clone(&world) as Arc<dyn SubtitleView>,
            listener: Arc::clone(&world) as Arc<dyn RunListener>,
            computer: Arc::clone(&world) as Arc<dyn Computer>,
            clock: Arc::clone(&world) as Arc<dyn PlaybackClock>,
            tasks: TaskRegistry::new(),
        }));
        Self {
            world,
            session,
            login,
            service,
        }
    }

    async fn start(&self, request: StartRequest) -> RunSnapshot {
        match self.service.start(&self.login, request).await.unwrap() {
            StartOutcome::Started(snapshot) => snapshot,
            refusal => panic!("{refusal:?}"),
        }
    }

    async fn until_state(&self, run_id: &str, state: RunState) -> RunSnapshot {
        let mut runs = self.service.watch();
        let is_it = |run: &RunSnapshot| run.request_id == run_id && run.state == state;
        let runs = tokio::time::timeout(PATIENCE, runs.wait_for(|runs| runs.iter().any(is_it)))
            .await
            .unwrap_or_else(|_| panic!("the run never came to {state:?}"))
            .unwrap();
        runs.iter().find(|run| is_it(run)).unwrap().clone()
    }

    async fn until_no_run(&self) {
        let mut runs = self.service.watch();
        tokio::time::timeout(PATIENCE, runs.wait_for(Vec::is_empty))
            .await
            .expect("the run never went away")
            .unwrap();
    }

    async fn until_event(&self, event: &str) {
        let mut events = self.world.events.subscribe();
        tokio::time::timeout(
            PATIENCE,
            events.wait_for(|events| events.iter().any(|seen| seen == event)),
        )
        .await
        .unwrap_or_else(|_| panic!("never saw {event}"))
        .unwrap();
    }

    async fn sign_out(&self) {
        self.session
            .logout(LogoutInput {
                expected_session_id: Some(self.login.clone()),
                attempt_id: None,
                retry_revision: None,
            })
            .await
            .unwrap();
    }

    fn opened(&self, film: &str) {
        self.service.opened(&player(), &media(film));
    }

    fn buffering(&self, film: &str, active: bool) {
        self.service.buffering(&player(), &media(film), active);
    }

    fn closed(&self, film: &str) {
        self.service.closed(&player(), &media(film));
    }
}

async fn signed_in() -> (Arc<SessionService>, String) {
    let capability = CapabilityService::new(
        include_str!("../../../../../../../specs/providers/pikpak/catalog.json"),
        &[(LOGIN_OPERATION, AdapterKind::Fake)],
    )
    .unwrap();
    let session = Arc::new(SessionService::new(
        "subtitle-ai-test".into(),
        Arc::new(capability),
        Some(Arc::new(StubAuth::synthetic()) as Arc<dyn AuthRemote>),
        Arc::new(StubCredentialStore::default()),
    ));
    let started = session.start_login().await.unwrap();
    session.run_login(&started.attempt_id).await;
    let projection = session.restore_or_get_session().await.unwrap();
    (session, projection.session.unwrap().session_id)
}

fn request(film: &str) -> StartRequest {
    StartRequest {
        entry: EntryId(film.into()),
        target: LanguageCode::parse("zh").unwrap(),
        source: None,
        audio_track: None,
        position_ms: 0,
        duration_ms: FILM_MS,
        video_name: format!("SENTINEL {film}.mp4"),
        parent: None,
        shared: false,
        from_player: false,
        ignore_battery: false,
    }
}

fn player() -> SessionKey {
    SessionKey {
        playback_id: PlaybackId("player".into()),
        window_label: WindowLabel("player".into()),
        generation: 1,
    }
}

fn media(film: &str) -> MediaEntryRef {
    MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId(film.into()),
        entry_name: format!("SENTINEL {film}.mp4"),
        category: MediaCategory::Video,
        parent_id: None,
        size_bytes: None,
        modified_at: None,
    }
}
