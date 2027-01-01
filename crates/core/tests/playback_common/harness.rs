use std::{
    future::Future,
    sync::{Arc, atomic::AtomicUsize},
    time::Duration,
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    playback::{
        HistoryService, OpenedPlayback, PlaybackService, STREAM_REFRESH_OPERATION,
        STREAM_RESOLVE_OPERATION, SUBTITLE_FETCH_OPERATION,
        ports::{
            DefaultAppOpener, FilmSource, HostActionSink, MediaDescriptor, MediaSessionController,
            PlaybackClock, PlaybackRemote,
        },
    },
    session::LOGIN_OPERATION,
    share::TokenSource,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, MediaCategory, PlaybackAction, PlaybackEvent, SessionKey},
};

use super::{
    FakeClock, FilmMode, Identity, TestPorts, entry,
    session::{login, session_service},
};

pub const TEST_WAIT: Duration = Duration::from_secs(5);

/// Every await in these tests is bounded; a hung seam fails the test, not the run.
pub async fn with_timeout<T>(label: &'static str, future: impl Future<Output = T>) -> T {
    tokio::time::timeout(TEST_WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {label}"))
}

/// Deterministic 64-char hex tokens from a counter; production injects the
/// random TokenSource (M8-R21), the fakes stay reproducible (TEST-01).
pub fn counting_token_source() -> TokenSource {
    let counter = Arc::new(AtomicUsize::new(0));
    Arc::new(move || {
        let next = counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(format!("{next:0>64x}"))
    })
}

fn default_entries() -> Vec<mypikpak_domain::playback::MediaEntryRef> {
    vec![
        entry("v1", MediaCategory::Video, Some("root")),
        entry("v2", MediaCategory::Video, Some("root")),
        entry("v3", MediaCategory::Video, Some("root")),
        entry("p1", MediaCategory::Image, Some("root")),
        entry("p2", MediaCategory::Image, Some("root")),
        entry("a1", MediaCategory::Audio, Some("root")),
        entry("deep", MediaCategory::Video, Some("folder")),
    ]
}

pub struct Harness {
    pub service: Arc<PlaybackService>,
    pub history: Arc<HistoryService>,
    pub session: Arc<mypikpak_core::session::SessionService>,
    pub identity: Arc<Identity>,
    pub ports: Arc<TestPorts>,
    pub clock: Arc<FakeClock>,
    pub session_id: String,
    pub diag: Arc<super::TestDiag>,
    media_capability: bool,
}

impl Harness {
    pub async fn new() -> Self {
        Self::with_media(true, false, &[], None, false, None, None).await
    }

    pub async fn with_observer(
        observer: Arc<dyn mypikpak_core::playback::PlaybackObserver>,
    ) -> Self {
        Self::with_media(true, false, &[], None, false, None, Some(observer)).await
    }

    pub async fn with_preferences(
        store: Arc<dyn mypikpak_core::settings::PreferenceStore>,
    ) -> Self {
        Self::with_media(true, false, &[], Some(store), false, None, None).await
    }

    pub async fn with_m8b_aux() -> Self {
        Self::with_media(true, true, &[], None, false, None, None).await
    }

    /// VWR-B19: media-content, local-index and remembered-choice fakes.
    pub async fn with_subtitle_auto() -> Self {
        Self::with_media(true, true, &[], None, true, None, None).await
    }

    pub async fn with_subtitle_auto_and_local_film(
        local_film: Arc<dyn mypikpak_core::playback::ports::LocalFilmSource>,
    ) -> Self {
        Self::with_media(true, true, &[], None, true, Some(local_film), None).await
    }

    pub async fn without_media_capability() -> Self {
        Self::with_media(false, false, &[], None, false, None, None).await
    }

    /// Media capability on, except for the listed operation ids.
    pub async fn omitting(operations: &[&str]) -> Self {
        Self::with_media(true, true, operations, None, false, None, None).await
    }

    async fn with_media(
        media_capability: bool,
        attach_m8b_aux: bool,
        omitted: &[&str],
        preferences: Option<Arc<dyn mypikpak_core::settings::PreferenceStore>>,
        subtitle_auto: bool,
        local_film_override: Option<Arc<dyn mypikpak_core::playback::ports::LocalFilmSource>>,
        observer: Option<Arc<dyn mypikpak_core::playback::PlaybackObserver>>,
    ) -> Self {
        let mut wiring = vec![(LOGIN_OPERATION, AdapterKind::Fake)];
        if media_capability {
            wiring.push((STREAM_RESOLVE_OPERATION, AdapterKind::Fake));
            wiring.push((STREAM_REFRESH_OPERATION, AdapterKind::Fake));
            wiring.push((SUBTITLE_FETCH_OPERATION, AdapterKind::Fake));
        }
        wiring.retain(|(operation, _)| !omitted.contains(operation));
        let capabilities = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
                &wiring,
            )
            .expect("catalog parses"),
        );
        let identity = Identity::shared("account-a");
        let session = session_service(
            "playback-test",
            Arc::clone(&capabilities),
            Arc::clone(&identity),
        );
        let session_id = with_timeout("login", login(&session)).await;
        let clock = FakeClock::shared();
        let diag = Arc::new(super::TestDiag::default());
        let ports = TestPorts::shared(default_entries());
        let history = Arc::new(HistoryService::new(
            Arc::clone(&clock) as Arc<dyn PlaybackClock>,
            counting_token_source(),
            Arc::clone(&session),
        ));
        let mut service = PlaybackService::new(
            capabilities,
            Arc::clone(&session),
            Arc::clone(&ports) as Arc<dyn PlaybackRemote>,
            Arc::clone(&ports) as Arc<dyn FilmSource>,
            Arc::clone(&ports) as Arc<dyn MediaSessionController>,
            Arc::clone(&history),
            Arc::clone(&ports) as Arc<dyn DefaultAppOpener>,
            Arc::clone(&ports) as Arc<dyn HostActionSink>,
        );
        service = service.with_settings_clock(
            Arc::clone(&clock) as Arc<dyn mypikpak_core::settings::SettingsClock>
        );
        if let Some(store) = preferences {
            service = service.with_preference_store(store);
        }
        if attach_m8b_aux {
            let aux = Arc::new(super::M8bAuxPorts(Arc::clone(&ports.m8b)));
            service = service
                .with_subtitle_picker(
                    Arc::clone(&aux) as Arc<dyn mypikpak_core::playback::SubtitlePicker>
                )
                .with_external_launcher(aux as Arc<dyn mypikpak_core::playback::ExternalLauncher>)
                .with_subtitle_fetcher(Arc::clone(&ports.subtitles)
                    as Arc<dyn mypikpak_core::playback::ServerSubtitleFetcher>);
        }
        if subtitle_auto {
            service = service
                .with_diag(Arc::clone(&diag) as Arc<dyn mypikpak_core::playback::PlaybackDiag>)
                .with_media_content(
                    Arc::clone(&ports.media) as Arc<dyn mypikpak_core::playback::MediaContent>
                )
                .with_local_film_source(local_film_override.unwrap_or_else(|| {
                    Arc::clone(&ports.local_film)
                        as Arc<dyn mypikpak_core::playback::ports::LocalFilmSource>
                }))
                .with_subtitle_choice_store(Arc::clone(&ports.choices)
                    as Arc<dyn mypikpak_core::playback::SubtitleChoiceStore>);
        }
        if let Some(observer) = observer {
            service = service.with_observer(observer);
        }
        let service = Arc::new(service);
        Self {
            service,
            history,
            session,
            identity,
            ports,
            clock,
            session_id,
            diag,
            media_capability,
        }
    }

    /// Logout plus login of another account: the old session id dies.
    pub async fn switch_account(&mut self, account: &str) -> String {
        let new_id = self.relogin(account).await;
        self.session_id = new_id.clone();
        new_id
    }

    /// Same switch but keeps `&self`, for tests that race an in-flight call
    /// against the account change (M8A-16). `self.session_id` stays stale.
    pub async fn relogin(&self, account: &str) -> String {
        with_timeout(
            "logout",
            self.session.logout(mypikpak_core::session::LogoutInput {
                expected_session_id: Some(self.session_id.clone()),
                attempt_id: None,
                retry_revision: None,
            }),
        )
        .await
        .expect("logout");
        self.identity.set_account(account);
        with_timeout("login", login(&self.session)).await
    }

    pub async fn open(&self, window: &str, entry_id: &str) -> Result<OpenedPlayback, DomainError> {
        let opened = with_timeout(
            "open",
            self.service
                .open(&self.session_id, window, EntryId(entry_id.into())),
        )
        .await?;
        with_timeout("wait_for_siblings", self.service.wait_for_siblings(window)).await;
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
        with_timeout(
            "control",
            self.service.control(key, &self.session_id, action),
        )
        .await
    }

    pub async fn wait_for_releases(&self, count: usize) {
        with_timeout("controller release", async {
            while self
                .ports
                .release
                .load(std::sync::atomic::Ordering::Relaxed)
                < count
            {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await;
    }

    pub async fn close(&self, key: &SessionKey) -> Result<(), DomainError> {
        with_timeout("close", self.service.close(key, &self.session_id)).await
    }

    pub async fn subscribe(
        &self,
        key: &SessionKey,
    ) -> Result<tokio::sync::mpsc::UnboundedReceiver<PlaybackEvent>, DomainError> {
        with_timeout(
            "subscribe",
            self.service.subscribe_events(key, &self.session_id),
        )
        .await
    }

    pub async fn send_event(&self, event: PlaybackEvent) {
        with_timeout("on_media_event", self.service.on_media_event(event)).await;
    }

    pub fn with_film(&self, mode: FilmMode) {
        self.ports.with_film(mode);
    }

    pub fn media_capability(&self) -> bool {
        self.media_capability
    }
}

pub fn tick(key: &SessionKey, position_ms: u64) -> PlaybackEvent {
    PlaybackEvent {
        session: key.clone(),
        kind: mypikpak_domain::playback::PlaybackEventKind::PositionTick,
        state: None,
        position_ms: Some(position_ms),
        tracks: None,
        film: None,
    }
}

/// The controller `StateChanged` that carries this open's first
/// `PLAYBACK_RESTART` (M8-R96 A): the desktop event loop emits it with the
/// player state snapshot; tests inject it to stand in for that restart.
pub fn restart_state(
    key: &SessionKey,
    phase: mypikpak_domain::playback::PlaybackPhase,
    duration_ms: u64,
) -> PlaybackEvent {
    PlaybackEvent {
        session: key.clone(),
        kind: mypikpak_domain::playback::PlaybackEventKind::StateChanged,
        state: Some(mypikpak_domain::playback::PlaybackState {
            phase,
            position_ms: 0,
            duration_ms,
            ..mypikpak_domain::playback::PlaybackState::default()
        }),
        position_ms: Some(0),
        tracks: None,
        film: None,
    }
}

pub fn descriptor() -> MediaDescriptor {
    MediaDescriptor {
        duration_ms: 60_000,
        variants: Vec::new(),
    }
}
