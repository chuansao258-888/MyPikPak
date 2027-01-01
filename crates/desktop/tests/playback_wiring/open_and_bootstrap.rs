use mypikpak_desktop::windows::viewer::{VIEWER_MAX_WINDOWS, ViewerWindows};
use mypikpak_provider_fake::playback::PlaybackScenario;

use super::kit::*;
use super::vwr_b17a::wait_until;
use crate::ipc_common::*;

#[test]
fn open_creates_one_window_and_returns_the_session() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let win_id = opened["windowId"].as_str().unwrap();
        assert!(access::is_valid_viewer_label(win_id));
        assert_eq!(opened["generation"], 1);
        assert!(viewer_windows.exists(win_id));
        assert_eq!(viewer_windows.created.lock().unwrap().len(), 1);
        assert_eq!(fake_pb.counts().start, 1);

        let img_opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let img_win = img_opened["windowId"].as_str().unwrap();
        assert!(viewer_windows.exists(img_win));
        assert_eq!(viewer_windows.created.lock().unwrap().len(), 2);
        assert_eq!(fake_pb.counts().start, 1);
    });
}

#[test]
fn window_creation_failure_closes_the_session() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let state = app.state::<AppState>();
        viewer_windows.fail_next();

        let err = invoke(
            &workspace,
            "playback_open",
            json!({ "input": { "entryId": "demo-video", "expectedSessionId": session_id } }),
        )
        .await
        .expect_err("window failure must surface");
        assert_eq!(err["code"], "window_failed");
        assert_eq!(fake_pb.counts().start, 1);
        assert_eq!(fake_pb.counts().release, 1);
        assert!(!viewer_windows.exists("viewer-1"));
        assert!(!state.playback.has_window("viewer-1"));
    });
}

#[test]
fn open_over_viewer_max_windows_returns_too_many_viewers() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        for _ in 0..VIEWER_MAX_WINDOWS {
            let _ = open_viewer(&workspace, &session_id, "demo-image").await;
        }
        assert_eq!(
            viewer_windows.created.lock().unwrap().len(),
            VIEWER_MAX_WINDOWS
        );
        // Each open loads its sibling list in the background; settle all of
        // them so the snapshot only measures the rejected 17th open.
        wait_until(std::time::Duration::from_secs(2), || {
            fake_pb.counts().siblings == VIEWER_MAX_WINDOWS
        })
        .await;
        let before = fake_pb.counts();

        let err = invoke(
            &workspace,
            "playback_open",
            json!({ "input": { "entryId": "demo-image", "expectedSessionId": session_id } }),
        )
        .await
        .expect_err("17th viewer must be rejected");
        assert_eq!(err["code"], "too_many_viewers");
        assert_eq!(fake_pb.counts(), before);
        assert_eq!(
            viewer_windows.created.lock().unwrap().len(),
            VIEWER_MAX_WINDOWS
        );
    });
}

#[test]
fn bootstrap_returns_only_this_windows_session() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::CrossWindowOwnership).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        let opened_a = open_viewer(&workspace, &session_id, "demo-image").await;
        let opened_b = open_viewer(&workspace, &session_id, "demo-image-2").await;
        let win_a = window(&app, opened_a["windowId"].as_str().unwrap());
        let win_b = window(&app, opened_b["windowId"].as_str().unwrap());

        let boot_a = invoke(&win_a, "playback_bootstrap", json!({}))
            .await
            .unwrap();
        assert_eq!(boot_a["opened"]["playbackId"], opened_a["playbackId"]);
        assert_eq!(boot_a["opened"]["windowId"], opened_a["windowId"]);
        assert_eq!(boot_a["expectedSessionId"], session_id);

        let boot_b = invoke(&win_b, "playback_bootstrap", json!({}))
            .await
            .unwrap();
        assert_eq!(boot_b["opened"]["playbackId"], opened_b["playbackId"]);
        assert_ne!(
            boot_a["opened"]["playbackId"],
            boot_b["opened"]["playbackId"]
        );

        // An unbound viewer window gets stale_session.
        let orphan = window(&app, "viewer-999");
        let err = invoke(&orphan, "playback_bootstrap", json!({}))
            .await
            .expect_err("orphan viewer must fail");
        assert_eq!(err["code"], "stale_session");
    });
}

#[test]
fn bootstrap_returns_the_login_session() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());

        let boot = invoke(&viewer, "playback_bootstrap", json!({}))
            .await
            .unwrap();
        assert_eq!(boot["expectedSessionId"], session_id);
        assert_eq!(boot["opened"]["playbackId"], opened["playbackId"]);
    });
}

