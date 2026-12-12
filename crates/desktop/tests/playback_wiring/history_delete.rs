//! TOP-1: `play_history_delete` command tests (validation, batching, refresh budget,
//! the TOP-PR-4 epoch fence that keeps a stale list read from rewriting snapshots, and
//! the AUD-R03 fallback that keeps a committed clear/delete successful when the
//! confirming post-write read fails).

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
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
    /// AUD-R03: a successful server write arms the next list read to fail once,
    /// modelling "write committed, confirming read transiently failed".
    arm_after_write: AtomicBool,
    fail_next_list: AtomicBool,
    /// AUD-R03: 1-based delete_play call that fails (0 disables); proves a real
    /// write failure neither retries nor reports success.
    fail_delete_at: AtomicUsize,
    fail_clear: AtomicBool,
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
            arm_after_write: AtomicBool::new(false),
            fail_next_list: AtomicBool::new(false),
            fail_delete_at: AtomicUsize::new(0),
            fail_clear: AtomicBool::new(false),
        })
    }
}

impl PlayHistoryRemote for CountingHistoryRemote {
    fn list_play<'a>(
        &'a self,
        token: Option<&'a str>,
    ) -> PinFuture<'a, Result<ServerPlayPage, DomainError>> {
        let call = self.list_calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_next_list.swap(false, Ordering::SeqCst) {
            return Box::pin(async { Err(DomainError::NetworkFailed) });
        }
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
        let call = self.delete_batches.lock().unwrap().len() + 1;
        self.delete_batches.lock().unwrap().push(ids.len());
        if call == self.fail_delete_at.load(Ordering::SeqCst) {
            return Box::pin(async { Err(DomainError::NetworkFailed) });
        }
        self.events
            .lock()
            .unwrap()
            .retain(|event| !ids.contains(&event.event_id));
        if self.arm_after_write.load(Ordering::SeqCst) {
            self.fail_next_list.store(true, Ordering::SeqCst);
        }
        Box::pin(async { Ok(()) })
    }
    fn clear_play<'a>(&'a self) -> PinFuture<'a, Result<(), DomainError>> {
        if self.fail_clear.load(Ordering::SeqCst) {
            return Box::pin(async { Err(DomainError::NetworkFailed) });
        }
        self.events.lock().unwrap().clear();
        if self.arm_after_write.load(Ordering::SeqCst) {
            self.fail_next_list.store(true, Ordering::SeqCst);
        }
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

