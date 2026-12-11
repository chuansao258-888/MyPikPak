//! TOP-1: `play_history_delete` command tests (validation, batching, refresh budget,
//! and the TOP-PR-4 epoch fence that keeps a stale list read from rewriting snapshots).

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::playback::{PinFuture, PlayHistoryRemote};
use mypikpak_desktop::wiring::PlaybackAssembly;
use mypikpak_domain::playback::{MediaCategory, MediaEntryRef, ServerPlayEvent, ServerPlayPage};
use mypikpak_provider_fake::playback::PlaybackScenario;
use tokio::sync::{Notify, watch};

use super::kit::*;
use crate::ipc_common::*;

fn event(file_id: &str, position: u64, duration: u64) -> ServerPlayEvent {
    ServerPlayEvent {
        event_id: format!("event-{file_id}"),
        file_id: file_id.into(),
        entry: Some(MediaEntryRef {
            width: None,
            height: None,
            entry_id: mypikpak_domain::drive::EntryId(file_id.into()),
            entry_name: format!("name-{file_id}"),
            category: MediaCategory::Video,
            parent_id: None,
            size_bytes: None,
            modified_at: None,
        }),
        play_seconds: position,
        play_duration: duration,
        updated_time: "2026-12-06T00:00:00Z".into(),
        thumbnail: None,
        unavailable: false,
    }
}

struct CountingHistoryRemote {
    events: Mutex<Vec<ServerPlayEvent>>,
    list_calls: AtomicUsize,
    delete_batches: Mutex<Vec<usize>>,
    /// TOP-PR-4 test: park the first list read while a delete lands behind it.
    block_first_list: bool,
    entered: watch::Sender<bool>,
    release: Notify,
}

impl CountingHistoryRemote {
    fn new(events: Vec<ServerPlayEvent>, block_first_list: bool) -> Arc<Self> {
        let (entered, _) = watch::channel(false);
        Arc::new(Self {
            events: Mutex::new(events),
            list_calls: AtomicUsize::new(0),
            delete_batches: Mutex::new(Vec::new()),
            block_first_list,
            entered,
            release: Notify::new(),
        })
    }
}

impl PlayHistoryRemote for CountingHistoryRemote {
    fn list_play<'a>(
        &'a self,
        token: Option<&'a str>,
    ) -> PinFuture<'a, Result<ServerPlayPage, DomainError>> {
        let call = self.list_calls.fetch_add(1, Ordering::SeqCst) + 1;
        let offset = token
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let (events, has_more) = {
            let all = self.events.lock().unwrap();
            let taken = all
                .iter()
                .skip(offset)
                .take(50)
                .cloned()
                .collect::<Vec<_>>();
            let more = offset + taken.len() < all.len();
            (taken, more)
        };
        let gate = self.block_first_list && call == 1;
        let entered = &self.entered;
        let release = &self.release;
        Box::pin(async move {
            if gate {
                let _ = entered.send(true);
                tokio::time::timeout(Duration::from_secs(10), release.notified())
                    .await
                    .expect("list gate released");
            }
            Ok(ServerPlayPage {
                events,
                next_page_token: has_more.then(|| (offset + 50).to_string()),
            })
        })
    }
    fn report_play<'a>(
        &'a self,
        _file_id: &'a str,
        _duration_s: u64,
        _position_s: u64,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
    fn delete_play<'a>(&'a self, ids: &'a [String]) -> PinFuture<'a, Result<(), DomainError>> {
        self.delete_batches.lock().unwrap().push(ids.len());
        self.events
            .lock()
            .unwrap()
            .retain(|event| !ids.contains(&event.event_id));
        Box::pin(async { Ok(()) })
    }
    fn clear_play<'a>(&'a self) -> PinFuture<'a, Result<(), DomainError>> {
        self.events.lock().unwrap().clear();
        Box::pin(async { Ok(()) })
    }
}

fn delete_body(session_id: &str, entry_ids: &[&str]) -> Value {
    json!({
        "input": {
            "entryIds": entry_ids,
            "expectedSessionId": session_id
        }
    })
}

#[test]
fn play_history_delete_validates_input() {
    scenario(async {
        let remote = CountingHistoryRemote::new(vec![event("dup", 10, 100)], false);
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app_with_history_remote(PlaybackScenario::ImageOk, Some(remote.clone()))
                .await;
        let workspace = app.get_webview_window("workspace").unwrap();

        // Empty selection.
        let err = invoke(
            &workspace,
            "play_history_delete",
            delete_body(&session_id, &[]),
        )
        .await
        .expect_err("empty must fail");
        assert_eq!(err["code"], "invalid_input");

        // Blank id.
        let err = invoke(
            &workspace,
            "play_history_delete",
            delete_body(&session_id, &["  "]),
        )
        .await
        .expect_err("blank must fail");
        assert_eq!(err["code"], "invalid_input");

        // More than 5 000 distinct ids (TOP-PR-8).
        let many: Vec<String> = (0..5_001).map(|index| format!("f{index}")).collect();
        let many_refs: Vec<&str> = many.iter().map(String::as_str).collect();
        let err = invoke(
            &workspace,
            "play_history_delete",
            delete_body(&session_id, &many_refs),
        )
        .await
        .expect_err("over-limit must fail");
        assert_eq!(err["code"], "invalid_input");

        // Duplicates collapse: 5 001 references to one file stay within the limit.
        let dup_refs: Vec<&str> = (0..5_001).map(|_| "dup").collect();
        let ok = invoke(
            &workspace,
            "play_history_delete",
            delete_body(&session_id, &dup_refs),
        )
        .await
        .expect("deduped single id must pass");
        assert_eq!(ok["historyClearEpoch"], 1);
        assert!(ok["entries"].as_array().unwrap().is_empty());

        // Wrong session fences before touching the remote.
        let err = invoke(
            &workspace,
            "play_history_delete",
            delete_body("wrong-session", &["dup"]),
        )
        .await
        .expect_err("wrong session must fail");
        assert_eq!(err["code"], "session_changed");
    });
}