#[test]
fn bootstrap_after_login_change_is_session_changed() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());

        // Log out via SessionService directly (without closing viewer) to simulate
        // a login session change racing with bootstrap.
        app.state::<AppState>()
            .session
            .logout(mypikpak_core::session::LogoutInput {
                expected_session_id: Some(session_id),
                ..Default::default()
            })
            .await
            .unwrap();

        let err = invoke(&viewer, "playback_bootstrap", json!({}))
            .await
            .expect_err("changed login session must reject bootstrap");
        assert_eq!(err["code"], "session_changed");
    });
}

#[test]
fn control_select_round_trip() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let win_id = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, win_id);

        let selected = invoke(
            &viewer,
            "playback_control",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": win_id,
                    "generation": 1,
                    "action": { "kind": "select", "entryId": "demo-video-2" },
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(selected["generation"], 2);
        let selected_idx = selected["film"]["index"].as_u64().unwrap() as usize;
        assert_eq!(
            selected["film"]["items"][selected_idx]["entryId"],
            "demo-video-2"
        );
        // VWR-B15: the old player is released in the background after the switch returns;
        // wait (bounded) for that release instead of racing it under parallel load.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while fake_pb.counts().release < 1 && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(fake_pb.counts().release, 1);

        let err = invoke(
            &viewer,
            "playback_control",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": win_id,
                    "generation": 2,
                    "action": { "kind": "select", "entryId": "unknown-item" },
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .expect_err("outside queue must fail");
        assert_eq!(err["code"], "invalid_input");
        assert_eq!(fake_pb.counts().release, 1);
    });
}

#[test]
fn stale_key_is_stale_session_and_side_effect_free() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let win_id = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, win_id);

        let step_action = if opened["film"]["index"].as_u64().unwrap_or(0) + 1
            < opened["film"]["total"].as_u64().unwrap_or(1)
        {
            "step_next"
        } else {
            "step_prev"
        };
        let stepped = invoke(
            &viewer,
            "playback_control",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": win_id,
                    "generation": 1,
                    "action": { "kind": step_action },
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(stepped["generation"], 2);
        let before = fake_pb.counts();

        let err = invoke(
            &viewer,
            "playback_control",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": win_id,
                    "generation": 1,
                    "action": { "kind": "pause" },
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .expect_err("stale key must fail");
        assert_eq!(err["code"], "stale_session");
        assert_eq!(fake_pb.counts(), before);
    });
}

