mod playback_common;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    playback::{
        HistoryService, PlayHistoryRemote, PlaybackService, STREAM_REFRESH_OPERATION,
        STREAM_RESOLVE_OPERATION, SUBTITLE_FETCH_OPERATION, ports::PlaybackClock,
    },
    session::SessionService,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{HistoryClearScope, MediaCategory, ServerPlayEvent, ServerPlayPage},
};
use playback_common::{Harness, counting_token_source, entry};

#[derive(Default)]
struct RemoteState {
    events: Mutex<Vec<ServerPlayEvent>>,
    calls: AtomicUsize,
    report_calls: Mutex<Vec<(String, u64, u64)>>,
}
#[derive(Clone, Default)]
struct Remote(Arc<RemoteState>);

impl PlayHistoryRemote for Remote {
    fn list_play<'a>(
        &'a self,
        token: Option<&'a str>,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<ServerPlayPage, DomainError>> {
        self.0.calls.fetch_add(1, Ordering::Relaxed);
        let events = self.0.events.lock().unwrap().clone();
        let offset = token
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        Box::pin(async move {
            Ok(ServerPlayPage {
                events: events.into_iter().skip(offset).take(50).collect(),
                next_page_token: None,
            })
        })
    }
    fn report_play<'a>(
        &'a self,
        file_id: &'a str,
        duration_s: u64,
        position_s: u64,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.0
            .report_calls
            .lock()
            .unwrap()
            .push((file_id.to_owned(), duration_s, position_s));
        Box::pin(async { Ok(()) })
    }
    fn delete_play<'a>(
        &'a self,
        ids: &'a [String],
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.0
            .events
            .lock()
            .unwrap()
            .retain(|event| !ids.contains(&event.event_id));
        Box::pin(async { Ok(()) })
    }
    fn clear_play<'a>(&'a self) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.0.events.lock().unwrap().clear();
        Box::pin(async { Ok(()) })
    }
}

fn event(id: &str, position: u64, duration: u64) -> ServerPlayEvent {
    ServerPlayEvent {
        event_id: format!("event-{id}"),
        file_id: id.into(),
        entry: Some(entry(id, MediaCategory::Video, Some("root"))),
        play_seconds: position,
        play_duration: duration,
        updated_time: "2026-12-06T00:00:00Z".into(),
        thumbnail: None,
        unavailable: false,
    }
}

async fn service(remote: Remote) -> (Harness, Arc<HistoryService>, PlaybackService) {
    let harness = Harness::new().await;
    let history = Arc::new(
        HistoryService::new(
            Arc::clone(&harness.clock) as Arc<dyn PlaybackClock>,
            counting_token_source(),
            Arc::clone(&harness.session) as Arc<SessionService>,
        )
        .with_remote(Arc::new(remote))
        .with_subtitle_choice_store(Some(harness.ports.choices.clone())),
    );
    let capabilities = Arc::new(
        CapabilityService::new(
            include_str!("../../../specs/providers/pikpak/catalog.json"),
            &[
                (STREAM_RESOLVE_OPERATION, AdapterKind::Fake),
                (STREAM_REFRESH_OPERATION, AdapterKind::Fake),
                (SUBTITLE_FETCH_OPERATION, AdapterKind::Fake),
            ],
        )
        .expect("catalog"),
    );
    let ports = Arc::clone(&harness.ports);
    let playback = PlaybackService::new(
        capabilities,
        Arc::clone(&harness.session),
        Arc::clone(&ports) as Arc<dyn mypikpak_core::playback::PlaybackRemote>,
        Arc::clone(&ports) as Arc<dyn mypikpak_core::playback::FilmSource>,
        Arc::clone(&ports) as Arc<dyn mypikpak_core::playback::MediaSessionController>,
        Arc::clone(&history),
        Arc::clone(&ports) as Arc<dyn mypikpak_core::playback::DefaultAppOpener>,
        Arc::clone(&ports) as Arc<dyn mypikpak_core::playback::HostActionSink>,
    );
    (harness, history, playback)
}

async fn open(
    playback: &PlaybackService,
    harness: &Harness,
) -> mypikpak_core::playback::OpenedPlayback {
    tokio::time::timeout(
        Duration::from_secs(5),
        playback.open(
            &harness.session_id,
            "viewer",
            mypikpak_domain::drive::EntryId("v1".into()),
        ),
    )
    .await
    .expect("bounded open")
    .expect("open")
}

#[tokio::test]
async fn hs_03_resume_from_history_event_position() {
    let remote = Remote::default();
    remote.0.events.lock().unwrap().push(event("v1", 12, 120));
    let (harness, _, playback) = service(remote).await;
    assert_eq!(open(&playback, &harness).await.resume_from_ms, Some(12_000));
}