/// Same assembly as the TOP-PR-4 stale-read test: a real page-snapshot store behind
/// the command, so the AUD-R03 fallback reads and writes the persisted snapshots.
async fn build_snapshot_app(
    remote: Arc<CountingHistoryRemote>,
) -> (tauri::App<MockRuntime>, Window, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(
        mypikpak_storage_sqlite::SqliteTransferStore::open(&dir.path().join("snapshots.sqlite"))
            .unwrap(),
    );
    let mut state = mypikpak_desktop::wiring::AppState::with_playback_services(
        "r03-snapshots".into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(
            mypikpak_desktop::platform::credentials::FakeCredentialStore::new(Some(
                Account::A.credential(),
            )),
        ),
        Some(Arc::new(mypikpak_provider_fake::drive::FakeDrive::default())),
        PlaybackAssembly {
            history_remote: Some(remote),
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
    (app, workspace, session_id, dir)
}

fn list_body(session_id: &str, filter: &str) -> Value {
    json!({ "input": { "filter": filter, "expectedSessionId": session_id } })
}

fn snapshot_ids(page: &Value) -> Vec<String> {
    page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["entryId"].as_str().unwrap().to_owned())
        .collect()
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

#[test]
fn history_committed_clear_and_delete_survive_read_failure() {
    scenario(async {
        // ---- A: a full clear lands, the post-write confirming read fails once. The command
        // still succeeds with the committed epoch and empties all three snapshots. ----
        let remote = CountingHistoryRemote::new(
            (0..40)
                .map(|index| event(&format!("a{index:02}"), 10, 100))
                .collect(),
            false,
        );
        remote.arm_after_write.store(true, Ordering::SeqCst);
        let (_app, workspace, session_id, _dir) = build_snapshot_app(remote.clone()).await;
        let listed = invoke(
            &workspace,
            "play_history_list",
            list_body(&session_id, "all"),
        )
        .await
        .expect("seed list");
        assert_eq!(listed["entries"].as_array().unwrap().len(), 40);
        let token = invoke(
            &workspace,
            "play_history_issue_clear_token",
            json!({ "input": { "scope": "all", "expectedSessionId": session_id } }),
        )
        .await
        .expect("issue token");
        let cleared = invoke(
            &workspace,
            "play_history_clear",
            json!({ "input": {
                "scope": "all",
                "token": token["token"],
                "expectedSessionId": session_id
            } }),
        )
        .await
        .expect("a committed clear must survive the failed confirming read");
        assert_eq!(cleared["historyClearEpoch"], 1);
        assert!(cleared["entries"].as_array().unwrap().is_empty());
        assert!(remote.events.lock().unwrap().is_empty());
        for filter in ["all", "resumable", "unavailable"] {
            let snapshot = invoke(
                &workspace,
                "play_history_snapshot",
                list_body(&session_id, filter),
            )
            .await
            .expect("snapshot read");
            assert!(
                !snapshot.is_null(),
                "{filter} snapshot set after the full clear"
            );
            assert!(
                snapshot["entries"].as_array().unwrap().is_empty(),
                "{filter} snapshot must be emptied by the confirmed full clear"
            );
        }

        // ---- B: a selected delete and a scoped entry clear land while the confirming read
        // fails. Cached pages are filtered by file id, keeping non-targets and their own
        // cursor, and no delete is re-sent. ----
        let remote = CountingHistoryRemote::new(
            (0..60)
                .map(|index| event(&format!("b{index:02}"), 10, 100))
                .collect(),
            false,
        );
        let (_app, workspace, session_id, _dir) = build_snapshot_app(remote.clone()).await;
        let listed = invoke(
            &workspace,
            "play_history_list",
            list_body(&session_id, "all"),
        )
        .await
        .expect("seed list");
        assert_eq!(listed["entries"].as_array().unwrap().len(), 50);
        assert_eq!(listed["nextPageToken"], "50");
        invoke(
            &workspace,
            "play_history_list",
            list_body(&session_id, "resumable"),
        )
        .await
        .expect("seed resumable list");
        remote.arm_after_write.store(true, Ordering::SeqCst);
        let deleted = invoke(
            &workspace,
            "play_history_delete",
            delete_body(&session_id, &["b00"]),
        )
        .await
        .expect("a committed delete must survive the failed confirming read");
        assert_eq!(deleted["historyClearEpoch"], 1);
        let deleted_ids = snapshot_ids(&deleted);
        assert_eq!(deleted_ids.len(), 49);
        assert!(!deleted_ids.contains(&"b00".to_owned()));
        assert_eq!(deleted["nextPageToken"], "50");
        assert_eq!(*remote.delete_batches.lock().unwrap(), vec![1]);
        let snapshot = invoke(
            &workspace,
            "play_history_snapshot",
            list_body(&session_id, "all"),
        )
        .await
        .expect("snapshot read");
        assert_eq!(snapshot_ids(&snapshot), deleted_ids);

        let entry_scope = json!({ "entry": "b01" });
        let token = invoke(
            &workspace,
            "play_history_issue_clear_token",
            json!({ "input": { "scope": entry_scope.clone(), "expectedSessionId": session_id } }),
        )
        .await
        .expect("issue entry token");
        assert_eq!(token["affectedCount"], 1);
        let cleared = invoke(
            &workspace,
            "play_history_clear",
            json!({ "input": {
                "scope": entry_scope,
                "token": token["token"],
                "expectedSessionId": session_id
            } }),
        )
        .await
        .expect("a committed entry clear must survive the failed confirming read");
        assert_eq!(cleared["historyClearEpoch"], 2);
        let cleared_ids = snapshot_ids(&cleared);
        assert_eq!(cleared_ids.len(), 48);
        assert!(!cleared_ids.contains(&"b01".to_owned()));
        assert!(cleared_ids.contains(&"b02".to_owned()));
        assert_eq!(cleared["nextPageToken"], "50");
        let snapshot = invoke(
            &workspace,
            "play_history_snapshot",
            list_body(&session_id, "resumable"),
        )
        .await
        .expect("snapshot read");
        assert_eq!(snapshot_ids(&snapshot), cleared_ids);

        // ---- C: a committed delete with no readable cache returns the empty supplement
        // and fabricates no snapshots for the other filters. ----
        let remote =
            CountingHistoryRemote::new(vec![event("c1", 10, 100), event("c2", 10, 100)], false);
        remote.arm_after_write.store(true, Ordering::SeqCst);
        let (_app, workspace, session_id, _dir) = build_snapshot_app(remote.clone()).await;
        let deleted = invoke(
            &workspace,
            "play_history_delete",
            delete_body(&session_id, &["c1"]),
        )
        .await
        .expect("a committed delete without a cache must still succeed");
        assert_eq!(deleted["historyClearEpoch"], 1);
        assert!(deleted["entries"].as_array().unwrap().is_empty());
        assert!(deleted["nextPageToken"].is_null());
        for filter in ["all", "resumable", "unavailable"] {
            let snapshot = invoke(
                &workspace,
                "play_history_snapshot",
                list_body(&session_id, filter),
            )
            .await
            .expect("snapshot read");
            assert!(
                snapshot.is_null(),
                "{filter} must stay unreadable, not fabricated"
            );
        }

        // ---- D: a real partial write failure keeps the error semantics, stops the
        // batching (no re-send) and still returns the failure, not a fake success. ----
        let remote = CountingHistoryRemote::new(
            (0..150)
                .map(|index| event(&format!("d{index:03}"), 10, 100))
                .collect(),
            false,
        );
        remote.fail_delete_at.store(2, Ordering::SeqCst);
        let (_app, workspace, session_id, _dir) = build_snapshot_app(remote.clone()).await;
        let ids: Vec<String> = (0..150).map(|index| format!("d{index:03}")).collect();
        let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let err = invoke(
            &workspace,
            "play_history_delete",
            delete_body(&session_id, &id_refs),
        )
        .await
        .expect_err("a failed batch must fail the command");
        assert_eq!(err["code"], "network_failed");
        assert_eq!(*remote.delete_batches.lock().unwrap(), vec![100, 50]);

        // A failing clear write keeps its error too, and a stale session is fenced
        // before any remote write.
        let remote = CountingHistoryRemote::new(vec![event("e1", 10, 100)], false);
        remote.fail_clear.store(true, Ordering::SeqCst);
        let (_app, workspace, session_id, _dir) = build_snapshot_app(remote.clone()).await;
        let token = invoke(
            &workspace,
            "play_history_issue_clear_token",
            json!({ "input": { "scope": "all", "expectedSessionId": session_id } }),
        )
        .await
        .expect("issue token");
        let err = invoke(
            &workspace,
            "play_history_clear",
            json!({ "input": {
                "scope": "all",
                "token": token["token"],
                "expectedSessionId": session_id
            } }),
        )
        .await
        .expect_err("a failed clear write must fail the command");
        assert_eq!(err["code"], "network_failed");
        let err = invoke(
            &workspace,
            "play_history_delete",
            delete_body("wrong-session", &["e1"]),
        )
        .await
        .expect_err("a stale session must stay fenced");
        assert_eq!(err["code"], "session_changed");
        assert!(remote.delete_batches.lock().unwrap().is_empty());
        assert_eq!(remote.events.lock().unwrap().len(), 1);
    });
}
