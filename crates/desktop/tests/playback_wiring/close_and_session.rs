use std::sync::Arc;

use mypikpak_core::playback::{MediaBytes, MediaContent, PinFuture};
use mypikpak_desktop::windows::{self, viewer::ViewerWindows};
use mypikpak_domain::{error::DomainError, playback::EntryId};
use mypikpak_provider_fake::playback::PlaybackScenario;
use tokio::sync::{Notify, oneshot};

use super::kit::*;
use crate::ipc_common::*;

#[test]
fn window_destroy_closes_session_handles_and_streams() {
    scenario(async {
        let (app, mut frames, session_id, fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let state = app.state::<AppState>();

        // Video session: window destroy releases the controller exactly once and closes streams.
        let v_opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let v_win_id = v_opened["windowId"].as_str().unwrap().to_owned();
        let v_viewer = window(&app, &v_win_id);
        invoke(
            &v_viewer,
            "playback_event",
            json!({ "input": { "playbackId": v_opened["playbackId"], "windowId": v_win_id, "generation": 1, "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:1" }),
        )
        .await
        .unwrap();
        assert!(state.playback.has_window(&v_win_id));
        windows::viewer::on_window_destroyed_async(app.handle(), &v_win_id).await;
        assert!(!state.playback.has_window(&v_win_id));
        assert_eq!(fake_pb.counts().release, 1);
        assert!(frames.try_recv().is_err());

        // Image session: window destroy clears handles and streams without calling controller.
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let win_id = opened["windowId"].as_str().unwrap().to_owned();
        let viewer = window(&app, &win_id);
        let img = invoke(
            &viewer,
            "playback_read_image",
            json!({ "input": { "playbackId": opened["playbackId"], "windowId": win_id, "generation": 1, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        let url = img["url"].as_str().unwrap().to_owned();
        invoke(
            &viewer,
            "playback_event",
            json!({ "input": { "playbackId": opened["playbackId"], "windowId": win_id, "generation": 1, "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:2" }),
        )
        .await
        .unwrap();
        assert_eq!(state.media_handles.len(), 1);
        assert!(state.playback.has_window(&win_id));

        windows::viewer::on_window_destroyed_async(app.handle(), &win_id).await;

        assert!(!state.playback.has_window(&win_id));
        assert_eq!(state.media_handles.len(), 0);
        assert!(!state.media_handles.release_by_url(&url, &win_id));
        assert_eq!(fake_pb.counts().release, 1);
        assert!(frames.try_recv().is_err());
    });
}

#[test]
fn read_image_orphaned_by_window_destroy_removes_handle() {
    struct PausedMedia {
        entered: Notify,
        release: tokio::sync::Mutex<Option<oneshot::Receiver<()>>>,
    }
    impl MediaContent for PausedMedia {
        fn image<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            Box::pin(async move {
                self.entered.notify_one();
                if let Some(rx) = self.release.lock().await.take() {
                    let _ = rx.await;
                }
                Ok(MediaBytes {
                    bytes: b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec(),
                    mime: "image/png".to_owned(),
                })
            })
        }
        fn thumbnail<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            Box::pin(async { Err(DomainError::DriveNotFound) })
        }
    }

    scenario(async {
        let (tx, rx) = oneshot::channel();
        let paused = Arc::new(PausedMedia {
            entered: Notify::new(),
            release: tokio::sync::Mutex::new(Some(rx)),
        });
        let (app, _frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app_with_media(PlaybackScenario::ImageOk, Some(paused.clone())).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let win_id = opened["windowId"].as_str().unwrap().to_owned();
        let viewer = window(&app, &win_id);

        let resp = request(
            &viewer,
            "playback_read_image",
            json!({ "input": { "playbackId": opened["playbackId"], "windowId": win_id, "generation": 1, "expectedSessionId": session_id } }),
        );
        paused.entered.notified().await;
        windows::viewer::on_window_destroyed_async(app.handle(), &win_id).await;
        let _ = tx.send(());

        let err = resp
            .await
            .unwrap()
            .expect_err("destroyed window must reject");
        assert_eq!(err["code"], "stale_session");
        assert_eq!(app.state::<AppState>().media_handles.len(), 0);

        // Also exercise the post-insert re-check directly (MD-04): inserting for a
        // closed session removes the handle instead of leaving an orphan.
        let orphan_key = mypikpak_domain::playback::SessionKey {
            playback_id: mypikpak_domain::playback::PlaybackId(
                opened["playbackId"].as_str().unwrap().into(),
            ),
            window_label: mypikpak_domain::playback::WindowLabel(win_id.clone()),
            generation: 1,
        };
        let post_err = mypikpak_desktop::commands::playback::insert_fenced_media_handle(
            &app.state::<AppState>(),
            &win_id,
            &orphan_key,
            &session_id,
            b"\x89PNG\r\n\x1a\n".to_vec(),
            "image/png".to_owned(),
            "playback_read_image",
        )
        .expect_err("post-insert re-check must reject");
        assert_eq!(post_err.code, "stale_session");
        assert_eq!(app.state::<AppState>().media_handles.len(), 0);
    });
}

#[test]
fn logout_closes_every_viewer_and_releases_once() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::CrossWindowOwnership).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        let a = open_viewer(&workspace, &session_id, "demo-video").await;
        let b = open_viewer(&workspace, &session_id, "demo-video-2").await;
        let c = open_viewer(&workspace, &session_id, "demo-image").await;
        let win_c = window(&app, c["windowId"].as_str().unwrap());
        let _ = invoke(
            &win_c,
            "playback_read_image",
            json!({ "input": { "playbackId": c["playbackId"], "windowId": c["windowId"], "generation": 1, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();

        invoke(
            &workspace,
            "session_logout",
            json!({ "input": { "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();

        let state = app.state::<AppState>();
        assert!(!state.playback.has_window(a["windowId"].as_str().unwrap()));
        assert!(!state.playback.has_window(b["windowId"].as_str().unwrap()));
        assert!(!state.playback.has_window(c["windowId"].as_str().unwrap()));
        assert!(!viewer_windows.exists(a["windowId"].as_str().unwrap()));
        assert!(!viewer_windows.exists(b["windowId"].as_str().unwrap()));
        assert!(!viewer_windows.exists(c["windowId"].as_str().unwrap()));
        assert_eq!(state.media_handles.len(), 0);
        assert_eq!(fake_pb.counts().release, 2);
    });
}

#[test]
fn repeated_commit_of_the_same_session_keeps_viewers_and_subscriptions() {
    scenario(async {
        let (app, mut frames, session_id, fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        invoke(
            &workspace,
            "workspace_feedback",
            json!({ "input": { "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:70" }),
        )
        .await
        .unwrap();

        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let win_id = opened["windowId"].as_str().unwrap().to_owned();
        let viewer = window(&app, &win_id);

        // Repeated commit of the same login session must keep viewer, handles, and feedback.
        app.state::<AppState>()
            .sync_playback_login_session(Some(&session_id))
            .await;

        assert!(viewer_windows.exists(&win_id));
        assert!(app.state::<AppState>().playback.has_window(&win_id));
        assert_eq!(fake_pb.counts().release, 0);

        let res = invoke(
            &viewer,
            "playback_request_host_action",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": win_id,
                    "generation": 1,
                    "action": "star",
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(res["accepted"], true);
        let (_lbl, _idx, body) = frame(&mut frames, 70).await;
        assert_eq!(body["action"], "star");
    });
}

#[test]
fn new_session_clears_only_foreign_state() {
    scenario(async {
        let (app, _frames, session_a, fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::CrossWindowOwnership).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened_v = open_viewer(&workspace, &session_a, "demo-video").await;
        let win_v = opened_v["windowId"].as_str().unwrap().to_owned();
        let opened_a = open_viewer(&workspace, &session_a, "demo-image").await;
        let win_a = opened_a["windowId"].as_str().unwrap().to_owned();
        let viewer_a = window(&app, &win_a);
        let _ = invoke(
            &viewer_a,
            "playback_read_image",
            json!({ "input": { "playbackId": opened_a["playbackId"], "windowId": win_a, "generation": 1, "expectedSessionId": session_a } }),
        )
        .await
        .unwrap();
        assert_eq!(app.state::<AppState>().media_handles.len(), 1);

        // Syncing to a foreign session closes both viewers and clears handles, releasing only the video.
        app.state::<AppState>()
            .sync_playback_login_session(Some("foreign-session-b"))
            .await;
        assert!(!viewer_windows.exists(&win_v));
        assert!(!viewer_windows.exists(&win_a));
        assert!(!app.state::<AppState>().playback.has_window(&win_v));
        assert!(!app.state::<AppState>().playback.has_window(&win_a));
        assert_eq!(app.state::<AppState>().media_handles.len(), 0);
        assert_eq!(fake_pb.counts().release, 1);
    });
}

#[test]
fn close_window_closes_only_the_caller() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::CrossWindowOwnership).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        let opened_a = open_viewer(&workspace, &session_id, "demo-image").await;
        let opened_b = open_viewer(&workspace, &session_id, "demo-image-2").await;
        let label_a = opened_a["windowId"].as_str().unwrap().to_owned();
        let label_b = opened_b["windowId"].as_str().unwrap().to_owned();
        let win_a = window(&app, &label_a);

        let res = invoke(&win_a, "playback_close_window", json!({}))
            .await
            .unwrap();
        assert_eq!(res, json!({ "closed": true }));

        let state = app.state::<AppState>();
        assert!(!state.playback.has_window(&label_a));
        assert_eq!(viewer_windows.hidden.lock().unwrap().as_slice(), &[label_a]);

        assert!(viewer_windows.exists(&label_b));
        assert!(state.playback.has_window(&label_b));
    });
}

#[test]
fn close_window_releases_session_handles_and_streams_once() {
    scenario(async {
        let (app, mut frames, session_id, fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let label = opened["windowId"].as_str().unwrap().to_owned();
        let win = window(&app, &label);

        let read_res = invoke(
            &win,
            "playback_read_image",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": label,
                    "generation": 1,
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        let handle = read_res["url"]
            .as_str()
            .unwrap()
            .rsplit('/')
            .next()
            .unwrap()
            .to_owned();

        invoke(
            &win,
            "playback_event",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": label,
                    "generation": 1,
                    "expectedSessionId": session_id
                },
                "onEvent": "__CHANNEL__:71"
            }),
        )
        .await
        .unwrap();

        let state = app.state::<AppState>();
        // Video session: close releases controller once and second close is idempotent.
        let v_opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let v_label = v_opened["windowId"].as_str().unwrap().to_owned();
        let v_win = window(&app, &v_label);
        invoke(
            &v_win,
            "playback_event",
            json!({
                "input": {
                    "playbackId": v_opened["playbackId"],
                    "windowId": v_label,
                    "generation": 1,
                    "expectedSessionId": session_id
                },
                "onEvent": "__CHANNEL__:70"
            }),
        )
        .await
        .unwrap();
        let v_res = invoke(&v_win, "playback_close_window", json!({}))
            .await
            .unwrap();
        assert_eq!(v_res, json!({ "closed": true }));
        assert_eq!(fake_pb.counts().release, 1);
        assert!(!state.playback.has_window(&v_label));
        let v_res2 = invoke(&v_win, "playback_close_window", json!({}))
            .await
            .unwrap();
        assert_eq!(v_res2, json!({ "closed": true }));
        assert_eq!(fake_pb.counts().release, 1);
        assert!(frames.try_recv().is_err());

        // Image session: close clears handles and streams with zero controller releases.
        assert!(
            state
                .media_handles
                .get_for_window(&handle, &label)
                .is_some()
        );

        let res = invoke(&win, "playback_close_window", json!({}))
            .await
            .unwrap();
        assert_eq!(res, json!({ "closed": true }));
        assert_eq!(fake_pb.counts().release, 1);
        assert!(
            state
                .media_handles
                .get_for_window(&handle, &label)
                .is_none()
        );
        assert!(!state.playback.has_window(&label));
        assert!(viewer_windows.closed.lock().unwrap().is_empty());
        assert_eq!(
            viewer_windows.hidden.lock().unwrap().as_slice(),
            &[v_label.clone(), v_label, label]
        );

        // Calling close_window a second time is idempotent and does not double-release.
        let res2 = invoke(&win, "playback_close_window", json!({}))
            .await
            .unwrap();
        assert_eq!(res2, json!({ "closed": true }));
        assert_eq!(fake_pb.counts().release, 1);
        assert!(frames.try_recv().is_err());
    });
}
