#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! SCRX R2: the background subtitle worker against the real store. Web/server
//! sources, cloud and staging are faked; the queue and SQL are real.

#[allow(dead_code)]
mod library_support;
#[path = "../../core/tests/session_common/mod.rs"]
#[allow(dead_code, unused_imports)]
mod session_common;

use mypikpak_core::library::ports::{
    CloudEntry, CloudWritePort, LibraryFuture, LibraryStore, StagingPort, SubtitleJobState,
};
use mypikpak_core::library::subtitle::{
    PickedSubtitle, SubtitleQuery, SubtitleSourcePort, SubtitleWorker,
};
use mypikpak_domain::{error::DomainError, library::UploadOutcome, transfers::SourceGrantId};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering::SeqCst},
};
use tokio::sync::Notify;

#[derive(Clone, Copy)]
enum Behavior {
    Found,
    Empty,
    Fail,
}

fn picked() -> PickedSubtitle {
    PickedSubtitle {
        source: "xunlei".into(),
        lang: "zh-Hans".into(),
        ext: "srt".into(),
        bytes: "1\n00:00:01,000 --> 00:00:02,000\n示例\n"
            .as_bytes()
            .to_vec(),
    }
}

/// The fake cloud's shared state: fixed entries, the folders uploads went to,
/// and the last granted name.
#[derive(Default)]
struct CloudState {
    entries: Vec<CloudEntry>,
    enqueued: Vec<String>,
    requests: Vec<String>,
    outcomes: VecDeque<UploadOutcome>,
    list_errors: VecDeque<DomainError>,
    uploaded_name: Option<String>,
}

struct FakeSource {
    behavior: Behavior,
    calls: AtomicUsize,
    /// SCRX-CR-7: a subtitle that lands after the worker's first listing.
    land: Option<Arc<Mutex<CloudState>>>,
}

impl FakeSource {
    fn new(behavior: Behavior) -> Arc<Self> {
        Arc::new(Self {
            behavior,
            calls: AtomicUsize::new(0),
            land: None,
        })
    }

    fn landing(behavior: Behavior, state: Arc<Mutex<CloudState>>) -> Arc<Self> {
        Arc::new(Self {
            behavior,
            calls: AtomicUsize::new(0),
            land: Some(state),
        })
    }
}

impl SubtitleSourcePort for FakeSource {
    fn find<'a>(&'a self, query: SubtitleQuery<'a>) -> LibraryFuture<'a, Option<PickedSubtitle>> {
        self.calls.fetch_add(1, SeqCst);
        if let Some(state) = &self.land {
            let name = picked().file_name(query.video_name);
            state.lock().unwrap().entries.push(CloudEntry {
                id: "landed".into(),
                name,
                sha1: String::new(),
                folder: false,
                width: None,
                height: None,
            });
        }
        let behavior = self.behavior;
        Box::pin(async move {
            match behavior {
                Behavior::Found => Ok(Some(picked())),
                Behavior::Empty => Ok(None),
                Behavior::Fail => Err(DomainError::NetworkFailed),
            }
        })
    }
}

struct FakeCloud {
    state: Arc<Mutex<CloudState>>,
}

impl CloudWritePort for FakeCloud {
    fn list<'a>(
        &'a self,
        _session: &'a str,
        _folder: &'a str,
    ) -> LibraryFuture<'a, Vec<CloudEntry>> {
        let (entries, error) = {
            let mut state = self.state.lock().unwrap();
            (state.entries.clone(), state.list_errors.pop_front())
        };
        Box::pin(async move {
            if let Some(error) = error {
                Err(error)
            } else {
                Ok(entries)
            }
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
        folder: Option<&'a str>,
        request: &'a str,
        _grant: SourceGrantId,
    ) -> LibraryFuture<'a, ()> {
        let mut state = self.state.lock().unwrap();
        state.enqueued.push(folder.unwrap_or("").to_owned());
        state.requests.push(request.to_owned());
        Box::pin(async { Ok(()) })
    }
    fn upload_outcome<'a>(
        &'a self,
        _account: &'a str,
        _request: &'a str,
    ) -> LibraryFuture<'a, UploadOutcome> {
        let outcome = {
            let mut state = self.state.lock().unwrap();
            state
                .outcomes
                .pop_front()
                .unwrap_or_else(|| UploadOutcome::Completed {
                    entry_id: "sub-1".into(),
                    final_name: state.uploaded_name.clone().unwrap_or_default(),
                })
        };
        Box::pin(async move { Ok(outcome) })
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

