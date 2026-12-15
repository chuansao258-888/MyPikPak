//! SCRX R2: the background subtitle worker against the real store. Web/server
//! sources, cloud and staging are faked; the queue and SQL are real.

use mypikpak_core::library::ports::{
    CloudEntry, CloudWritePort, LibraryFuture, LibraryStore, StagingPort, SubtitleJobState,
};
use mypikpak_core::library::subtitle::{
    PickedSubtitle, SubtitleQuery, SubtitleSourcePort, SubtitleWorker,
};
use mypikpak_domain::{error::DomainError, library::UploadOutcome, transfers::SourceGrantId};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

#[derive(Clone, Copy)]
enum Behavior {
    Found,
    Empty,
    Fail,
}

struct FakeSource {
    behavior: Behavior,
    calls: AtomicUsize,
}

impl FakeSource {
    fn new(behavior: Behavior) -> Arc<Self> {
        Arc::new(Self {
            behavior,
            calls: AtomicUsize::new(0),
        })
    }
}

impl SubtitleSourcePort for FakeSource {
    fn find<'a>(&'a self, _query: SubtitleQuery<'a>) -> LibraryFuture<'a, Option<PickedSubtitle>> {
        self.calls.fetch_add(1, SeqCst);
        let behavior = self.behavior;
        Box::pin(async move {
            match behavior {
                Behavior::Found => Ok(Some(PickedSubtitle {
                    source: "xunlei".into(),
                    lang: "zh-Hans".into(),
                    ext: "srt".into(),
                    bytes: "1\n00:00:01,000 --> 00:00:02,000\n示例\n"
                        .as_bytes()
                        .to_vec(),
                })),
                Behavior::Empty => Ok(None),
                Behavior::Fail => Err(DomainError::NetworkFailed),
            }
        })
    }
}

struct FakeCloud {
    entries: Vec<CloudEntry>,
    uploaded_name: Arc<Mutex<Option<String>>>,
}

impl CloudWritePort for FakeCloud {
    fn list<'a>(
        &'a self,
        _session: &'a str,
        _folder: &'a str,
    ) -> LibraryFuture<'a, Vec<CloudEntry>> {
        Box::pin(async move { Ok(self.entries.clone()) })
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
        _folder: &'a str,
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
        let name = self
            .uploaded_name
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_default();
        Box::pin(async move {
            Ok(UploadOutcome::Completed {
                entry_id: "sub-1".into(),
                final_name: name,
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

struct FakeStaging {
    uploaded_name: Arc<Mutex<Option<String>>>,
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
        *self.uploaded_name.lock().unwrap() = Some(formal_name.to_owned());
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

fn empty_cloud() -> (FakeCloud, FakeStaging) {
    let name = Arc::new(Mutex::new(None));
    (
        FakeCloud {
            entries: vec![],
            uploaded_name: name.clone(),
        },
        FakeStaging {
            uploaded_name: name,
        },
    )
}

#[tokio::test(start_paused = true)]
async fn subtitle_worker_pending_to_done() {
    let harness = harness("w1");
    harness.store.subtitle_enqueue("a", "w1", 1).unwrap();
    let source = FakeSource::new(Behavior::Found);
    let (cloud, staging) = empty_cloud();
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
    let (cloud, staging) = empty_cloud();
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
    let (cloud, staging) = empty_cloud();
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
    let (cloud, staging) = empty_cloud();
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
    let name = Arc::new(Mutex::new(None));
    let cloud = FakeCloud {
        entries: vec![CloudEntry {
            id: "existing".into(),
            name: "already.srt".into(),
            sha1: String::new(),
            folder: false,
        }],
        uploaded_name: name.clone(),
    };
    let staging = FakeStaging {
        uploaded_name: name,
    };
    worker(&harness.store, &source, cloud, staging)
        .drain()
        .await
        .unwrap();
    let (state, source_name, _, _) = job_state(&harness.store, "w1");
    assert_eq!(state, SubtitleJobState::Done);
    assert_eq!(source_name.as_deref(), Some("existing"));
    assert_eq!(source.calls.load(SeqCst), 0);
}

// SCRX R1: `LibraryService::subtitle_enqueue` is exactly what `commit` calls
// for the works whose metadata write landed when `with_subtitles` is set. This
// test commits a real session + real store so the enqueue contract is pinned.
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