#[tokio::test]
async fn hs_03_resume_from_files_uses_cached_server_position() {
    let remote = Remote::default();
    remote.0.events.lock().unwrap().push(event("v1", 31, 120));
    let (harness, history, playback) = service(remote.clone()).await;
    tokio::time::timeout(
        Duration::from_secs(5),
        history.list_server_page(&harness.session_id, None),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(remote.0.calls.load(Ordering::Relaxed), 1);
    let id = mypikpak_domain::drive::EntryId("v1".into());
    let account = harness
        .session
        .committed_account(&harness.session_id)
        .unwrap();
    let timestamp =
        mypikpak_domain::time::parse_rfc3339_utc_ms(Some("2026-12-06T00:00:00Z")).unwrap();
    assert_eq!(
        history.progress_snapshot(&account, std::slice::from_ref(&id))[&id],
        (31_000, 120_000, timestamp)
    );
    assert!(history.progress_snapshot("other-account", &[id]).is_empty());
    assert_eq!(open(&playback, &harness).await.resume_from_ms, Some(31_000));
    assert_eq!(remote.0.calls.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn hs_03_cache_miss_reads_first_page_once() {
    let remote = Remote::default();
    remote.0.events.lock().unwrap().push(event("v1", 7, 120));
    let (harness, _, playback) = service(remote.clone()).await;
    assert_eq!(open(&playback, &harness).await.resume_from_ms, Some(7_000));
    assert_eq!(remote.0.calls.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn hs_03_miss_after_loaded_first_page_makes_no_request() {
    let remote = Remote::default();
    remote.0.events.lock().unwrap().push(event("v1", 7, 120));
    let (harness, history, _) = service(remote.clone()).await;
    tokio::time::timeout(
        Duration::from_secs(5),
        history.list_server_page(&harness.session_id, None),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(remote.0.calls.load(Ordering::Relaxed), 1);
    assert_eq!(
        tokio::time::timeout(
            Duration::from_secs(5),
            history.resume_position_ms(&harness.session_id, "missing"),
        )
        .await
        .unwrap(),
        None
    );
    assert_eq!(remote.0.calls.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn hs_03_finished_restarts_from_zero() {
    let remote = Remote::default();
    remote.0.events.lock().unwrap().push(event("v1", 119, 120));
    let (harness, _, playback) = service(remote).await;
    assert_eq!(open(&playback, &harness).await.resume_from_ms, None);
}

#[tokio::test]
async fn hs_07_local_history_not_written() {
    let remote = Remote::default();
    let (harness, history, playback) = service(remote.clone()).await;
    let opened = open(&playback, &harness).await;
    tokio::time::timeout(
        Duration::from_secs(5),
        history.report_server_progress(
            &opened.key,
            MediaCategory::Video,
            10_000,
            60_000,
            mypikpak_domain::playback::ProgressReason::Pause,
        ),
    )
    .await
    .expect("bounded report");
    assert_eq!(remote.0.report_calls.lock().unwrap().len(), 1);
    assert_eq!(
        history.resume_position_ms(&harness.session_id, "v1").await,
        Some(10_000)
    );
    assert!(remote.0.events.lock().unwrap().is_empty());
}

#[tokio::test]
async fn hs_04_delete_selected_and_clear_all() {
    let remote = Remote::default();
    remote
        .0
        .events
        .lock()
        .unwrap()
        .extend([event("v1", 3, 100), event("v2", 4, 100)]);
    let (harness, history, _) = service(remote.clone()).await;
    let (token, count) = tokio::time::timeout(
        Duration::from_secs(5),
        history.issue_server_clear_token(
            &harness.session_id,
            HistoryClearScope::Entry(mypikpak_domain::drive::EntryId("v1".into())),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(count, 1);
    let (deleted, _) = tokio::time::timeout(
        Duration::from_secs(5),
        history.clear_server(
            &harness.session_id,
            HistoryClearScope::Entry(mypikpak_domain::drive::EntryId("v1".into())),
            &token,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(deleted, 1);
    let (token, count) = tokio::time::timeout(
        Duration::from_secs(5),
        history.issue_server_clear_token(&harness.session_id, HistoryClearScope::All),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(count, 1);
    let (deleted, _) = tokio::time::timeout(
        Duration::from_secs(5),
        history.clear_server(&harness.session_id, HistoryClearScope::All, &token),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(deleted, 1);
    assert!(remote.0.events.lock().unwrap().is_empty());
}

#[tokio::test]
async fn vwr_b19_history_clear_purges_subtitle_choices_for_the_account() {
    use mypikpak_core::playback::SubtitleChoiceStore;
    use mypikpak_domain::drive::EntryId;
    use playback_common::with_timeout;

    let (harness, history, _) = service(Remote::default()).await;
    let choices = &harness.ports.choices;
    choices.set_choice("account-a", "v1", "off", "");
    choices.set_choice("account-a", "v2", "cloud", "subtitle-2");
    choices.set_choice("account-b", "v1", "off", "");

    for scope in [
        HistoryClearScope::Entry(EntryId("v1".into())),
        HistoryClearScope::All,
    ] {
        let (token, _) = with_timeout(
            "issue history token",
            history.issue_server_clear_token(&harness.session_id, scope.clone()),
        )
        .await
        .unwrap();
        with_timeout(
            "clear history",
            history.clear_server(&harness.session_id, scope.clone(), &token),
        )
        .await
        .unwrap();
        assert!(
            choices
                .get("account-a", &EntryId("v1".into()))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            choices
                .get("account-a", &EntryId("v2".into()))
                .unwrap()
                .is_none(),
            scope == HistoryClearScope::All
        );
        assert!(
            choices
                .get("account-b", &EntryId("v1".into()))
                .unwrap()
                .is_some()
        );
    }
}

fn file_event(event_id: &str, file_id: &str, position: u64, duration: u64) -> ServerPlayEvent {
    ServerPlayEvent {
        event_id: event_id.into(),
        file_id: file_id.into(),
        entry: Some(entry(file_id, MediaCategory::Video, Some("root"))),
        play_seconds: position,
        play_duration: duration,
        updated_time: "2026-12-06T00:00:00Z".into(),
        thumbnail: None,
        unavailable: false,
    }
}

/// TOP-PR-3: deleting a row removes every server event of that file, so an older
/// play event cannot resurrect it after the refresh.
#[tokio::test]
async fn play_history_delete_removes_all_events_of_a_file() {
    let remote = Remote::default();
    remote.0.events.lock().unwrap().extend([
        file_event("ev-1a", "v1", 3, 100),
        file_event("ev-1b", "v1", 40, 100),
        file_event("ev-2", "v2", 5, 100),
    ]);
    let (harness, history, _) = service(remote.clone()).await;
    let (deleted, epoch) = tokio::time::timeout(
        Duration::from_secs(5),
        history.delete_server_entries(&harness.session_id, &["v1".to_owned()]),
    )
    .await
    .expect("bounded delete")
    .expect("delete");
    assert_eq!(deleted, 2);
    assert_eq!(epoch, 1);
    let remaining = remote.0.events.lock().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].file_id, "v2");
    assert_eq!(remaining[0].event_id, "ev-2");
}

/// TOP-PR-9: like the clear path, deleting records marks the matching live playback
/// sessions stale so their progress reports cannot resurrect the rows.
#[tokio::test]
async fn play_history_delete_marks_live_sessions_stale() {
    let remote = Remote::default();
    remote.0.events.lock().unwrap().extend([
        file_event("ev-1", "v1", 10, 100),
        file_event("ev-2", "v2", 10, 100),
    ]);
    let (harness, history, _) = service(remote.clone()).await;
    let deleted_key = mypikpak_domain::playback::SessionKey {
        playback_id: mypikpak_domain::playback::PlaybackId("pb-1".into()),
        window_label: mypikpak_domain::playback::WindowLabel("viewer-1".into()),
        generation: 1,
    };
    let kept_key = mypikpak_domain::playback::SessionKey {
        playback_id: mypikpak_domain::playback::PlaybackId("pb-2".into()),
        window_label: mypikpak_domain::playback::WindowLabel("viewer-2".into()),
        generation: 1,
    };
    history
        .begin_session(deleted_key.clone(), "account-a", "v1")
        .expect("begin v1");
    history
        .begin_session(kept_key.clone(), "account-a", "v2")
        .expect("begin v2");
    tokio::time::timeout(
        Duration::from_secs(5),
        history.delete_server_entries(&harness.session_id, &["v1".to_owned()]),
    )
    .await
    .expect("bounded delete")
    .expect("delete");
    // Stale sessions report nothing; the untouched session still reports.
    tokio::time::timeout(
        Duration::from_secs(5),
        history.report_server_progress(
            &deleted_key,
            MediaCategory::Video,
            20_000,
            60_000,
            mypikpak_domain::playback::ProgressReason::Pause,
        ),
    )
    .await
    .expect("bounded stale report");
    tokio::time::timeout(
        Duration::from_secs(5),
        history.report_server_progress(
            &kept_key,
            MediaCategory::Video,
            25_000,
            60_000,
            mypikpak_domain::playback::ProgressReason::Pause,
        ),
    )
    .await
    .expect("bounded report");
    let reports = remote.0.report_calls.lock().unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].0, "v2");
}