struct FakeStaging {
    state: Arc<Mutex<CloudState>>,
}

impl StagingPort for FakeStaging {
    fn stage<'a>(&'a self, _name: &'a str, _bytes: Vec<u8>) -> LibraryFuture<'a, String> {
        Box::pin(async move { Ok("a".repeat(40)) })
    }
    fn grant<'a>(
        &'a self,
        _session: &'a str,
        _sha1: &'a str,
        formal_name: &'a str,
        _temp_name: &'a str,
    ) -> LibraryFuture<'a, SourceGrantId> {
        self.state.lock().unwrap().uploaded_name = Some(formal_name.to_owned());
        Box::pin(async move { Ok(SourceGrantId("grant".into())) })
    }
}

struct Harness {
    _dir: tempfile::TempDir,
    store: Arc<dyn LibraryStore>,
    conn: Connection,
}

/// A store plus one seeded work folder with a code and a main video.
fn harness(folder: &str) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite3");
    let store: Arc<dyn LibraryStore> = Arc::new(SqliteTransferStore::open(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "INSERT OR IGNORE INTO search_index_generations(account_scope,generation,state,coverage,started_at) VALUES('a',1,'active','complete',1);",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,runtime_min,discovered_at,updated_at) VALUES('a',?1,'r','scraped',1,'SSIS-001',120,1,1)",
        params![folder],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,content_hash) VALUES('a',1,?1,?2,'SSIS-001.mp4','ssis-001.mp4','file','video',1000,'gcid-video')",
        params![format!("{folder}-v"), folder],
    )
    .unwrap();
    Harness {
        _dir: dir,
        store,
        conn,
    }
}

fn worker(
    store: &Arc<dyn LibraryStore>,
    source: &Arc<FakeSource>,
    cloud: FakeCloud,
    staging: FakeStaging,
) -> SubtitleWorker {
    SubtitleWorker::new(
        store.clone(),
        source.clone() as Arc<dyn SubtitleSourcePort>,
        Arc::new(cloud),
        Arc::new(staging),
        "sess".into(),
        "a".into(),
        Arc::new(tokio::sync::Mutex::new(())),
    )
}

fn job_state(
    store: &Arc<dyn LibraryStore>,
    folder: &str,
) -> (SubtitleJobState, Option<String>, Option<String>, u32) {
    let jobs = store.subtitle_jobs("a", &[folder.to_owned()]).unwrap();
    let job = jobs
        .into_iter()
        .find(|job| job.folder_id == folder)
        .unwrap();
    (job.state, job.source, job.lang, job.attempts)
}

fn cloud(entries: Vec<CloudEntry>) -> (FakeCloud, FakeStaging, Arc<Mutex<CloudState>>) {
    let state = Arc::new(Mutex::new(CloudState {
        entries,
        ..Default::default()
    }));
    (
        FakeCloud {
            state: state.clone(),
        },
        FakeStaging {
            state: state.clone(),
        },
        state,
    )
}

fn empty_cloud() -> (FakeCloud, FakeStaging, Arc<Mutex<CloudState>>) {
    cloud(vec![])
}

