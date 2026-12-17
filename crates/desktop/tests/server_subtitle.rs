#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! `media.subtitle.fetch` on the desktop side: IPC commands over the offline
//! fake and the platform download into a private temp directory.

#[allow(unused)]
#[path = "ipc_common/mod.rs"]
mod ipc_common;

#[allow(unused)]
#[path = "playback_wiring/kit.rs"]
mod kit;

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use kit::{build_playback_app, invoke, open_viewer, scenario, window};
use mypikpak_core::playback::{PinFuture, SUBTITLE_MAX_BYTES, ServerSubtitleFetcher};
use mypikpak_desktop::platform::server_subtitle::{DownloadingSubtitleFetcher, SubtitleLinkReader};
use mypikpak_domain::{error::DomainError, playback::ServerSubtitleMatch};
use mypikpak_provider_fake::playback::{PlaybackScenario, SERVER_SUBTITLE_NAME};
use serde_json::{Value, json};
use tauri::Manager;

const LIST: &str = "playback_list_server_subtitles";
const LOAD: &str = "playback_load_server_subtitle";
const CANDIDATES: &str = "playback_subtitle_candidates";
const SELECT: &str = "playback_select_subtitle_candidate";

fn key_input(playback: &str, window_id: &str, session: &str) -> Value {
    json!({ "input": {
        "playbackId": playback, "windowId": window_id, "generation": 1,
        "expectedSessionId": session
    } })
}

fn load_input(playback: &str, window_id: &str, session: &str, match_id: &str) -> Value {
    let mut input = key_input(playback, window_id, session);
    input["input"]["matchId"] = json!(match_id);
    input
}

#[test]
fn list_then_load_exposes_no_link_and_registers_a_grant() {
    scenario(async {
        let (app, _frames, session_id, fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);

        let listed = invoke(&viewer, LIST, key_input(pid, wid, &session_id))
            .await
            .unwrap();
        let first = &listed["matches"][0];
        let keys: Vec<_> = first.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["ext", "matchId", "name"]);
        assert_eq!(first["name"], SERVER_SUBTITLE_NAME);
        assert!(!listed.to_string().contains("https://"));

        let match_id = first["matchId"].as_str().unwrap();
        let loaded = invoke(&viewer, LOAD, load_input(pid, wid, &session_id, match_id))
            .await
            .unwrap();
        assert_eq!(loaded["fileName"], format!("{SERVER_SUBTITLE_NAME}.ass"));
        assert_eq!(loaded["format"], "ass");
        assert_eq!(fake.counts().fetch_subtitle, 1);
        assert_eq!(fake.counts().load_subtitle, 1);
        assert_eq!(fake.counts().pick_subtitle, 0);

        let denied = invoke(&workspace, LIST, key_input(pid, wid, &session_id))
            .await
            .expect_err("workspace may not list");
        assert!(denied["code"] == "permission_denied" || denied.is_string());
        let wrong_window = invoke(&viewer, LIST, key_input(pid, "viewer-other", &session_id))
            .await
            .unwrap_err();
        assert_eq!(wrong_window["code"], "stale_session");
    });
}

#[test]
fn candidate_menu_commands_are_viewer_and_session_fenced() {
    scenario(async {
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);

        for command in [CANDIDATES, SELECT] {
            let mut input = key_input(pid, wid, &session_id);
            if command == SELECT {
                input["candidateId"] = json!(null);
            }
            let denied = invoke(&workspace, command, input.clone())
                .await
                .unwrap_err();
            assert!(
                denied["code"] == "permission_denied" || denied.is_string(),
                "{denied}"
            );
            input["input"]["generation"] = json!(2);
            let stale = invoke(&viewer, command, input).await.unwrap_err();
            assert_eq!(stale["code"], "stale_session");
        }

        let wrong_window = invoke(
            &viewer,
            CANDIDATES,
            key_input(pid, "viewer-other", &session_id),
        )
        .await
        .unwrap_err();
        assert_eq!(wrong_window["code"], "stale_session");

        let stale = invoke(&viewer, CANDIDATES, key_input(pid, wid, "stale-session"))
            .await
            .unwrap_err();
        assert!(
            stale["code"] == "stale_session" || stale["code"] == "session_changed",
            "{stale}"
        );

        let mut wrong_select = key_input(pid, "viewer-other", &session_id);
        wrong_select["candidateId"] = json!(null);
        let wrong_select = invoke(&viewer, SELECT, wrong_select).await.unwrap_err();
        assert_eq!(wrong_select["code"], "stale_session");

        let mut stale_select = key_input(pid, wid, "stale-session");
        stale_select["candidateId"] = json!(null);
        let stale_select = invoke(&viewer, SELECT, stale_select).await.unwrap_err();
        assert!(
            stale_select["code"] == "stale_session" || stale_select["code"] == "session_changed",
            "{stale_select}"
        );
    });
}

