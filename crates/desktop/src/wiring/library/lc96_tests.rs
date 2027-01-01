//! LC-96 R2: every stored state of a subtitle job reaches the page.

use super::*;
use crate::platform::credentials::FakeCredentialStore;
use mypikpak_core::library::LibraryService;
use mypikpak_core::library::subtitle::{SubtitlePorts, SubtitleWorker};
#[cfg(any(debug_assertions, feature = "dev-fake"))]
use mypikpak_provider_fake::auth::{Account, FakeAuth as SyntheticAuth};
use mypikpak_storage_sqlite::SqliteTransferStore;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use tokio::sync::Semaphore;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

enum Lc96SourceBehavior {
    Found,
    Empty,
    Fail,
}

struct Lc96CloudState {
    first_list: Semaphore,
    second_list: AtomicBool,
    list_error: std::sync::Mutex<Option<DomainError>>,
    granted_name: std::sync::Mutex<Option<String>>,
}

impl Lc96CloudState {
    fn new(list_error: Option<DomainError>) -> Arc<Self> {
        Arc::new(Self {
            first_list: Semaphore::new(0),
            second_list: AtomicBool::new(false),
            list_error: std::sync::Mutex::new(list_error),
            granted_name: std::sync::Mutex::new(None),
        })
    }

    fn release_first_list(&self) {
        self.first_list.add_permits(1);
    }
}

struct Lc96Source {
    calls: AtomicUsize,
    cloud: Arc<Lc96CloudState>,
}

impl Lc96Source {
    fn new(cloud: Arc<Lc96CloudState>) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            cloud,
        })
    }
}

impl SubtitleSourcePort for Lc96Source {
    fn find<'a>(&'a self, query: SubtitleQuery<'a>) -> LibraryFuture<'a, Option<PickedSubtitle>> {
        self.calls.fetch_add(1, SeqCst);
        let behavior = match query.code {
            "DONE-001" => Lc96SourceBehavior::Found,
            "NONE-001" => Lc96SourceBehavior::Empty,
            _ => Lc96SourceBehavior::Fail,
        };
        if matches!(behavior, Lc96SourceBehavior::Found) {
            self.cloud.second_list.store(true, SeqCst);
        }
        Box::pin(async move {
            match behavior {
                Lc96SourceBehavior::Found => Ok(Some(PickedSubtitle {
                    source: "xunlei".into(),
                    lang: "zh-Hans".into(),
                    ext: "srt".into(),
                    bytes: b"1\n".to_vec(),
                })),
                Lc96SourceBehavior::Empty => Ok(None),
                Lc96SourceBehavior::Fail => Err(DomainError::NetworkFailed),
            }
        })
    }
}

struct Lc96Cloud {
    state: Arc<Lc96CloudState>,
}

impl CloudWritePort for Lc96Cloud {
    fn list<'a>(
        &'a self,
        _session: &'a str,
        _folder: &'a str,
    ) -> LibraryFuture<'a, Vec<CloudEntry>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            if !state.second_list.swap(false, SeqCst) {
                let permit = state
                    .first_list
                    .acquire()
                    .await
                    .map_err(|_| DomainError::FileFailed)?;
                permit.forget();
            }
            if let Some(error) = state.list_error.lock().unwrap().take() {
                return Err(error);
            }
            Ok(Vec::new())
        })
    }

    fn create_folder<'a>(
        &'a self,
        _session: &'a str,
        _parent: &'a str,
        _name: &'a str,
    ) -> LibraryFuture<'a, String> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn move_video<'a>(
        &'a self,
        _session: &'a str,
        _entry: &'a str,
        _folder: &'a str,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn enqueue<'a>(
        &'a self,
        _session: &'a str,
        _folder: Option<&'a str>,
        _request: &'a str,
        _grant: SourceGrantId,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn upload_outcome<'a>(
        &'a self,
        _account: &'a str,
        _request: &'a str,
    ) -> LibraryFuture<'a, UploadOutcome> {
        let final_name = self
            .state
            .granted_name
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_default();
        Box::pin(async move {
            Ok(UploadOutcome::Completed {
                entry_id: "subtitle-entry".into(),
                final_name,
            })
        })
    }

    fn trash<'a>(&'a self, _session: &'a str, _entry: &'a str) -> LibraryFuture<'a, ()> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn rename<'a>(
        &'a self,
        _session: &'a str,
        _entry: &'a str,
        _name: &'a str,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

struct Lc96Staging {
    state: Arc<Lc96CloudState>,
}

impl StagingPort for Lc96Staging {
    fn stage<'a>(&'a self, _name: &'a str, _bytes: Vec<u8>) -> LibraryFuture<'a, String> {
        Box::pin(async { Ok("a".repeat(40)) })
    }

    fn grant<'a>(
        &'a self,
        _session: &'a str,
        _sha1: &'a str,
        formal_name: &'a str,
        _temp_name: &'a str,
    ) -> LibraryFuture<'a, SourceGrantId> {
        *self.state.granted_name.lock().unwrap() = Some(formal_name.to_owned());
        Box::pin(async { Ok(SourceGrantId("grant".into())) })
    }
}