#[tokio::test(start_paused = true)]
async fn subtitle_worker_pending_to_done() {
    let harness = harness("w1");
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    let source = FakeSource::new(Behavior::Found);
    let (cloud, staging, _) = empty_cloud();
    worker(&harness.store, &source, cloud, staging)
        .drain()
        .await
        .unwrap();
    let (state, source_name, lang, _) = job_state(&harness.store, "w1");
    assert_eq!(state, SubtitleJobState::Done);
    assert_eq!(source_name.as_deref(), Some("xunlei"));
    assert_eq!(lang.as_deref(), Some("zh-Hans"));
    assert_eq!(source.calls.load(SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn subtitle_worker_none_when_no_source() {
    let harness = harness("w1");
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    let source = FakeSource::new(Behavior::Empty);
    let (cloud, staging, _) = empty_cloud();
    worker(&harness.store, &source, cloud, staging)
        .drain()
        .await
        .unwrap();
    let (state, _, _, _) = job_state(&harness.store, "w1");
    assert_eq!(state, SubtitleJobState::None);
    assert_eq!(source.calls.load(SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn subtitle_worker_failed_retries_max_3() {
    let harness = harness("w1");
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    let source = FakeSource::new(Behavior::Fail);
    let (cloud, staging, _) = empty_cloud();
    worker(&harness.store, &source, cloud, staging)
        .drain()
        .await
        .unwrap();
    let (state, _, _, attempts) = job_state(&harness.store, "w1");
    assert_eq!(state, SubtitleJobState::Failed);
    assert_eq!(attempts, 3);
    assert_eq!(source.calls.load(SeqCst), 3);
}

#[tokio::test(start_paused = true)]
async fn subtitle_worker_resets_running_on_start() {
    let harness = harness("w1");
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    harness
        .conn
        .execute("UPDATE library_subtitle_jobs SET state='running'", [])
        .unwrap();
    let source = FakeSource::new(Behavior::Empty);
    let (cloud, staging, _) = empty_cloud();
    worker(&harness.store, &source, cloud, staging)
        .drain()
        .await
        .unwrap();
    // The crashed `running` row came back to `pending` and was processed.
    let (state, _, _, _) = job_state(&harness.store, "w1");
    assert_eq!(state, SubtitleJobState::None);
    assert_eq!(source.calls.load(SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn subtitle_existing_file_short_circuits() {
    let harness = harness("w1");
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    let source = FakeSource::new(Behavior::Found);
    let (cloud, staging, _) = cloud(vec![CloudEntry {
        id: "existing".into(),
        name: "already.srt".into(),
        sha1: String::new(),
        folder: false,
        width: None,
        height: None,
    }]);
    worker(&harness.store, &source, cloud, staging)
        .drain()
        .await
        .unwrap();
    let (state, source_name, _, _) = job_state(&harness.store, "w1");
    assert_eq!(state, SubtitleJobState::Done);
    assert_eq!(source_name.as_deref(), Some("existing"));
    assert_eq!(source.calls.load(SeqCst), 0);
}

// SCRX-CR-6: re-enqueueing a finished work must keep its recorded source/lang.
#[tokio::test(start_paused = true)]
async fn subtitle_reenqueue_keeps_recorded_source() {
    let harness = harness("w1");
    harness
        .conn
        .execute(
            "INSERT INTO library_subtitle_jobs(account_scope,folder_id,state,source,lang,attempts,updated_at) \
             VALUES('a','w1','done','xunlei','zh-Hans',0,1)",
            [],
        )
        .unwrap();
    harness.store.subtitle_enqueue("a", "w1", 2).unwrap();
    let (state, source, _, _) = job_state(&harness.store, "w1");
    assert_eq!(state, SubtitleJobState::Pending);
    assert_eq!(source.as_deref(), Some("xunlei"));

    // The worker sees the already-present file and keeps the real source.
    let found = FakeSource::new(Behavior::Found);
    let (cloud, staging, _) = cloud(vec![CloudEntry {
        id: "existing".into(),
        name: "already.srt".into(),
        sha1: String::new(),
        folder: false,
        width: None,
        height: None,
    }]);
    worker(&harness.store, &found, cloud, staging)
        .drain()
        .await
        .unwrap();
    let (state, source, lang, _) = job_state(&harness.store, "w1");
    assert_eq!(state, SubtitleJobState::Done);
    assert_eq!(source.as_deref(), Some("xunlei"));
    assert_eq!(lang.as_deref(), Some("zh-Hans"));
}

// SCRX-CR-7: a subtitle that lands between the first listing and the upload
// is detected by the pre-upload re-list, so no duplicate is uploaded.
#[tokio::test(start_paused = true)]
async fn subtitle_upload_relist_skips_landed_file() {
    let harness = harness("w1");
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    let (cloud, staging, state) = empty_cloud();
    let source = FakeSource::landing(Behavior::Found, state.clone());
    worker(&harness.store, &source, cloud, staging)
        .drain()
        .await
        .unwrap();
    let (job, source_name, _, _) = job_state(&harness.store, "w1");
    assert_eq!(job, SubtitleJobState::Done);
    assert_eq!(source_name.as_deref(), Some("xunlei"));
    assert!(
        state.lock().unwrap().enqueued.is_empty(),
        "the landed file must not be uploaded again"
    );
}

// SCRX-CR-8: a main video one folder deep takes its subtitle into that folder.
#[tokio::test(start_paused = true)]
async fn subtitle_targets_nested_main_video_folder() {
    let harness = harness("w1");
    harness
        .conn
        .execute(
            "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,content_hash) \
             VALUES('a',1,'w1-sub','w1','sub','sub','folder','folder',NULL,NULL)",
            [],
        )
        .unwrap();
    harness
        .conn
        .execute(
            "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,content_hash) \
             VALUES('a',1,'w1-nested','w1-sub','SSIS-001.mp4','ssis-001.mp4','file','video',2000000,'gcid-nested')",
            [],
        )
        .unwrap();
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    let source = FakeSource::new(Behavior::Found);
    let (cloud, staging, state) = empty_cloud();
    worker(&harness.store, &source, cloud, staging)
        .drain()
        .await
        .unwrap();
    let (job, _, _, _) = job_state(&harness.store, "w1");
    assert_eq!(job, SubtitleJobState::Done);
    assert_eq!(
        state.lock().unwrap().enqueued,
        vec!["w1-sub".to_string()],
        "the upload must target the main video's own folder"
    );
}

// SCRX-CR-2: the commit -> enqueue contract, over a real LibraryService and a
// loose video that Organize moves under the code folder.
#[tokio::test]
async fn library_commit_with_subtitles_enqueues_organized_folders() {
    let with = library_support::Harness::new().await;
    with.loose();
    let (job, _) = with.preview().await;
    with.commit_with_subtitles(&job, false, true).await.unwrap();
    assert_eq!(
        subtitle_rows(&with.path()),
        vec![("ABC-123".to_string(), "pending".to_string())],
        "the job follows the organized folder, not the original root"
    );

    let without = library_support::Harness::new().await;
    without.loose();
    let (job, _) = without.preview().await;
    without
        .commit_with_subtitles(&job, false, false)
        .await
        .unwrap();
    assert!(
        subtitle_rows(&without.path()).is_empty(),
        "with_subtitles=false must not enqueue"
    );
}

fn subtitle_rows(path: &Path) -> Vec<(String, String)> {
    let conn = Connection::open(path).unwrap();
    let mut statement = conn
        .prepare("SELECT folder_id,state FROM library_subtitle_jobs ORDER BY folder_id")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

// SCRX R1: the service entry point `commit` calls for landed works. The real
// commit path itself is covered by
// `library_commit_with_subtitles_enqueues_organized_folders`.
mod commit_enqueue_support {
    use mypikpak_core::{
        capability::{AdapterKind, CapabilityService},
        session::{
            AuthLaunchTicket, AuthRemote, CredentialStore, DeviceLoginPoll, DeviceLoginTicket,
            LOGIN_OPERATION, PortResult, SessionService, StoredCredential,
        },
    };
    use mypikpak_domain::error::DomainError;
    use mypikpak_domain::session::{AccountScope, AttemptId};
    use std::sync::Mutex;

    const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");

    pub struct Creds(pub Mutex<Option<StoredCredential>>);
    impl CredentialStore for Creds {
        fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
            Box::pin(async { Ok(self.0.lock().unwrap().clone()) })
        }
        fn save<'a>(&'a self, value: &'a StoredCredential) -> PortResult<'a, ()> {
            Box::pin(async move {
                *self.0.lock().unwrap() = Some(value.clone());
                Ok(())
            })
        }
        fn clear(&self) -> PortResult<'_, ()> {
            Box::pin(async {
                *self.0.lock().unwrap() = None;
                Ok(())
            })
        }
        fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
            Box::pin(async { Ok(None) })
        }
        fn write_revocation<'a>(&'a self, _account: &'a AccountScope) -> PortResult<'a, ()> {
            Box::pin(async { Ok(()) })
        }
        fn remove_revocation(&self) -> PortResult<'_, ()> {
            Box::pin(async { Ok(()) })
        }
    }

    pub struct Auth;
    impl AuthRemote for Auth {
        fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, StoredCredential> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
            Box::pin(async { Ok(()) })
        }
        fn sign_in_password<'a>(
            &'a self,
            _username: &'a str,
            _password: &'a str,
        ) -> PortResult<'a, StoredCredential> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn send_phone_code<'a>(&'a self, _: &'a AttemptId, _: &'a str) -> PortResult<'a, ()> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn sign_in_phone_code<'a>(
            &'a self,
            _: &'a AttemptId,
            _: &'a str,
        ) -> PortResult<'a, StoredCredential> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn begin_device_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, DeviceLoginTicket> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn poll_device_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, DeviceLoginPoll> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn refresh_tokens<'a>(
            &'a self,
            account: &'a AccountScope,
            _refresh: &'a str,
        ) -> PortResult<'a, StoredCredential> {
            Box::pin(async move {
                Ok(StoredCredential {
                    account_scope: account.clone(),
                    account_label: account.clone(),
                    access_token: "access".into(),
                    refresh_token: "refresh".into(),
                })
            })
        }
        fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
            Box::pin(async { Ok(()) })
        }
    }

    pub fn service(
        store: std::sync::Arc<dyn mypikpak_core::library::ports::LibraryStore>,
    ) -> (
        std::sync::Arc<SessionService>,
        mypikpak_core::library::LibraryService,
    ) {
        let creds = std::sync::Arc::new(Creds(Mutex::new(Some(StoredCredential {
            account_scope: "a".into(),
            account_label: "a".into(),
            access_token: "access".into(),
            refresh_token: "refresh".into(),
        }))));
        let capability = std::sync::Arc::new(
            CapabilityService::new(CATALOG, &[(LOGIN_OPERATION, AdapterKind::Fake)]).unwrap(),
        );
        let session = std::sync::Arc::new(SessionService::new(
            "test".into(),
            capability,
            Some(std::sync::Arc::new(Auth)),
            creds,
        ));
        let library = mypikpak_core::library::LibraryService::new(session.clone(), store);
        (session, library)
    }
}

#[tokio::test]
async fn library_scrape_commit_with_subtitles_enqueues() {
    use commit_enqueue_support::service;

    let harness = harness("w1");
    let (session, library) = service(harness.store.clone());
    let projection = session.restore_or_get_session().await.unwrap();
    let session_id = projection.session.expect("committed session").session_id;

    library
        .subtitle_enqueue(&session_id, &["w1".to_owned()])
        .unwrap();

    let jobs = harness
        .store
        .subtitle_jobs("a", &["w1".to_owned()])
        .unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].folder_id, "w1");
    assert_eq!(jobs[0].state, SubtitleJobState::Pending);
    assert_eq!(jobs[0].attempts, 0);
}

