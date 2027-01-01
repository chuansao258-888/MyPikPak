//! SAI-R7: `SubtitleView` over `PlaybackService`. Keeps only per-session
//! display state (run key, grant id, claim generation) and resolves live
//! sessions through `PlaybackService::open_session_for`.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, Weak},
};

use mypikpak_core::{
    playback::{
        PinFuture, PlaybackObserver, PlaybackService, SubtitleSource,
        subtitle_ai::{RunKey, ports::SubtitleView},
    },
    sync::lock,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{MediaEntryRef, PlaybackId, SessionKey, SubtitleFormat},
};

pub const AI_SUBTITLE_FILE_NAME: &str = "AI 字幕";

#[derive(Clone, Debug, PartialEq, Eq)]
struct ShownRun {
    run_key: RunKey,
    grant_id: String,
    generation: u64,
    attached: bool,
}

/// Bridges `SubtitleAiService` back to `PlaybackService` without a reference
/// cycle (`PlaybackService` holds `SubtitleAiService` as its observer).
#[derive(Default)]
pub struct PlayerSubtitleView {
    playback: OnceLock<Weak<PlaybackService>>,
    shown: Mutex<HashMap<PlaybackId, ShownRun>>,
}

impl PlayerSubtitleView {
    pub fn new() -> Self {
        Self::default()
    }

    /// Connect the owning `PlaybackService` once after both services are built.
    pub fn attach_playback(&self, playback: &Arc<PlaybackService>) {
        let _ = self.playback.set(Arc::downgrade(playback));
    }

    /// SAI-R7: claim the user's subtitle choice at the press for `run_key` on
    /// `key`. Allocates a grant id through the id entry point (one per session
    /// and run) and records the claim generation so `show` attaches only while
    /// it still holds.
    // reuse-ignore: wraps claim_ai_subtitle with per-session grant id and shown-run state.
    pub async fn claim(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        run_key: RunKey,
    ) -> Result<u64, DomainError> {
        let Some(playback) = self.playback() else {
            return Err(DomainError::SubtitleUnavailable);
        };
        let matches_session = || {
            playback
                .verify_session_active(key, expected_session_id)
                .is_ok()
                && playback.window_account(&key.window_label.0).as_deref()
                    == Some(run_key.account.as_str())
                && playback.window_entry_id(&key.window_label.0).as_deref()
                    == Some(run_key.entry.0.as_str())
        };
        if !matches_session() {
            return Err(DomainError::SubtitleUnavailable);
        }
        let generation = playback.claim_ai_subtitle(key, expected_session_id).await?;
        let mut shown = lock(&self.shown);
        if !matches_session() {
            return Err(DomainError::SubtitleUnavailable);
        }
        if shown
            .get(&key.playback_id)
            .is_some_and(|entry| entry.generation > generation)
        {
            return Err(DomainError::SubtitleUnavailable);
        }
        let grant_id = shown
            .get(&key.playback_id)
            .filter(|entry| entry.run_key == run_key)
            .map(|entry| entry.grant_id.clone())
            .unwrap_or_else(|| playback.new_ai_subtitle_grant_id());
        shown.insert(
            key.playback_id.clone(),
            ShownRun {
                run_key,
                grant_id,
                generation,
                attached: false,
            },
        );
        Ok(generation)
    }

    /// Remove the display entry of a closed player session.
    pub fn remove_session(&self, playback_id: &PlaybackId) {
        lock(&self.shown).remove(playback_id);
    }

    /// Whether this player session still holds a claimed AI subtitle.
    #[cfg(test)]
    pub fn holds_session(&self, playback_id: &PlaybackId) -> bool {
        lock(&self.shown).contains_key(playback_id)
    }

    fn playback(&self) -> Option<Arc<PlaybackService>> {
        self.playback.get().and_then(Weak::upgrade)
    }
}

/// Forwards playback events to the run service and removes closed view state.
pub struct PlayerSubtitleObserver {
    view: Arc<PlayerSubtitleView>,
    observer: Arc<dyn PlaybackObserver>,
}