#[test]
fn warm_viewer_window_is_reused_on_reopen_and_releases_media_on_hide() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        let opened1 = open_viewer(&workspace, &session_id, "demo-image").await;
        let win1 = opened1["windowId"].as_str().unwrap().to_owned();
        assert_eq!(
            viewer_windows
                .new_window_count
                .load(std::sync::atomic::Ordering::Acquire),
            1
        );

        let viewer = window(&app, &win1);
        let media = invoke(
            &viewer,
            "playback_read_image",
            json!({
                "input": {
                    "playbackId": opened1["playbackId"],
                    "windowId": win1,
                    "generation": 1,
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        let media_url = media["url"].as_str().unwrap().to_owned();
        let uri: tauri::http::Uri = media_url.parse().unwrap();
        let handle = mypikpak_desktop::wiring::extract_media_handle(&uri).unwrap();
        let state = app.state::<mypikpak_desktop::wiring::AppState>();
        assert!(state.media_handles.get_for_window(handle, &win1).is_some());

        // Closing the viewer window hides it and releases media handles.
        let _ = invoke(&viewer, "playback_close_window", json!({}))
            .await
            .unwrap();
        assert_eq!(
            viewer_windows.hidden.lock().unwrap().as_slice(),
            std::slice::from_ref(&win1)
        );
        assert!(state.media_handles.get_for_window(handle, &win1).is_none());

        // Second open reuses the warm hidden window without creating a new window.
        let opened2 = open_viewer(&workspace, &session_id, "demo-image").await;
        let win2 = opened2["windowId"].as_str().unwrap().to_owned();
        assert_eq!(win2, win1);
        assert_eq!(
            viewer_windows
                .new_window_count
                .load(std::sync::atomic::Ordering::Acquire),
            1
        );

        // Session logout destroys warm viewer windows.
        let _ = invoke(
            &workspace,
            "session_logout",
            json!({ "input": { "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(
            viewer_windows
                .destroyed_all
                .load(std::sync::atomic::Ordering::Acquire),
            1
        );
    });
}

/// VWR-B02: an open that lands after a newer click already owns presentation is
/// rolled back — no viewer window, its session released once, `stale_request`
/// to the workspace — instead of being presented over the newer one.
mod late_open {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use mypikpak_core::playback::{MediaDescriptor, PinFuture, PlaybackRemote, ResolvedOpen};
    use mypikpak_domain::{
        error::DomainError,
        playback::{EntryId, ServerSubtitleMatch, StreamGrant},
    };
    use mypikpak_provider_fake::playback::{FakePlayback, PlaybackScenario};
    use tokio::sync::{Mutex, oneshot};

    use super::*;

    /// Forwards to the fake; the stream resolve of one entry parks until the
    /// test releases it, so that open completes after a newer click's open.
    struct LateRemote {
        inner: Arc<FakePlayback>,
        late: EntryId,
        entered: Arc<AtomicBool>,
        release: Mutex<Option<oneshot::Receiver<()>>>,
    }

    impl PlaybackRemote for LateRemote {
        fn sound_link<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a mypikpak_domain::playback::EntryId,
        ) -> mypikpak_core::playback::PinFuture<
            'a,
            Result<mypikpak_core::playback::SoundLink, mypikpak_domain::error::DomainError>,
        > {
            Box::pin(async { Err(mypikpak_domain::error::DomainError::UnsupportedCapability) })
        }

        fn resolve<'a>(
            &'a self,
            account: &'a str,
            entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
            let inner = self.inner.clone();
            let late = *entry == self.late;
            let entered = self.entered.clone();
            let release = &self.release;
            Box::pin(async move {
                let resolved = inner.resolve(account, entry).await;
                if late {
                    entered.store(true, Ordering::Release);
                    let waiter = release.lock().await.take();
                    if let Some(waiter) = waiter {
                        let _ = waiter.await;
                    }
                }
                resolved
            })
        }

        fn refresh<'a>(
            &'a self,
            account: &'a str,
            entry: &'a EntryId,
            variant_id: &'a str,
        ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
            self.inner.refresh(account, entry, variant_id)
        }

        fn resolve_open<'a>(
            &'a self,
            account: &'a str,
            entry: &'a EntryId,
        ) -> PinFuture<'a, Result<Option<ResolvedOpen>, DomainError>> {
            self.inner.resolve_open(account, entry)
        }

        fn content_id<'a>(
            &'a self,
            account: &'a str,
            entry: &'a EntryId,
        ) -> PinFuture<'a, Result<String, DomainError>> {
            self.inner.content_id(account, entry)
        }

        fn server_subtitles<'a>(
            &'a self,
            account: &'a str,
            gcid: &'a str,
            name: &'a str,
            duration_ms: u64,
        ) -> PinFuture<'a, Result<Vec<ServerSubtitleMatch>, DomainError>> {
            self.inner
                .server_subtitles(account, gcid, name, duration_ms)
        }
    }

    #[test]
    fn an_open_that_lands_last_is_closed_and_never_presented() {
        let entered = Arc::new(AtomicBool::new(false));
        let (release_tx, release_rx) = oneshot::channel();
        scenario(async {
            let (app, _frames, session_id, fake_pb, viewer_windows, _dir) =
                build_playback_app_with_remote(PlaybackScenario::ImageOk, {
                    let entered = entered.clone();
                    move |inner: Arc<FakePlayback>| {
                        Arc::new(LateRemote {
                            inner,
                            late: EntryId("demo-video".into()),
                            entered,
                            release: Mutex::new(Some(release_rx)),
                        }) as Arc<dyn PlaybackRemote>
                    }
                })
                .await;
            let workspace = app.get_webview_window("workspace").unwrap();
            let state = app.state::<AppState>();

            // Click A: its open is in flight, parked inside the stream resolve.
            let older = {
                let workspace = workspace.clone();
                let session_id = session_id.clone();
                tokio::spawn(async move {
                    invoke(
                        &workspace,
                        "playback_open",
                        json!({ "input": {
                            "entryId": "demo-video", "expectedSessionId": session_id
                        } }),
                    )
                    .await
                })
            };
            for _ in 0..600 {
                if entered.load(Ordering::Acquire) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            assert!(entered.load(Ordering::Acquire), "gated open never started");

            // Click B: completes first and owns presentation.
            let newer = open_viewer(&workspace, &session_id, "demo-video-2").await;
            let newer_win = newer["windowId"].as_str().unwrap().to_owned();
            assert_eq!(viewer_windows.created.lock().unwrap().len(), 1);
            assert_eq!(state.playback.active_window_count(), 1);

            // A lands now, after B already owns the workspace.
            release_tx
                .send(())
                .expect("the parked open still waits for its release");
            let late = older.await.expect("the parked open task ran");
            let err = late.expect_err("a superseded open must not answer with a session");
            assert_eq!(err["code"], "stale_request");

            // Only B's viewer was ever created; A's session was closed before it
            // could present, and B is untouched.
            let created: Vec<String> = viewer_windows
                .created
                .lock()
                .unwrap()
                .keys()
                .cloned()
                .collect();
            assert_eq!(created, vec![newer_win.clone()]);
            assert!(!state.playback.has_window("viewer-2"));
            assert!(state.playback.has_window(&newer_win));
            assert_eq!(state.playback.active_window_count(), 1);
            assert_eq!(fake_pb.counts().start, 2);
            assert_eq!(fake_pb.counts().release, 1);
        });
    }
}