// Fresh request id per subtitle upload attempt: a transient failure retries
// with a new id, matching the legacy RandomState id behavior.
#[tokio::test(start_paused = true)]
async fn subtitle_upload_retry_issues_fresh_request() {
    let harness = harness("w1");
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    let source = FakeSource::new(Behavior::Found);
    let (cloud, staging, state) = empty_cloud();
    state
        .lock()
        .unwrap()
        .outcomes
        .push_back(UploadOutcome::Failed {
            code: "network_failed".into(),
        });
    worker(&harness.store, &source, cloud, staging)
        .drain()
        .await
        .unwrap();
    let (job, _, _, _) = job_state(&harness.store, "w1");
    assert_eq!(job, SubtitleJobState::Done);
    let requests = state.lock().unwrap().requests.clone();
    assert_eq!(requests.len(), 2, "the failed attempt was retried once");
    assert!(requests[0].starts_with("lib:sub:"));
    assert_ne!(
        requests[0], requests[1],
        "each upload attempt must issue a fresh request id"
    );
}

/// ORG-4 (LIB-B38 ruling): the library write lock stays free while the worker
/// waits for a subtitle site, so a scrape write gets through.
#[tokio::test]
async fn subtitle_look_up_does_not_hold_the_library_write_lock() {
    struct GatedSource {
        entered: Notify,
        release: Notify,
    }
    impl SubtitleSourcePort for GatedSource {
        fn find<'a>(&'a self, _: SubtitleQuery<'a>) -> LibraryFuture<'a, Option<PickedSubtitle>> {
            Box::pin(async move {
                self.entered.notify_one();
                self.release.notified().await;
                Ok(Some(picked()))
            })
        }
    }

    let harness = harness("w1");
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    let source = Arc::new(GatedSource {
        entered: Notify::new(),
        release: Notify::new(),
    });
    let (cloud, staging, _) = empty_cloud();
    let writes = Arc::new(tokio::sync::Mutex::new(()));
    let worker = SubtitleWorker::new(
        harness.store.clone(),
        source.clone() as Arc<dyn SubtitleSourcePort>,
        Arc::new(cloud),
        Arc::new(staging),
        "sess".into(),
        "a".into(),
        Arc::clone(&writes),
    );
    let task = tokio::spawn(async move { worker.drain().await });
    tokio::time::timeout(std::time::Duration::from_secs(2), source.entered.notified())
        .await
        .expect("the subtitle look-up opened");
    // The look-up is open; a scrape write must take the library lock at once.
    let guard = tokio::time::timeout(std::time::Duration::from_millis(100), writes.lock())
        .await
        .expect("the library write lock is free while a look-up is open");
    drop(guard);
    source.release.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(2), task)
        .await
        .expect("the subtitle worker finished")
        .unwrap()
        .unwrap();
    let (state, _, _, _) = job_state(&harness.store, "w1");
    assert_eq!(state, SubtitleJobState::Done);
}