impl PlayerSubtitleObserver {
    pub fn new(view: Arc<PlayerSubtitleView>, observer: Arc<dyn PlaybackObserver>) -> Self {
        Self { view, observer }
    }
}

impl PlaybackObserver for PlayerSubtitleObserver {
    fn opened(&self, key: &SessionKey, entry: &MediaEntryRef) {
        self.observer.opened(key, entry);
    }
    fn generation_changed(&self, key: &SessionKey, entry: &MediaEntryRef) {
        self.observer.generation_changed(key, entry);
    }
    fn position(&self, key: &SessionKey, entry: &MediaEntryRef, position_ms: u64) {
        self.observer.position(key, entry, position_ms);
    }
    fn buffering(&self, key: &SessionKey, entry: &MediaEntryRef, active: bool) {
        self.observer.buffering(key, entry, active);
    }
    fn closed(&self, key: &SessionKey, entry: &MediaEntryRef) {
        self.view.remove_session(&key.playback_id);
        self.observer.closed(key, entry);
    }
}

impl SubtitleView for PlayerSubtitleView {
    fn show<'a>(
        &'a self,
        key: &'a RunKey,
        srt_text: &'a str,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async move {
            let Some(playback) = self.playback() else {
                return Ok(());
            };
            let Some((session_key, login_session)) =
                playback.open_session_for(&key.account, &key.entry)
            else {
                return Ok(());
            };
            let entry = {
                let shown = lock(&self.shown);
                shown
                    .get(&session_key.playback_id)
                    .filter(|entry| entry.run_key == *key)
                    .cloned()
            };
            let Some(entry) = entry else {
                return Ok(());
            };
            if !entry.attached {
                let source = SubtitleSource {
                    grant_id: entry.grant_id.clone(),
                    file_name: AI_SUBTITLE_FILE_NAME.to_owned(),
                    format: SubtitleFormat::Srt,
                    text: srt_text.to_owned(),
                };
                playback
                    .attach_ai_subtitle(&session_key, &login_session, source, entry.generation)
                    .await?;
                let mut shown = lock(&self.shown);
                if let Some(current) = shown.get_mut(&session_key.playback_id)
                    && current.grant_id == entry.grant_id
                    && current.generation == entry.generation
                {
                    current.attached = true;
                }
                return Ok(());
            }
            playback
                .update_ai_subtitle(
                    &session_key,
                    &login_session,
                    &entry.grant_id,
                    srt_text.to_owned(),
                )
                .await
        })
    }

    fn note_upload<'a>(
        &'a self,
        key: &'a RunKey,
        file: &'a mypikpak_domain::playback::EntryId,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async move {
            let Some(playback) = self.playback() else {
                return Ok(());
            };
            playback
                .remember_ai_upload(&key.account, &key.entry, file)
                .await;
            Ok(())
        })
    }
}

/// Playback ports used by the view tests and the assembly tests.
#[cfg(any(debug_assertions, feature = "dev-fake"))]
#[cfg(test)]
pub(crate) mod playback_doubles {
    use super::*;
    use mypikpak_core::playback::{
        DefaultAppOpener, FilmSource, HostActionSink, MediaDescriptor, MediaSessionController,
        MediaStart, PlaybackRemote, SiblingsPage, SoundLink,
    };
    use mypikpak_domain::playback::{
        EntryId, MediaCategory, MediaVariant, PlaybackRate, StreamGrant, TrackKind, VariantLabel,
        ViewerHostAction,
    };

