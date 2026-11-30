use std::{
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use crate::playback::{FakePlayback, PlaybackScenario, SYNTHETIC_ACCOUNT};
use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    playback::{
        HistoryService, OpenedPlayback, PlaybackRemote, PlaybackService, STREAM_REFRESH_OPERATION,
        STREAM_RESOLVE_OPERATION,
        ports::{PlayHistoryStore, PlaybackClock},
    },
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, PortResult, SessionService,
        StoredCredential,
    },
};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, PlaybackAction, PlaybackEvent, PlaybackEventKind, PlaybackFailure, PlaybackPhase,
        PlaybackState, SessionKey,
    },
    session::{AccountScope, AttemptId},
};

pub const TEST_WAIT: Duration = Duration::from_secs(5);
pub const DEMO_VIDEO: &str = "demo-video";

pub async fn bounded<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(TEST_WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out after {TEST_WAIT:?}"))
}

// ------------------------------------------------------------------ seams

#[derive(Default)]
pub struct FakeIdentity {
    account: Mutex<String>,
}

impl FakeIdentity {
    fn credential(&self) -> StoredCredential {
        let account = self.account.lock().unwrap().clone();
        StoredCredential {
            account_scope: account.clone(),
            account_label: account,
            access_token: "fake".into(),
            refresh_token: "fake".into(),
        }
    }
}

impl AuthRemote for FakeIdentity {
    fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        Box::pin(async {
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async {}),
            })
        })
    }
    fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credential()) })
    }
    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn refresh_tokens<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credential()) })
    }
    fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

impl CredentialStore for FakeIdentity {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        Box::pin(async { Ok(None) })
    }
    fn save(&self, _: &StoredCredential) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn clear(&self) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
        Box::pin(async { Ok(None) })
    }
    fn write_revocation<'a>(&'a self, _: &'a AccountScope) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn remove_revocation(&self) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

pub struct StaticClock;

impl PlaybackClock for StaticClock {
    fn now_ms(&self) -> i64 {
        1_000_000
    }
}

pub fn counting_token_source() -> mypikpak_core::share::TokenSource {
    let counter = Arc::new(AtomicUsize::new(0));
    Arc::new(move || {
        let next = counter.fetch_add(1, Ordering::Relaxed);
        Some(format!("{next:0>64x}"))
    })
}

// ------------------------------------------------------------------ harness

pub struct Harness {
    pub service: Arc<PlaybackService>,
    pub history: Arc<HistoryService>,
    pub fake: Arc<FakePlayback>,
    pub session_id: String,
    /// M8-R98b F2: the fake's synthetic first-restart events; drained at the
    /// end of `open`/`control` so tests observe the same started phase a
    /// pumped mpv session would. `set_auto_restart(false)` turns the whole
    /// mechanism off for tests that must see `Loading` first.
    events: std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<PlaybackEvent>>>,
}

pub async fn harness(scenario: PlaybackScenario) -> Harness {
    let capabilities = Arc::new(
        CapabilityService::new(
            include_str!("../../../../../specs/providers/pikpak/catalog.json"),
            &[
                (LOGIN_OPERATION, AdapterKind::Fake),
                (STREAM_RESOLVE_OPERATION, AdapterKind::Fake),
                (STREAM_REFRESH_OPERATION, AdapterKind::Fake),
            ],
        )
        .expect("catalog parses"),
    );
    let identity = Arc::new(FakeIdentity {
        account: Mutex::new(SYNTHETIC_ACCOUNT.into()),
    });
    let session = Arc::new(SessionService::new(
        "fake-playback-test".into(),
        Arc::clone(&capabilities),
        Some(Arc::clone(&identity) as Arc<dyn AuthRemote>),
        identity as Arc<dyn CredentialStore>,
    ));
    let started = bounded(session.start_login()).await.expect("start login");
    bounded(session.run_login(&started.attempt_id)).await;
    let session_id = bounded(session.restore_or_get_session())
        .await
        .expect("projection")
        .session
        .expect("authenticated")
        .session_id;
    let fake = Arc::new(FakePlayback::new(scenario));
    let (restart_tx, restart_rx) = tokio::sync::mpsc::unbounded_channel();
    fake.set_event_sink(restart_tx);
    let history = Arc::new(HistoryService::new(
        Arc::clone(&fake.history) as Arc<dyn PlayHistoryStore>,
        Arc::new(StaticClock),
        counting_token_source(),
        Arc::clone(&session),
    ));
    let service = Arc::new(PlaybackService::new(
        capabilities,
        session,
        Arc::clone(&fake) as Arc<dyn PlaybackRemote>,
        Arc::clone(&fake) as Arc<dyn mypikpak_core::playback::FilmSource>,
        Arc::clone(&fake) as Arc<dyn mypikpak_core::playback::MediaSessionController>,
        Arc::clone(&history),
        Arc::clone(&fake) as Arc<dyn mypikpak_core::playback::DefaultAppOpener>,
        Arc::clone(&fake) as Arc<dyn mypikpak_core::playback::HostActionSink>,
    ));
    Harness {
        service,
        history,
        fake,
        session_id,
        events: std::sync::Mutex::new(Some(restart_rx)),
    }
}