/// SPC-B01/B02/B03: a subtitle upload refused by the quota keeps the shared
/// code, is not retried by itself, and leaves the later work pending.
#[tokio::test(start_paused = true)]
async fn spc_b01_b02_subtitle_quota_refusal_keeps_code_and_stops() {
    let harness = harness("w1");
    harness
        .conn
        .execute(
            "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,runtime_min,discovered_at,updated_at) VALUES('a','w2','r','scraped',1,'SSIS-002',120,1,1)",
            [],
        )
        .unwrap();
    harness
        .conn
        .execute(
            "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,content_hash) VALUES('a',1,'w2-v','w2','SSIS-002.mp4','ssis-002.mp4','file','video',1000,'gcid-video-2')",
            [],
        )
        .unwrap();
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    harness.store.subtitle_enqueue("a", "w2", 2).unwrap();
    let source = FakeSource::new(Behavior::Found);
    let (cloud, staging, state) = empty_cloud();
    state
        .lock()
        .unwrap()
        .outcomes
        .push_back(UploadOutcome::Failed {
            code: "drive_space_full".into(),
        });
    worker(&harness.store, &source, cloud, staging)
        .drain()
        .await
        .unwrap();
    let jobs = harness
        .store
        .subtitle_jobs("a", &["w1".to_owned(), "w2".to_owned()])
        .unwrap();
    let first = jobs.iter().find(|job| job.folder_id == "w1").unwrap();
    assert_eq!(first.state, SubtitleJobState::Failed);
    assert_eq!(first.error_code.as_deref(), Some("drive_space_full"));
    assert_eq!(first.attempts, 1);
    let second = jobs.iter().find(|job| job.folder_id == "w2").unwrap();
    assert_eq!(second.state, SubtitleJobState::Failed);
    assert_eq!(second.error_code.as_deref(), Some("drive_space_full"));
    assert_eq!(second.attempts, 0);
    assert_eq!(state.lock().unwrap().requests.len(), 1);
    assert_eq!(source.calls.load(SeqCst), 1);

    // SPC-B01: a restart never starts another job by itself.
    worker(
        &harness.store,
        &source,
        FakeCloud {
            state: state.clone(),
        },
        FakeStaging {
            state: state.clone(),
        },
    )
    .drain()
    .await
    .unwrap();
    assert_eq!(state.lock().unwrap().requests.len(), 1);
    assert_eq!(source.calls.load(SeqCst), 1);
}