#[test]
fn play_history_delete_batches_by_100_and_refreshes_once() {
    scenario(async {
        let events: Vec<ServerPlayEvent> = (0..250)
            .map(|index| event(&format!("f{index:03}"), 10, 100))
            .collect();
        let remote = CountingHistoryRemote::new(events, false);
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app_with_history_remote(PlaybackScenario::ImageOk, Some(remote.clone()))
                .await;
        let workspace = app.get_webview_window("workspace").unwrap();

        let ids: Vec<String> = (0..250).map(|index| format!("f{index:03}")).collect();
        let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let result = invoke(
            &workspace,
            "play_history_delete",
            delete_body(&session_id, &id_refs),
        )
        .await
        .expect("delete must land");
        assert!(result["entries"].as_array().unwrap().is_empty());
        assert_eq!(result["historyClearEpoch"], 1);

        // 250 events over 50-per-page scans = 5 reads, then exactly one refresh read.
        assert_eq!(remote.list_calls.load(Ordering::SeqCst), 6);
        assert_eq!(*remote.delete_batches.lock().unwrap(), vec![100, 100, 50]);
        assert!(remote.events.lock().unwrap().is_empty());
    });
}

#[test]
fn play_history_delete_requires_a_history_remote() {
    scenario(async {
        let state = mypikpak_desktop::wiring::AppState::with_playback_services(
            "delete-no-remote".into(),
            Some(Arc::new(FakeAuth::default())),
            Arc::new(
                mypikpak_desktop::platform::credentials::FakeCredentialStore::new(Some(
                    Account::A.credential(),
                )),
            ),
            Some(Arc::new(mypikpak_provider_fake::drive::FakeDrive::default())),
            PlaybackAssembly::disabled(None),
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
        let err = invoke(
            &workspace,
            "play_history_delete",
            delete_body(&session_id, &["v1"]),
        )
        .await
        .expect_err("no remote must fail");
        assert_eq!(err["code"], "unsupported_capability");
    });
}

#[test]
fn play_history_snapshot_skips_stale_read_after_delete() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(
            mypikpak_storage_sqlite::SqliteTransferStore::open(
                &dir.path().join("snapshots.sqlite"),
            )
            .unwrap(),
        );
        let remote = CountingHistoryRemote::new(vec![event("v1", 10, 100)], true);
        let mut state = mypikpak_desktop::wiring::AppState::with_playback_services(
            "history-stale".into(),
            Some(Arc::new(FakeAuth::default())),
            Arc::new(
                mypikpak_desktop::platform::credentials::FakeCredentialStore::new(Some(
                    Account::A.credential(),
                )),
            ),
            Some(Arc::new(mypikpak_provider_fake::drive::FakeDrive::default())),
            PlaybackAssembly {
                history_remote: Some(remote.clone()),
                ..PlaybackAssembly::disabled(None)
            },
        )
        .unwrap();
        state.set_page_snapshots(db);
        let app = mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        let workspace = window(&app, "workspace");
        let session = invoke(&workspace, "session_get", json!({})).await.unwrap();
        let session_id = session["session"]["sessionId"].as_str().unwrap().to_owned();

        let mut entered = remote.entered.subscribe();
        let list = invoke(
            &workspace,
            "play_history_list",
            json!({ "input": { "filter": "all", "expectedSessionId": session_id } }),
        );
        let deleter = async {
            entered.changed().await.expect("list entered the remote");
            let deleted = invoke(
                &workspace,
                "play_history_delete",
                delete_body(&session_id, &["v1"]),
            )
            .await
            .expect("delete must land");
            remote.release.notify_one();
            deleted
        };
        let (listed, deleted) = tokio::join!(list, deleter);

        // The in-flight read still returns the pre-delete page…
        let listed = listed.expect("list completes");
        assert_eq!(listed["entries"].as_array().unwrap().len(), 1);
        // …but its snapshot write is fenced: the snapshot holds the post-delete page.
        assert_eq!(deleted["historyClearEpoch"], 1);
        let snapshot = invoke(
            &workspace,
            "play_history_snapshot",
            json!({ "input": { "filter": "all", "expectedSessionId": session_id } }),
        )
        .await
        .expect("snapshot read");
        assert!(!snapshot.is_null(), "snapshot exists");
        assert!(
            snapshot["entries"].as_array().unwrap().is_empty(),
            "stale list read must not rewrite the snapshot: {snapshot}"
        );
    });
}