struct Lc96Harness {
    _dir: tempfile::TempDir,
    store: Arc<dyn LibraryStore>,
}

fn lc96_harness(account: &str, works: &[(&str, &str)]) -> Lc96Harness {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite");
    let store: Arc<dyn LibraryStore> = Arc::new(SqliteTransferStore::open(&path).unwrap());
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at) \
         VALUES(?1,1,'active','complete',1)",
        [account],
    )
    .unwrap();
    for (folder, code) in works {
        let video = format!("{code}.mp4");
        conn.execute(
            "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,runtime_min,discovered_at,updated_at) \
             VALUES(?1,?2,'root','scraped',1,?3,120,1,1)",
            rusqlite::params![account, folder, code],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,content_hash) \
             VALUES(?1,1,?2,?3,?4,?5,'file','video',1000,'gcid')",
            rusqlite::params![
                account,
                format!("{folder}-video"),
                folder,
                video,
                video.to_ascii_lowercase()
            ],
        )
        .unwrap();
    }
    Lc96Harness { _dir: dir, store }
}

async fn lc96_service(store: Arc<dyn LibraryStore>) -> (Arc<LibraryService>, String, String) {
    let state = AppState::with_session(
        "lc96".into(),
        Some(Arc::new(SyntheticAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        true,
    )
    .unwrap();
    let snapshot = state.session.restore_or_get_session().await.unwrap();
    let session = snapshot.session.unwrap();
    (
        Arc::new(LibraryService::new(state.session.clone(), store)),
        session.session_id,
        session.account_scope,
    )
}

fn lc96_start_worker(
    service: &LibraryService,
    session_id: &str,
    cloud: &Arc<Lc96CloudState>,
) -> (
    mypikpak_core::library::subtitle::SubtitleHandle,
    Arc<Lc96Source>,
    UnboundedReceiver<SubtitleJob>,
) {
    let source = Lc96Source::new(Arc::clone(cloud));
    let (events, receiver) = unbounded_channel();
    let ports = SubtitlePorts {
        sources: source.clone(),
        cloud: Arc::new(Lc96Cloud {
            state: Arc::clone(cloud),
        }),
        staging: Arc::new(Lc96Staging {
            state: Arc::clone(cloud),
        }),
        events,
    };
    let handle = service.subtitle_start(session_id, ports).unwrap();
    (handle, source, receiver)
}

async fn lc96_next(receiver: &mut UnboundedReceiver<SubtitleJob>) -> SubtitleJob {
    tokio::time::timeout(std::time::Duration::from_secs(5), receiver.recv())
        .await
        .expect("the subtitle event arrived")
        .expect("the subtitle event channel stayed open")
}

/// The paused clock moves only when nothing runs, so the worker waits for work afterwards.
async fn lc96_worker_idle() {
    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
}

fn lc96_assert_stored(store: &Arc<dyn LibraryStore>, account: &str, event: &SubtitleJob) {
    let jobs = store
        .subtitle_jobs(account, std::slice::from_ref(&event.folder_id))
        .unwrap();
    let stored = jobs
        .into_iter()
        .find(|job| job.folder_id == event.folder_id)
        .expect("the subtitle job is in the store");
    assert_eq!(stored.state, event.state, "{}", event.folder_id);
    assert_eq!(stored.source, event.source, "{}", event.folder_id);
    assert_eq!(stored.lang, event.lang, "{}", event.folder_id);
    assert_eq!(stored.error_code, event.error_code, "{}", event.folder_id);
}

#[tokio::test(start_paused = true)]
async fn lc96_each_subtitle_state_is_told_after_it_was_stored() {
    let cloud_state = Lc96CloudState::new(None);
    let harness = lc96_harness(
        "synthetic-a",
        &[
            ("done", "DONE-001"),
            ("none", "NONE-001"),
            ("fail", "FAIL-001"),
        ],
    );
    let (service, session_id, account) = lc96_service(harness.store.clone()).await;
    let (_handle, source, mut events) = lc96_start_worker(&service, &session_id, &cloud_state);
    let mut seen = HashSet::new();

    service
        .subtitle_enqueue(&session_id, &["done".into()])
        .unwrap();
    let pending = events.try_recv().unwrap();
    assert_eq!(pending.state, SubtitleJobState::Pending);
    lc96_assert_stored(&harness.store, &account, &pending);
    seen.insert(pending.state.as_str());

    let running = lc96_next(&mut events).await;
    assert_eq!(running.state, SubtitleJobState::Running);
    lc96_assert_stored(&harness.store, &account, &running);
    seen.insert(running.state.as_str());
    cloud_state.release_first_list();
    let done = lc96_next(&mut events).await;
    assert_eq!(done.state, SubtitleJobState::Done);
    lc96_assert_stored(&harness.store, &account, &done);
    seen.insert(done.state.as_str());

    lc96_worker_idle().await;
    service
        .subtitle_enqueue(&session_id, &["none".into()])
        .unwrap();
    let pending = events.try_recv().unwrap();
    assert_eq!(pending.state, SubtitleJobState::Pending);
    lc96_assert_stored(&harness.store, &account, &pending);
    let running = lc96_next(&mut events).await;
    assert_eq!(running.state, SubtitleJobState::Running);
    lc96_assert_stored(&harness.store, &account, &running);
    cloud_state.release_first_list();
    let none = lc96_next(&mut events).await;
    assert_eq!(none.state, SubtitleJobState::None);
    lc96_assert_stored(&harness.store, &account, &none);
    seen.insert(none.state.as_str());

    lc96_worker_idle().await;
    service
        .subtitle_enqueue(&session_id, &["fail".into()])
        .unwrap();
    let pending = events.try_recv().unwrap();
    assert_eq!(pending.state, SubtitleJobState::Pending);
    lc96_assert_stored(&harness.store, &account, &pending);
    for attempt in 0..3 {
        let running = lc96_next(&mut events).await;
        assert_eq!(running.state, SubtitleJobState::Running);
        lc96_assert_stored(&harness.store, &account, &running);
        seen.insert(running.state.as_str());
        cloud_state.release_first_list();
        if attempt < 2 {
            let pending = lc96_next(&mut events).await;
            assert_eq!(pending.state, SubtitleJobState::Pending);
            lc96_assert_stored(&harness.store, &account, &pending);
            seen.insert(pending.state.as_str());
        } else {
            let failed = lc96_next(&mut events).await;
            assert_eq!(failed.state, SubtitleJobState::Failed);
            lc96_assert_stored(&harness.store, &account, &failed);
            seen.insert(failed.state.as_str());
        }
    }
    assert_eq!(source.calls.load(SeqCst), 5);
    assert_eq!(
        seen,
        HashSet::from(["pending", "running", "done", "none", "failed"])
    );
}

#[tokio::test(start_paused = true)]
async fn lc96_a_quota_refusal_tells_every_failed_job() {
    let cloud_state = Lc96CloudState::new(Some(DomainError::DriveSpaceFull));
    let harness = lc96_harness(
        "synthetic-a",
        &[("quota-a", "QUOTA-001"), ("quota-b", "QUOTA-002")],
    );
    let (service, session_id, account) = lc96_service(harness.store.clone()).await;
    let (_handle, source, mut events) = lc96_start_worker(&service, &session_id, &cloud_state);

    service
        .subtitle_enqueue(&session_id, &["quota-a".into(), "quota-b".into()])
        .unwrap();
    let first = events.try_recv().unwrap();
    let second = events.try_recv().unwrap();
    assert_eq!(first.state, SubtitleJobState::Pending);
    assert_eq!(second.state, SubtitleJobState::Pending);
    lc96_assert_stored(&harness.store, &account, &first);
    lc96_assert_stored(&harness.store, &account, &second);

    let running = lc96_next(&mut events).await;
    assert_eq!(running.state, SubtitleJobState::Running);
    lc96_assert_stored(&harness.store, &account, &running);
    cloud_state.release_first_list();

    let failed_a = lc96_next(&mut events).await;
    let failed_b = lc96_next(&mut events).await;
    let mut failed = HashSet::new();
    for event in [failed_a, failed_b] {
        assert_eq!(event.state, SubtitleJobState::Failed);
        assert_eq!(event.error_code.as_deref(), Some("drive_space_full"));
        lc96_assert_stored(&harness.store, &account, &event);
        failed.insert(event.folder_id);
    }
    assert_eq!(failed, HashSet::from(["quota-a".into(), "quota-b".into()]));
    assert_eq!(source.calls.load(SeqCst), 0);
}

#[tokio::test]
async fn lc96_no_event_for_an_old_account() {
    let old_state = AppState::with_session(
        "lc96-old-account".into(),
        Some(Arc::new(SyntheticAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        true,
    )
    .unwrap();
    let old = old_state
        .session
        .restore_or_get_session()
        .await
        .unwrap()
        .session
        .unwrap();
    let current_state = AppState::with_session(
        "lc96-current-account".into(),
        Some(Arc::new(SyntheticAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::B.credential()))),
        true,
    )
    .unwrap();
    let current = current_state
        .session
        .restore_or_get_session()
        .await
        .unwrap()
        .session
        .unwrap();
    let job = SubtitleJob {
        folder_id: "work".into(),
        state: SubtitleJobState::Done,
        source: Some("xunlei".into()),
        lang: Some("zh-Hans".into()),
        attempts: 0,
        error_code: None,
    };
    assert_eq!(old.account_scope, "synthetic-a");
    assert_eq!(current.account_scope, "synthetic-b");
    assert!(
        subtitle_changed_for_current(
            &current_state.session,
            &old.session_id,
            &old.account_scope,
            job.clone(),
        )
        .is_none()
    );
    assert!(
        subtitle_changed_for_current(
            &current_state.session,
            &current.session_id,
            &current.account_scope,
            job.clone(),
        )
        .is_some()
    );
    assert!(
        subtitle_changed_for_current(
            &current_state.session,
            &current.session_id,
            &old.account_scope,
            job,
        )
        .is_none()
    );
}

#[tokio::test(start_paused = true)]
async fn lc96_a_missing_listener_does_not_stop_the_worker() {
    let harness = lc96_harness("a", &[("work", "DONE-001")]);
    let cloud_state = Lc96CloudState::new(None);
    cloud_state.release_first_list();
    let source = Lc96Source::new(Arc::clone(&cloud_state));
    let (events, receiver) = unbounded_channel();
    drop(receiver);
    let worker = SubtitleWorker::new(
        harness.store.clone(),
        source.clone(),
        Arc::new(Lc96Cloud {
            state: Arc::clone(&cloud_state),
        }),
        Arc::new(Lc96Staging {
            state: Arc::clone(&cloud_state),
        }),
        "session".into(),
        "a".into(),
        Arc::new(tokio::sync::Mutex::new(())),
    )
    .with_events(events);
    harness.store.subtitle_enqueue("a", "work", 1).unwrap();

    worker.drain().await.unwrap();

    let stored = harness.store.subtitle_jobs("a", &["work".into()]).unwrap();
    assert_eq!(stored[0].state, SubtitleJobState::Done);
    assert_eq!(source.calls.load(SeqCst), 1);
}