/// SPC-F4/B01/B03: a quota refusal from a list call marks this job and every
/// waiting one failed with the same code and stops.
#[tokio::test(start_paused = true)]
async fn spc_b01_subtitle_list_quota_refusal_marks_all_waiting_failed() {
    let harness = harness("w1");
    harness
        .conn
        .execute(
            "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,runtime_min,discovered_at,updated_at) VALUES('a','w2','r','scraped',1,'SSIS-002',120,1,1)",
            [],
        )
        .unwrap();
    harness
        .conn
        .execute(
            "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,content_hash) VALUES('a',1,'w2-v','w2','SSIS-002.mp4','ssis-002.mp4','file','video',1000,'gcid-video-2')",
            [],
        )
        .unwrap();
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    harness.store.subtitle_enqueue("a", "w2", 2).unwrap();
    let source = FakeSource::new(Behavior::Found);
    let (cloud, staging, state) = empty_cloud();
    state
        .lock()
        .unwrap()
        .list_errors
        .push_back(DomainError::DriveSpaceFull);
    worker(&harness.store, &source, cloud, staging)
        .drain()
        .await
        .unwrap();
    let jobs = harness
        .store
        .subtitle_jobs("a", &["w1".to_owned(), "w2".to_owned()])
        .unwrap();
    assert!(jobs.iter().all(|job| {
        job.state == SubtitleJobState::Failed
            && job.error_code.as_deref() == Some("drive_space_full")
    }));
    assert_eq!(source.calls.load(SeqCst), 0);
    assert!(state.lock().unwrap().requests.is_empty());
}