    pub(crate) struct StubRemote;
    impl PlaybackRemote for StubRemote {
        fn sound_link<'a>(
            &'a self,
            _: &'a str,
            _: &'a EntryId,
        ) -> PinFuture<'a, Result<SoundLink, DomainError>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn resolve<'a>(
            &'a self,
            _: &'a str,
            _: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
            Box::pin(async {
                Ok(MediaDescriptor {
                    duration_ms: 60_000,
                    variants: vec![MediaVariant {
                        variant_id: "original".into(),
                        label: VariantLabel::Original,
                        selectable: true,
                    }],
                })
            })
        }
        fn refresh<'a>(
            &'a self,
            _: &'a str,
            _: &'a EntryId,
            _: &'a str,
        ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
            Box::pin(async { Ok(StreamGrant::new("grant-test".into())) })
        }
    }

    pub(crate) struct StubFilms;
    impl FilmSource for StubFilms {
        fn entry<'a>(
            &'a self,
            _: &'a str,
            entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaEntryRef, DomainError>> {
            let entry = entry.clone();
            Box::pin(async move {
                Ok(MediaEntryRef {
                    width: None,
                    height: None,
                    entry_id: entry.clone(),
                    entry_name: format!("video-{}.mp4", entry.0),
                    category: MediaCategory::Video,
                    parent_id: None,
                    size_bytes: None,
                    modified_at: None,
                })
            })
        }
        fn siblings<'a>(
            &'a self,
            _: &'a str,
            _: Option<&'a EntryId>,
            _: MediaCategory,
            _: Option<&'a str>,
        ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
            Box::pin(async {
                Ok(SiblingsPage {
                    items: Vec::new(),
                    next_cursor: None,
                })
            })
        }
    }

    #[derive(Default)]
    pub(crate) struct StubController {
        pub(crate) loaded: Mutex<Vec<SubtitleSource>>,
        pub(crate) updated: Mutex<Vec<(String, String)>>,
    }
    impl MediaSessionController for StubController {
        fn start<'a>(
            &'a self,
            _: &'a SessionKey,
            _: MediaStart,
        ) -> PinFuture<'a, Result<(), DomainError>> {
            Box::pin(async { Ok(()) })
        }
        fn play<'a>(&'a self, _: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
            Box::pin(async { Ok(()) })
        }
        fn pause<'a>(&'a self, _: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
            Box::pin(async { Ok(()) })
        }
        fn seek<'a>(&'a self, _: &'a SessionKey, _: u64) -> PinFuture<'a, Result<(), DomainError>> {
            Box::pin(async { Ok(()) })
        }
        fn set_rate<'a>(
            &'a self,
            _: &'a SessionKey,
            _: PlaybackRate,
        ) -> PinFuture<'a, Result<(), DomainError>> {
            Box::pin(async { Ok(()) })
        }
        fn set_volume<'a>(
            &'a self,
            _: &'a SessionKey,
            _: u8,
            _: bool,
        ) -> PinFuture<'a, Result<(), DomainError>> {
            Box::pin(async { Ok(()) })
        }
        fn select_track<'a>(
            &'a self,
            _: &'a SessionKey,
            _: TrackKind,
            _: Option<&'a str>,
        ) -> PinFuture<'a, Result<(), DomainError>> {
            Box::pin(async { Ok(()) })
        }
        fn load_subtitle<'a>(
            &'a self,
            _: &'a SessionKey,
            source: SubtitleSource,
        ) -> PinFuture<'a, Result<(), DomainError>> {
            lock(&self.loaded).push(source);
            Box::pin(async { Ok(()) })
        }
        fn update_subtitle<'a>(
            &'a self,
            _: &'a SessionKey,
            grant: &'a str,
            text: &'a str,
        ) -> PinFuture<'a, Result<(), DomainError>> {
            lock(&self.updated).push((grant.to_owned(), text.to_owned()));
            Box::pin(async { Ok(()) })
        }
        fn switch_variant<'a>(
            &'a self,
            _: &'a SessionKey,
            _: MediaStart,
        ) -> PinFuture<'a, Result<(), DomainError>> {
            Box::pin(async { Ok(()) })
        }
        fn release_once<'a>(&'a self, _: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
            Box::pin(async { Ok(()) })
        }
    }

    pub(crate) struct StubOpener;
    impl DefaultAppOpener for StubOpener {
        fn open<'a>(&'a self, _: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>> {
            Box::pin(async { Ok(()) })
        }
    }

    pub(crate) struct StubHost;
    impl HostActionSink for StubHost {
        fn request<'a>(
            &'a self,
            _: &'a ViewerHostAction,
            _: &'a MediaEntryRef,
            _: &'a SessionKey,
        ) -> PinFuture<'a, Result<bool, DomainError>> {
            Box::pin(async { Ok(true) })
        }
    }
}