#[test]
fn vwr_b19_fake_controller_and_ipc_select_the_same_candidate() {
    scenario(async {
        let (app, _frames, session_id, fake, _, _dir) =
            build_playback_app(PlaybackScenario::SubtitleAuto).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);
        let key = key_input(pid, wid, &session_id);
        let menu = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let menu = invoke(&viewer, CANDIDATES, key.clone()).await.unwrap();
                if menu["groups"][0]["items"][0]["selected"] == true {
                    break menu;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(menu["origin"], "auto");
        assert_eq!(menu["groups"][1]["items"].as_array().unwrap().len(), 2);
        let mut select = key.clone();
        select["candidateId"] = json!("cloud:auto-utf8");
        invoke(&viewer, SELECT, select).await.unwrap();
        let after = invoke(&viewer, CANDIDATES, key).await.unwrap();
        assert_eq!(after["origin"], "user");
        assert_eq!(after["groups"][0]["items"][0]["selected"], false);
        assert!(
            after["groups"][1]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| { row["candidateId"] == "cloud:auto-utf8" && row["selected"] == true })
        );
        assert_eq!(fake.counts().load_subtitle, 1);
    });
}

#[test]
fn empty_and_failed_queries_are_distinct() {
    scenario(async {
        for (case, expected_code) in [
            (PlaybackScenario::ServerSubtitleEmpty, None),
            (
                PlaybackScenario::ServerSubtitleError,
                Some("network_failed"),
            ),
        ] {
            let (app, _frames, session_id, _fake, _vw, _dir) = build_playback_app(case).await;
            let workspace = app.get_webview_window("workspace").unwrap();
            let opened = open_viewer(&workspace, &session_id, "demo-video").await;
            let pid = opened["playbackId"].as_str().unwrap();
            let wid = opened["windowId"].as_str().unwrap();
            let viewer = window(&app, wid);
            let result = invoke(&viewer, LIST, key_input(pid, wid, &session_id)).await;
            match expected_code {
                None => assert_eq!(result.unwrap(), json!({ "matches": [] })),
                Some(code) => assert_eq!(result.unwrap_err()["code"], code),
            }
        }
    });
}

#[derive(Default)]
struct Links {
    reply: Option<Result<Vec<u8>, DomainError>>,
    requested: Mutex<Vec<(String, usize)>>,
}

impl SubtitleLinkReader for Links {
    fn read<'a>(
        &'a self,
        url: &'a str,
        max_bytes: usize,
    ) -> PinFuture<'a, Result<Vec<u8>, DomainError>> {
        self.requested
            .lock()
            .unwrap()
            .push((url.to_owned(), max_bytes));
        Box::pin(async move {
            match &self.reply {
                Some(reply) => reply.clone(),
                None => std::future::pending().await,
            }
        })
    }
}

fn found(ext: &str, name: &str) -> ServerSubtitleMatch {
    ServerSubtitleMatch {
        gcid: "g".into(),
        cid: "g".into(),
        url: "https://subtitle.invalid/signed".into(),
        ext: ext.into(),
        name: name.into(),
        duration: None,
        languages: Vec::new(),
        source: None,
        score: None,
        fingerprintf_score: None,
    }
}

async fn fetch(
    links: Arc<Links>,
    directory: &Path,
    subtitle: ServerSubtitleMatch,
) -> Result<Vec<u8>, DomainError> {
    let fetcher = DownloadingSubtitleFetcher::with_directory(
        links,
        directory.to_path_buf(),
        Duration::from_millis(200),
    );
    tokio::time::timeout(Duration::from_secs(5), fetcher.fetch(&subtitle))
        .await
        .expect("fetch is bounded")
        .map(|picked| picked.bytes)
}

fn file_count(directory: &Path) -> usize {
    std::fs::read_dir(directory).map_or(0, |entries| entries.count())
}

#[test]
fn download_reads_back_the_bytes_and_leaves_no_file() {
    scenario(async {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("pikpak").join("subtitle");
        let links = Arc::new(Links {
            reply: Some(Ok(b"[Events]\n".to_vec())),
            ..Links::default()
        });
        // A hostile server name must not steer the local path.
        let bytes = fetch(links.clone(), &directory, found("ass", "../../escape"))
            .await
            .unwrap();
        assert_eq!(bytes, b"[Events]\n");
        assert_eq!(
            *links.requested.lock().unwrap(),
            vec![(
                "https://subtitle.invalid/signed".to_owned(),
                SUBTITLE_MAX_BYTES
            )]
        );
        assert!(directory.is_dir());
        assert_eq!(file_count(&directory), 0);
        assert_eq!(file_count(temp.path()), 1);
    });
}

#[test]
fn download_rejects_bad_extension_oversize_failure_and_hang() {
    scenario(async {
        let temp = tempfile::tempdir().unwrap();
        let unsupported = Arc::new(Links::default());
        assert_eq!(
            fetch(unsupported.clone(), temp.path(), found("exe", "x")).await,
            Err(DomainError::SubtitleUnavailable)
        );
        assert!(unsupported.requested.lock().unwrap().is_empty());
        let cases = [
            (Some(Ok(Vec::new())), DomainError::SubtitleUnavailable),
            (
                Some(Ok(vec![b'a'; SUBTITLE_MAX_BYTES + 1])),
                DomainError::SubtitleUnavailable,
            ),
            (
                Some(Err(DomainError::NetworkFailed)),
                DomainError::NetworkFailed,
            ),
            // A reader that never answers hits the download timeout.
            (None, DomainError::NetworkFailed),
        ];
        for (reply, expected) in cases {
            let links = Arc::new(Links {
                reply,
                ..Links::default()
            });
            assert_eq!(
                fetch(links, temp.path(), found("srt", "x")).await,
                Err(expected)
            );
        }
        assert_eq!(file_count(temp.path()), 0);
    });
}