#[tokio::test(start_paused = true)]
async fn lc104_subtitles_report_once_when_the_queue_is_empty() {
    let h = harness("w1");
    h.store.subtitle_enqueue("a", "w1", 1).unwrap();
    h.store.subtitle_enqueue("a", "missing", 2).unwrap();
    let source = FakeSource::new(Behavior::Found);
    let (cloud, staging, _) = empty_cloud();
    let terminal = Arc::new(mypikpak_core::library::TerminalReports::default());
    let mut reports = terminal.subscribe();
    let worker = worker(&h.store, &source, cloud, staging).with_terminal(terminal);
    worker.drain().await.unwrap();
    assert_eq!(
        reports.try_recv().unwrap().source,
        mypikpak_domain::settings::TerminalSource::LibrarySubtitle {
            found: 1,
            none: 1,
            failed: 0
        }
    );
    assert!(reports.try_recv().is_err());
    worker.drain().await.unwrap();
    assert!(reports.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn lc104_an_empty_drain_reports_nothing() {
    let h = harness("w1");
    let source = FakeSource::new(Behavior::Empty);
    let (cloud, staging, _) = empty_cloud();
    let terminal = Arc::new(mypikpak_core::library::TerminalReports::default());
    let mut reports = terminal.subscribe();
    let worker = worker(&h.store, &source, cloud, staging).with_terminal(terminal);
    worker.drain().await.unwrap();
    assert!(reports.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn lc104_subtitle_retries_report_one_failure() {
    let h = harness("w1");
    h.store.subtitle_enqueue("a", "w1", 1).unwrap();
    let source = FakeSource::new(Behavior::Fail);
    let (cloud, staging, _) = empty_cloud();
    let terminal = Arc::new(mypikpak_core::library::TerminalReports::default());
    let mut reports = terminal.subscribe();
    let worker = worker(&h.store, &source, cloud, staging).with_terminal(terminal);
    worker.drain().await.unwrap();
    let report = reports.try_recv().unwrap();
    assert_eq!(
        report.kind,
        mypikpak_domain::settings::NotificationKind::TaskFailed
    );
    assert_eq!(
        report.source,
        mypikpak_domain::settings::TerminalSource::LibrarySubtitle {
            found: 0,
            none: 0,
            failed: 1,
        }
    );
    assert!(reports.try_recv().is_err());
}
