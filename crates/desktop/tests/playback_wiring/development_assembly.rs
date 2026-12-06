use std::sync::Arc;

use mypikpak_desktop::{
    ipc::export,
    platform::credentials::FakeCredentialStore,
    wiring::{AppState, PlaybackAssembly},
};
use mypikpak_domain::{
    drive::{DriveListQuery, EntryCategory},
    playback::{
        EntryId, FilmQueue, MediaCategory, MediaEntryRef, PlaybackAction, PlaybackEvent,
        PlaybackEventKind, PlaybackPhase,
    },
};
use mypikpak_provider_fake::{
    auth::{Account, FakeAuth},
    drive::{DriveScenario, FakeDrive},
    playback::{FakePlayback, PlaybackScenario},
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use serde_json::json;
use tauri::{
    Manager,
    test::{MockRuntime, mock_builder},
};

use super::kit::RecordingViewerWindows;
use crate::ipc_common::{invoke, scenario, window};

async fn build_development_like_app() -> (
    tauri::App<MockRuntime>,
    String,
    Arc<FakePlayback>,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteTransferStore::open(&dir.path().join("dev-playback.sqlite3")).unwrap();
    let sqlite = Arc::new(db);
    let tree = FakeDrive::new_shared_tree();
    let drive = Arc::new(FakeDrive::with_tree(tree.clone(), DriveScenario::Normal));
    let fake_pb = Arc::new(FakePlayback::with_drive_tree(
        PlaybackScenario::ImageOk,
        tree,
    ));
    let viewer_windows = Arc::new(RecordingViewerWindows::default());
    let state = AppState::with_playback_services(
        "dev-playback-test".into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        Some(drive),
        PlaybackAssembly {
            remote: Some(fake_pb.clone()),
            history_remote: None,
            film_source: Some(fake_pb.clone()),
            controller: Some(fake_pb.clone()),
            media_content: Some(fake_pb.clone()),
            history_store: Some(sqlite),
            opener: Some(fake_pb.clone()),
            host_sink: None,
            viewer_windows: Some(viewer_windows),
            subtitle_picker: Some(fake_pb.clone()),
            subtitle_fetcher: None,
            external_launcher: Some(fake_pb.clone()),
            grant_resolver: None,
            allow_file_in_debug: true,
            controller_events: None,
            proxy_option: None,
        },
    )
    .unwrap();
    let app = mock_builder()
        .manage(state)
        .invoke_handler(export::builder().invoke_handler())
        .build(tauri::generate_context!())
        .unwrap();
    let workspace = window(&app, "workspace");
    let session = invoke(&workspace, "session_get", json!({})).await.unwrap();
    let session_id = session["session"]["sessionId"].as_str().unwrap().to_owned();
    (app, session_id, fake_pb, dir)
}

fn current_item(film: &FilmQueue) -> &MediaEntryRef {
    &film.items[film.index as usize]
}

async fn list_all_root(
    state: &AppState,
    session_id: &str,
) -> Vec<mypikpak_domain::drive::DriveEntry> {
    let mut items = Vec::new();
    let mut cursor = None;
    loop {
        let page = state
            .drive
            .list_directory(
                session_id,
                DriveListQuery {
                    cursor,
                    ..DriveListQuery::default()
                },
            )
            .await
            .expect("drive list");
        items.extend(page.items);
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    items
}

#[test]
fn development_assembly_opens_a_listed_video() {
    scenario(async {
        let (app, session_id, fake_pb, _dir) = build_development_like_app().await;
        let state = app.state::<AppState>();

        let page = state
            .drive
            .list_directory(&session_id, DriveListQuery::default())
            .await
            .expect("drive list");
        let first_video = page
            .items
            .iter()
            .find(|entry| entry.category == EntryCategory::Video)
            .expect("listed video");

        let _opened = state
            .playback
            .open(&session_id, "viewer-1", EntryId(first_video.id.0.clone()))
            .await
            .expect("open listed video");
        state.playback.wait_for_siblings("viewer-1").await;
        let opened = state
            .playback
            .bootstrap("viewer-1")
            .expect("bootstrap")
            .opened;
        assert_eq!(opened.state.phase, PlaybackPhase::Loading);
        // M8-R96 A (M8-R98b F1): the session's first player reports `Loading`
        // until its first PLAYBACK_RESTART arrives as the controller's
        // `StateChanged`.
        let started = mypikpak_domain::playback::PlaybackState {
            phase: PlaybackPhase::Playing,
            ..opened.state.clone()
        };
        state
            .playback
            .on_media_event(PlaybackEvent {
                session: opened.key.clone(),
                kind: PlaybackEventKind::StateChanged,
                state: Some(started),
                position_ms: None,
                tracks: None,
                film: None,
            })
            .await;
        let opened = state
            .playback
            .bootstrap("viewer-1")
            .expect("bootstrap")
            .opened;
        assert_eq!(opened.state.phase, PlaybackPhase::Playing);
        assert_eq!(current_item(&opened.film).entry_id.0, first_video.id.0);
        assert_eq!(current_item(&opened.film).category, MediaCategory::Video);
        assert!(opened.film.items.len() >= 2);
        assert_eq!(fake_pb.counts().start, 1);

        let initial_id = current_item(&opened.film).entry_id.clone();
        let next = state
            .playback
            .control(&opened.key, &session_id, PlaybackAction::StepNext)
            .await
            .expect("step next");
        assert!(
            next.film
                .items
                .iter()
                .all(|item| item.category == MediaCategory::Video && item.parent_id.is_none())
        );
        let next_id = current_item(&next.film).entry_id.clone();
        assert_ne!(next_id, initial_id);

        let prev = state
            .playback
            .control(&next.key, &session_id, PlaybackAction::StepPrev)
            .await
            .expect("step previous");
        assert_eq!(current_item(&prev.film).entry_id, initial_id);
    });
}

#[test]
fn development_assembly_opens_a_listed_image() {
    scenario(async {
        let (app, session_id, fake_pb, _dir) = build_development_like_app().await;
        let state = app.state::<AppState>();

        let items = list_all_root(&state, &session_id).await;
        let first_image = items
            .iter()
            .find(|entry| entry.category == EntryCategory::Image)
            .expect("listed image");

        let opened = state
            .playback
            .open(&session_id, "viewer-2", EntryId(first_image.id.0.clone()))
            .await
            .expect("open listed image");
        assert_eq!(opened.state.phase, PlaybackPhase::Playing);
        assert_eq!(current_item(&opened.film).entry_id.0, first_image.id.0);
        assert_eq!(current_item(&opened.film).category, MediaCategory::Image);
        assert_eq!(fake_pb.counts().start, 0);

        let bytes = state
            .playback
            .read_image(&opened.key, &session_id)
            .await
            .expect("read image");
        assert!(!bytes.bytes.is_empty());
        assert_eq!(bytes.mime, "image/png");
    });
}