impl Harness {
    /// M8-R98b F2 off-switch: with `false` the fake stops pretending to be
    /// mpv's first restart, and tests drive the phase themselves.
    pub fn set_auto_restart(&self, on: bool) {
        self.fake.set_auto_restart(on);
    }

    async fn drain_restart_events(&self) {
        let mut pending = Vec::new();
        {
            let mut guard = self.events.lock().unwrap();
            if let Some(rx) = guard.as_mut() {
                while let Ok(event) = rx.try_recv() {
                    pending.push(event);
                }
            }
        }
        for event in pending {
            bounded(self.service.on_media_event(event)).await;
        }
    }

    pub async fn open(&self, window: &str, entry: &str) -> Result<OpenedPlayback, DomainError> {
        let opened = bounded(
            self.service
                .open(&self.session_id, window, EntryId(entry.into())),
        )
        .await?;
        bounded(self.service.wait_for_siblings(window)).await;
        self.drain_restart_events().await;
        Ok(self
            .service
            .bootstrap(window)
            .map(|b| b.opened)
            .unwrap_or(opened))
    }
    pub async fn control(
        &self,
        key: &SessionKey,
        action: PlaybackAction,
    ) -> Result<OpenedPlayback, DomainError> {
        let result = bounded(self.service.control(key, &self.session_id, action)).await;
        self.drain_restart_events().await;
        result
    }
    pub async fn event(&self, event: PlaybackEvent) {
        bounded(self.service.on_media_event(event)).await;
    }
    pub async fn subscribe(
        &self,
        key: &SessionKey,
    ) -> Result<tokio::sync::mpsc::UnboundedReceiver<PlaybackEvent>, DomainError> {
        bounded(self.service.subscribe_events(key, &self.session_id)).await
    }
    pub fn video(&self) -> mypikpak_domain::playback::MediaEntryRef {
        self.fake
            .fixture
            .entries
            .iter()
            .find(|item| item.entry_id.0 == DEMO_VIDEO)
            .expect("fixture video")
            .clone()
    }
}

pub fn tick(key: &SessionKey, position_ms: u64) -> PlaybackEvent {
    PlaybackEvent {
        session: key.clone(),
        kind: PlaybackEventKind::PositionTick,
        state: None,
        position_ms: Some(position_ms),
        tracks: None,
        film: None,
    }
}

pub fn link_expired(key: &SessionKey, position_ms: u64) -> PlaybackEvent {
    PlaybackEvent {
        session: key.clone(),
        kind: PlaybackEventKind::Failed,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Failed(PlaybackFailure::LinkExpired),
            position_ms,
            duration_ms: 60_000,
            variant_id: Some("original".into()),
            ..Default::default()
        }),
        position_ms: Some(position_ms),
        tracks: None,
        film: None,
    }
}

pub fn bumped(key: &SessionKey) -> SessionKey {
    SessionKey {
        generation: key.generation + 1,
        ..key.clone()
    }
}