#[cfg(any(debug_assertions, feature = "dev-fake"))]
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::playback_doubles::{StubController, StubFilms, StubHost, StubOpener, StubRemote};
    use super::*;
    use crate::platform::credentials::FakeCredentialStore;
    use mypikpak_core::{
        capability::{AdapterKind, CapabilityService},
        playback::{HistoryService, PlaybackClock, subtitle_ai::LanguageCode},
        session::SessionService,
    };
    use mypikpak_domain::playback::{
        EntryId, MediaTrack, PlaybackEvent, PlaybackEventKind, PlaybackPhase, PlaybackState,
        TrackKind,
    };
    #[cfg(any(debug_assertions, feature = "dev-fake"))]
    use mypikpak_provider_fake::auth::{Account, FakeAuth as SyntheticAuth};

    const TEST_ACCOUNT: &str = "synthetic-a";

    struct StubClock;
    impl PlaybackClock for StubClock {
        fn now_ms(&self) -> i64 {
            1_700_000_000_000
        }
    }

    struct Harness {
        playback: Arc<PlaybackService>,
        controller: Arc<StubController>,
        view: Arc<PlayerSubtitleView>,
        session_id: String,
    }

    impl Harness {
        async fn new() -> Self {
            let catalog = include_str!("../../../../../specs/providers/pikpak/catalog.json");
            let cap = Arc::new(
                CapabilityService::new(
                    catalog,
                    &[
                        ("auth.session.login", AdapterKind::Fake),
                        ("media.stream.resolve", AdapterKind::Fake),
                        ("media.stream.refresh", AdapterKind::Fake),
                    ],
                )
                .unwrap(),
            );
            let cred = Account::A.credential();
            let sess = Arc::new(SessionService::new(
                "sai-r7-view".into(),
                cap.clone(),
                Some(Arc::new(SyntheticAuth::default())),
                Arc::new(FakeCredentialStore::new(Some(cred))),
            ));
            let session_id = sess
                .restore_or_get_session()
                .await
                .unwrap()
                .session
                .unwrap()
                .session_id;
            let history = Arc::new(HistoryService::new(
                Arc::new(StubClock),
                Arc::new(|| Some("tok".into())),
                sess.clone(),
            ));
            let controller = Arc::new(StubController::default());
            let view = Arc::new(PlayerSubtitleView::new());
            let observer = Arc::new(PlayerSubtitleObserver::new(
                view.clone(),
                Arc::new(mypikpak_core::playback::NoopPlaybackObserver),
            ));
            let playback = Arc::new(
                PlaybackService::new(
                    cap,
                    sess,
                    Arc::new(StubRemote),
                    Arc::new(StubFilms),
                    controller.clone(),
                    history,
                    Arc::new(StubOpener),
                    Arc::new(StubHost),
                )
                .with_observer(observer),
            );
            view.attach_playback(&playback);
            Self {
                playback,
                controller,
                view,
                session_id,
            }
        }
    }

    fn run_key(entry: &str) -> RunKey {
        RunKey {
            account: TEST_ACCOUNT.into(),
            entry: EntryId(entry.into()),
            target: LanguageCode::parse("zh").unwrap(),
        }
    }

    #[tokio::test]
    async fn sai_r7_the_press_claims_the_choice_and_the_first_line_attaches() {
        let h = Harness::new().await;
        let opened = h
            .playback
            .open(&h.session_id, "viewer", EntryId("v1".into()))
            .await
            .unwrap();
        let rk = run_key("v1");
        h.view
            .claim(&opened.key, &h.session_id, rk.clone())
            .await
            .unwrap();

        h.view
            .show(&rk, "1\n00:00:00,000 --> 00:00:02,000\nfirst\n")
            .await
            .unwrap();
        let (grant_id, loaded_name, loaded_format) = {
            let loaded = lock(&h.controller.loaded);
            assert_eq!(loaded.len(), 1);
            (
                loaded[0].grant_id.clone(),
                loaded[0].file_name.clone(),
                loaded[0].format,
            )
        };
        assert_eq!(loaded_name, AI_SUBTITLE_FILE_NAME);
        assert_eq!(loaded_format, SubtitleFormat::Srt);
        assert_eq!(
            h.playback
                .bootstrap("viewer")
                .unwrap()
                .opened
                .state
                .subtitle_track
                .as_deref(),
            Some(grant_id.as_str())
        );

        h.view
            .show(&rk, "1\n00:00:00,000 --> 00:00:02,000\nsecond\n")
            .await
            .unwrap();
        assert_eq!(lock(&h.controller.loaded).len(), 1);
        assert_eq!(
            lock(&h.controller.updated).as_slice(),
            &[(
                grant_id,
                "1\n00:00:00,000 --> 00:00:02,000\nsecond\n".to_owned()
            )]
        );
    }

    #[tokio::test]
    async fn sai_r7_a_choice_made_before_the_first_line_wins() {
        let h = Harness::new().await;
        let opened = h
            .playback
            .open(&h.session_id, "viewer", EntryId("v1".into()))
            .await
            .unwrap();
        h.playback.apply_media_event_sync(PlaybackEvent {
            session: opened.key.clone(),
            kind: PlaybackEventKind::TracksChanged,
            state: Some(PlaybackState {
                phase: PlaybackPhase::Playing,
                tracks: vec![MediaTrack {
                    track_id: "sub-eng".into(),
                    kind: TrackKind::Subtitle,
                    label: "English".into(),
                    language: Some("en".into()),
                    embedded: true,
                    ff_index: None,
                    forced: false,
                }],
                ..Default::default()
            }),
            position_ms: None,
            tracks: None,
            film: None,
        });
        let rk = run_key("v1");
        h.view
            .claim(&opened.key, &h.session_id, rk.clone())
            .await
            .unwrap();
        h.playback
            .select_track(
                &opened.key,
                &h.session_id,
                TrackKind::Subtitle,
                Some("sub-eng".into()),
            )
            .await
            .unwrap();

        let err = h.view.show(&rk, "first").await.unwrap_err();
        assert_eq!(err, DomainError::SubtitleUnavailable);
        assert!(lock(&h.controller.loaded).is_empty());
        assert_eq!(
            h.playback
                .bootstrap("viewer")
                .unwrap()
                .opened
                .state
                .subtitle_track
                .as_deref(),
            Some("sub-eng")
        );
    }

    #[tokio::test]
    async fn sai_r7_off_before_the_first_line_stays_off() {
        let h = Harness::new().await;
        let opened = h
            .playback
            .open(&h.session_id, "viewer", EntryId("v1".into()))
            .await
            .unwrap();
        let rk = run_key("v1");
        h.view
            .claim(&opened.key, &h.session_id, rk.clone())
            .await
            .unwrap();
        h.playback
            .select_track(&opened.key, &h.session_id, TrackKind::Subtitle, None)
            .await
            .unwrap();

        let err = h.view.show(&rk, "first").await.unwrap_err();
        assert_eq!(err, DomainError::SubtitleUnavailable);
        assert!(lock(&h.controller.loaded).is_empty());
        assert_eq!(
            h.playback
                .bootstrap("viewer")
                .unwrap()
                .opened
                .state
                .subtitle_track,
            None
        );
    }

    #[tokio::test]
    async fn sai_r7_lines_without_an_open_player_are_no_error() {
        let h = Harness::new().await;
        let rk = run_key("v1");
        h.view.show(&rk, "first").await.unwrap();
        assert!(lock(&h.controller.loaded).is_empty());
        assert!(lock(&h.controller.updated).is_empty());

        let opened = h
            .playback
            .open(&h.session_id, "viewer", EntryId("v1".into()))
            .await
            .unwrap();
        h.view
            .claim(&opened.key, &h.session_id, rk.clone())
            .await
            .unwrap();
        assert!(lock(&h.view.shown).contains_key(&opened.key.playback_id));
        h.playback.close_window("viewer").await;
        assert!(!lock(&h.view.shown).contains_key(&opened.key.playback_id));
        h.view.show(&rk, "after close").await.unwrap();
        assert!(lock(&h.controller.loaded).is_empty());
    }
}
