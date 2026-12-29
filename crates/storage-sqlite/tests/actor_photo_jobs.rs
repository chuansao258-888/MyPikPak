#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[allow(dead_code)]
mod library_support;
#[path = "../../core/tests/session_common/mod.rs"]
#[allow(dead_code, unused_imports)]
mod session_common;

use mypikpak_core::{
    library::{
        LibraryService, LibraryStore,
        photos::{ActorPhotoProgress, ActorPhotoRunState, PhotoJobs},
        ports::{LibraryFuture, PhotoActor, PhotoSources, WorkPhotos},
    },
    session::SessionService,
};
use mypikpak_domain::{
    error::DomainError,
    library::{
        CoverSource, NfoMetadata, ScrapeCandidate, ScrapeOutcome, ScrapeSourceKind, WriteOp,
        WriteOpPayload, WriteOpStep,
    },
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use session_common::{Fixture, login, logout_session};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, atomic::Ordering::SeqCst},
    time::Duration,
};
use tokio::sync::{mpsc::UnboundedReceiver, oneshot};

type Gate = (oneshot::Sender<()>, oneshot::Receiver<()>);

#[derive(Default)]
struct FakeState {
    work_calls: Vec<String>,
    dmm_calls: Vec<String>,
    fetch_calls: Vec<String>,
    calls: Vec<String>,
    answers: HashMap<String, WorkPhotos>,
    dmm_answers: HashMap<String, PhotoActor>,
    fail_codes: HashMap<String, DomainError>,
    fail_dmm: HashMap<String, DomainError>,
    fail_fetches: HashMap<String, DomainError>,
    closed_codes: HashSet<String>,
    work_gates: HashMap<String, Gate>,
    dmm_gates: HashMap<String, Gate>,
    fetch_gates: HashMap<String, Gate>,
}

struct FakeSources {
    state: Mutex<FakeState>,
}

impl FakeSources {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(FakeState::default()),
        })
    }

    /// The allowance of an hour is used up, or a look-up is open (LC89-R2).
    fn skip_code(&self, code: &str) {
        self.state.lock().unwrap().answers.insert(
            code.into(),
            WorkPhotos {
                javdb_skipped: true,
                ..Default::default()
            },
        );
    }

    fn answer(&self, code: &str, actors: Vec<PhotoActor>, javdb_closed: bool) {
        self.state.lock().unwrap().answers.insert(
            code.into(),
            WorkPhotos {
                actors,
                javdb_closed,
                javdb_skipped: false,
            },
        );
    }

    fn fail_code(&self, code: &str, error: DomainError) {
        self.state
            .lock()
            .unwrap()
            .fail_codes
            .insert(code.into(), error);
    }

    fn dmm_answer(&self, name: &str, actor: PhotoActor) {
        self.state
            .lock()
            .unwrap()
            .dmm_answers
            .insert(name.into(), actor);
    }

    fn close_code(&self, code: &str) {
        self.state.lock().unwrap().closed_codes.insert(code.into());
    }

    fn fail_dmm(&self, code: &str, error: DomainError) {
        self.state
            .lock()
            .unwrap()
            .fail_dmm
            .insert(code.into(), error);
    }

    fn fail_fetch(&self, photo: &str, error: DomainError) {
        self.state
            .lock()
            .unwrap()
            .fail_fetches
            .insert(photo.into(), error);
    }

    fn gate_work(&self, code: &str) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        self.state
            .lock()
            .unwrap()
            .work_gates
            .insert(code.into(), (entered_tx, release_rx));
        (entered_rx, release_tx)
    }

    fn gate_dmm(&self, code: &str) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        self.state
            .lock()
            .unwrap()
            .dmm_gates
            .insert(code.into(), (entered_tx, release_rx));
        (entered_rx, release_tx)
    }

    fn gate_fetch(&self, photo: &str) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        self.state
            .lock()
            .unwrap()
            .fetch_gates
            .insert(photo.into(), (entered_tx, release_rx));
        (entered_rx, release_tx)
    }

    fn work_calls(&self) -> Vec<String> {
        self.state.lock().unwrap().work_calls.clone()
    }

    fn fetch_calls(&self) -> Vec<String> {
        self.state.lock().unwrap().fetch_calls.clone()
    }

    fn dmm_calls(&self) -> Vec<String> {
        self.state.lock().unwrap().dmm_calls.clone()
    }

    fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }
}

impl PhotoSources for FakeSources {
    fn work_photos<'a>(
        &'a self,
        code: &'a str,
        _kind: Option<mypikpak_core::library::CodeKind>,
    ) -> LibraryFuture<'a, WorkPhotos> {
        let (result, gate) = {
            let mut state = self.state.lock().unwrap();
            state.work_calls.push(code.to_owned());
            state.calls.push(format!("javdb:{code}"));
            let gate = state.work_gates.remove(code);
            let result = if let Some(error) = state.fail_codes.get(code).copied() {
                Err(error)
            } else if let Some(answer) = state.answers.get(code).cloned() {
                Ok(answer)
            } else {
                Ok(WorkPhotos {
                    actors: Vec::new(),
                    javdb_closed: state.closed_codes.contains(code),
                    javdb_skipped: false,
                })
            };
            (result, gate)
        };
        Box::pin(async move {
            if let Some((entered, release)) = gate {
                let _ = entered.send(());
                let _ = release.await;
            }
            result
        })
    }

    fn dmm_photo_of<'a>(&'a self, name: &'a str) -> LibraryFuture<'a, Option<PhotoActor>> {
        let (result, gate) = {
            let mut state = self.state.lock().unwrap();
            state.dmm_calls.push(name.to_owned());
            state.calls.push(format!("dmm:{name}"));
            let gate = state.dmm_gates.remove(name);
            let result = state
                .fail_dmm
                .get(name)
                .copied()
                .map_or_else(|| Ok(state.dmm_answers.get(name).cloned()), Err);
            (result, gate)
        };
        Box::pin(async move {
            if let Some((entered, release)) = gate {
                let _ = entered.send(());
                let _ = release.await;
            }
            result
        })
    }

    // reuse-ignore: test double for APH-R5 PhotoSources::fetch
    fn fetch<'a>(&'a self, photo: &'a str) -> LibraryFuture<'a, Vec<u8>> {
        let (result, gate) = {
            let mut state = self.state.lock().unwrap();
            state.fetch_calls.push(photo.to_owned());
            let gate = state.fetch_gates.remove(photo);
            let result = state
                .fail_fetches
                .get(photo)
                .copied()
                .map_or_else(|| Ok(vec![9, 8, 7]), Err);
            (result, gate)
        };
        Box::pin(async move {
            if let Some((entered, release)) = gate {
                let _ = entered.send(());
                let _ = release.await;
            }
            result
        })
    }
}

struct Env {
    _dir: tempfile::TempDir,
    store: Arc<SqliteTransferStore>,
    service: Arc<LibraryService>,
    session: Arc<SessionService>,
    sid: String,
    sources: Arc<FakeSources>,
}

async fn make_env(sql: &str) -> Env {
    let auth = Fixture::default();
    let session = auth.build("actor-photos");
    let sid = login(&auth, &session, "a").await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite3");
    let store = Arc::new(SqliteTransferStore::open(&path).unwrap());
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(sql)
        .unwrap();
    let sources = FakeSources::new();
    let service = Arc::new(LibraryService::new(session.clone(), store.clone()));
    service.attach_photo_jobs(Arc::new(PhotoJobs::new(sources.clone())));
    Env {
        _dir: dir,
        store,
        service,
        session,
        sid,
        sources,
    }
}

async fn run_to_end(env: &Env, request: &str) -> (String, u64, Vec<ActorPhotoProgress>) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let started = env
        .service
        .actor_photos_start(&env.sid, request, tx)
        .unwrap();
    let mut events = Vec::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("actor photo job did not finish")
            .unwrap();
        let terminal = event.state != ActorPhotoRunState::Running;
        events.push(event);
        if terminal {
            break;
        }
    }
    (started.job_id, started.total, events)
}

fn two_actors_sql() -> &'static str {
    "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES
       ('a','w1','r','scraped',1,'SSIS-001',1,1),
       ('a','w2','r','scraped',1,'SSIS-002',2,1),
       ('a','w3','r','scraped',1,'SSIS-003',3,1);
     INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES
       (1,'a','actor','葵つかさ','葵つかさ'),
       (2,'a','actor','乙白さやか','乙白さやか'),
       (3,'a','actor','平田司','平田司');
     INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES
       ('a','w1',1,'actor',0),('a','w1',2,'actor',1),('a','w2',3,'actor',0);"
}

#[tokio::test]
async fn aph_r4_one_code_serves_two_actors_with_one_request() {
    let env = make_env(two_actors_sql()).await;
    env.sources.answer(
        "SSIS-001",
        vec![
            PhotoActor {
                name: "葵つかさ".into(),
                photo: "https://c0.jdbstatic.com/avatars/a5/A5yq.jpg".into(),
            },
            PhotoActor {
                name: "乙白さやか".into(),
                photo: "https://c0.jdbstatic.com/avatars/ag/AGR0.jpg".into(),
            },
        ],
        false,
    );
    env.sources.answer(
        "SSIS-002",
        vec![PhotoActor {
            name: "平田司".into(),
            photo: "https://c0.jdbstatic.com/avatars/8v/8VNb9.jpg".into(),
        }],
        false,
    );
    let (job_id, total, events) = run_to_end(&env, "r1").await;
    assert!(!job_id.is_empty());
    assert_eq!(total, 3);
    let last = events.last().unwrap();
    assert_eq!(last.state, ActorPhotoRunState::Done);
    assert_eq!(
        (last.done, last.total, last.found, last.remaining),
        (3, 3, 3, 0)
    );
    assert!(!last.changed.is_empty());
    assert_eq!(env.sources.work_calls(), ["SSIS-001", "SSIS-002"]);
    assert_eq!(env.sources.fetch_calls().len(), 3);
    for folded in ["葵つかさ", "乙白さやか", "平田司"] {
        assert_eq!(
            env.store.actor_photo("a", folded).unwrap(),
            Some(vec![9, 8, 7])
        );
    }
    assert_eq!(
        env.store
            .missing_photo_count("a", env.store.now_ms())
            .unwrap(),
        0
    );
    let rows = env.service.actor_photo_urls(&env.sid, &[1, 2, 3]).unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.photo_at > 0));
}

#[tokio::test]
async fn aph_r7_same_request_id_same_job_conflict_and_second_run() {
    let env = make_env(two_actors_sql()).await;
    env.sources.answer(
        "SSIS-001",
        vec![PhotoActor {
            name: "葵つかさ".into(),
            photo: "https://c0.jdbstatic.com/avatars/a5/A5yq.jpg".into(),
        }],
        false,
    );
    env.sources.answer(
        "SSIS-002",
        vec![PhotoActor {
            name: "乙白さやか".into(),
            photo: "https://c0.jdbstatic.com/avatars/ag/AGR0.jpg".into(),
        }],
        false,
    );
    let (entered, release) = env.sources.gate_work("SSIS-001");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let first = env
        .service
        .actor_photos_start(&env.sid, "same", tx.clone())
        .unwrap();
    entered.await.unwrap();
    let repeated = env
        .service
        .actor_photos_start(&env.sid, "same", tx.clone())
        .unwrap();
    assert_eq!(repeated.job_id, first.job_id);
    assert_eq!(repeated.total, first.total);
    let conflict = env
        .service
        .actor_photos_start(&env.sid, "other", tx)
        .unwrap_err();
    assert_eq!(conflict, DomainError::RequestConflict);
    release.send(()).unwrap();
    wait_terminal(&mut rx).await;
    // Same request id after its end still answers the same job id; a new one
    // starts a fresh run.
    let (tx2, _rx2) = tokio::sync::mpsc::unbounded_channel();
    let after = env
        .service
        .actor_photos_start(&env.sid, "same", tx2)
        .unwrap();
    assert_eq!(after.job_id, first.job_id);
    assert_eq!(after.total, first.total);
    let (tx3, mut rx3) = tokio::sync::mpsc::unbounded_channel();
    let fresh = env
        .service
        .actor_photos_start(&env.sid, "new", tx3)
        .unwrap();
    assert_ne!(fresh.job_id, first.job_id);
    wait_terminal(&mut rx3).await;
}

async fn wait_terminal(rx: &mut UnboundedReceiver<ActorPhotoProgress>) -> ActorPhotoProgress {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("job did not finish")
            .unwrap();
        if event.state != ActorPhotoRunState::Running {
            return event;
        }
    }
}

#[tokio::test]
async fn aph_r7_cancel_during_a_waiting_request_stops_without_saving() {
    let env = make_env(two_actors_sql()).await;
    let (entered, release) = env.sources.gate_work("SSIS-001");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let started = env
        .service
        .actor_photos_start(&env.sid, "cancel", tx)
        .unwrap();
    entered.await.unwrap();
    env.service
        .actor_photos_cancel(&env.sid, &started.job_id)
        .unwrap();
    release.send(()).unwrap();
    let last = wait_terminal(&mut rx).await;
    assert_eq!(last.state, ActorPhotoRunState::Stopped);
    assert_eq!(env.store.actor_photo("a", "葵つかさ").unwrap(), None);
    assert_eq!(
        env.store
            .missing_photo_count("a", env.store.now_ms())
            .unwrap(),
        3
    );
}

#[tokio::test]
async fn aph_r7_account_change_during_lookup_and_during_save_drops_late_answers() {
    // During lookup.
    let env = make_env(two_actors_sql()).await;
    let (entered, release) = env.sources.gate_work("SSIS-001");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    env.service
        .actor_photos_start(&env.sid, "lookup", tx)
        .unwrap();
    entered.await.unwrap();
    env.session.logout(logout_session(&env.sid)).await.unwrap();
    release.send(()).unwrap();
    let last = wait_terminal(&mut rx).await;
    assert_eq!(last.state, ActorPhotoRunState::Stopped);
    assert_eq!(
        env.store
            .missing_photo_count("a", env.store.now_ms())
            .unwrap(),
        3
    );

    // During save: the fetch is waiting, the account changes, the late photo
    // is dropped and no row is written.
    let env = make_env(two_actors_sql()).await;
    env.sources.answer(
        "SSIS-001",
        vec![PhotoActor {
            name: "葵つかさ".into(),
            photo: "https://c0.jdbstatic.com/avatars/a5/A5yq.jpg".into(),
        }],
        false,
    );
    let photo = "https://c0.jdbstatic.com/avatars/a5/A5yq.jpg";
    let (entered, release) = env.sources.gate_fetch(photo);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    env.service
        .actor_photos_start(&env.sid, "save", tx)
        .unwrap();
    entered.await.unwrap();
    env.session.logout(logout_session(&env.sid)).await.unwrap();
    release.send(()).unwrap();
    let last = wait_terminal(&mut rx).await;
    assert_eq!(last.state, ActorPhotoRunState::Stopped);
    assert_eq!(env.store.actor_photo("a", "葵つかさ").unwrap(), None);
}

#[tokio::test]
async fn aph_r7_three_network_failures_end_the_run_failed() {
    let sql = "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES
                 ('a','w1','r','scraped',1,'SSIS-001',1,1),
                 ('a','w2','r','scraped',1,'SSIS-002',2,1),
                 ('a','w3','r','scraped',1,'SSIS-003',3,1);
               INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES
                 (1,'a','actor','A','a'),(2,'a','actor','B','b'),(3,'a','actor','C','c');
               INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES
                 ('a','w1',1,'actor',0),('a','w2',2,'actor',0),('a','w3',3,'actor',0);";
    let env = make_env(sql).await;
    env.sources
        .fail_code("SSIS-001", DomainError::NetworkFailed);
    env.sources
        .fail_code("SSIS-002", DomainError::NetworkFailed);
    env.sources
        .fail_code("SSIS-003", DomainError::NetworkFailed);
    // N1: JavDB alone is not the last page source; DMM is down as well.
    for name in ["A", "B", "C"] {
        env.sources.fail_dmm(name, DomainError::NetworkFailed);
    }
    let (_job_id, total, events) = run_to_end(&env, "failures").await;
    assert_eq!(total, 3);
    let last = events.last().unwrap();
    assert_eq!(last.state, ActorPhotoRunState::Failed);
    assert_eq!(last.found, 0);
    assert_eq!(env.sources.work_calls().len(), 3);
    assert_eq!(
        env.store
            .missing_photo_count("a", env.store.now_ms())
            .unwrap(),
        3
    );
}

#[tokio::test]
async fn aph_r7_nothing_missing_total_zero_and_prune_runs() {
    let sql = "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name,work_count) VALUES
                 (1,'a','actor','Gone','gone',0);
               INSERT INTO library_actor_photos(account_scope,folded_name,state,checked_at,work_count,image)
                 VALUES ('a','gone','ok',10,0,X'0102');";
    let env = make_env(sql).await;
    assert_eq!(
        env.store.actor_photo("a", "gone").unwrap(),
        Some(vec![1, 2])
    );
    let (_job_id, total, events) = run_to_end(&env, "empty").await;
    assert_eq!(total, 0);
    assert_eq!(events.last().unwrap().state, ActorPhotoRunState::Done);
    assert_eq!(env.store.actor_photo("a", "gone").unwrap(), None);
    assert!(env.sources.work_calls().is_empty());
    assert_eq!(
        env.store
            .missing_photo_count("a", env.store.now_ms())
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn aph_r4_skipped_javdb_step_leaves_no_none_row() {
    let env = make_env(two_actors_sql()).await;
    // SSIS-001 (two actors) answered with the door closed: no row.
    env.sources.answer("SSIS-001", Vec::new(), true);
    env.sources.answer("SSIS-002", Vec::new(), false);
    let (_job_id, _total, events) = run_to_end(&env, "closed").await;
    let last = events.last().unwrap();
    assert_eq!(last.state, ActorPhotoRunState::Done);
    assert!(last.javdb_closed);
    let now = env.store.now_ms();
    assert_eq!(env.store.missing_photo_count("a", now).unwrap(), 2);
    // The open code with no photo wrote a fresh none row, so only the two
    // skipped actors remain missing.
    assert_eq!(env.store.actor_photo("a", "平田司").unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn aph_r7_cancel_during_a_hanging_work_request_ends_without_release() {
    let env = make_env(two_actors_sql()).await;
    let (entered, _never_released) = env.sources.gate_work("SSIS-001");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let started = env
        .service
        .actor_photos_start(&env.sid, "hang-work", tx)
        .unwrap();
    entered.await.unwrap();
    env.service
        .actor_photos_cancel(&env.sid, &started.job_id)
        .unwrap();
    let last = wait_terminal(&mut rx).await;
    assert_eq!(last.state, ActorPhotoRunState::Stopped);
    assert_eq!(env.store.actor_photo("a", "葵つかさ").unwrap(), None);
    assert_eq!(
        env.store
            .missing_photo_count("a", env.store.now_ms())
            .unwrap(),
        3
    );
}

#[tokio::test(start_paused = true)]
async fn aph_r7_cancel_during_a_hanging_fetch_ends_without_save() {
    let env = make_env(two_actors_sql()).await;
    let photo = "https://c0.jdbstatic.com/avatars/a5/A5yq.jpg";
    env.sources.answer(
        "SSIS-001",
        vec![PhotoActor {
            name: "葵つかさ".into(),
            photo: photo.into(),
        }],
        false,
    );
    let (entered, _never_released) = env.sources.gate_fetch(photo);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let started = env
        .service
        .actor_photos_start(&env.sid, "hang-fetch", tx)
        .unwrap();
    entered.await.unwrap();
    env.service
        .actor_photos_cancel(&env.sid, &started.job_id)
        .unwrap();
    let last = wait_terminal(&mut rx).await;
    assert_eq!(last.state, ActorPhotoRunState::Stopped);
    assert_eq!(env.store.actor_photo("a", "葵つかさ").unwrap(), None);
    assert_eq!(
        env.store
            .missing_photo_count("a", env.store.now_ms())
            .unwrap(),
        3
    );
}

#[tokio::test]
async fn aph_r4_picture_host_refusal_leaves_no_none_row() {
    let sql = "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES
                 ('a','w1','r','scraped',1,'SSIS-001',1,1);
               INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES
                 (1,'a','actor','葵つかさ','葵つかさ');
               INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES
                 ('a','w1',1,'actor',0);";
    let env = make_env(sql).await;
    let photo = "https://c0.jdbstatic.com/avatars/a5/A5yq.jpg";
    env.sources.answer(
        "SSIS-001",
        vec![PhotoActor {
            name: "葵つかさ".into(),
            photo: photo.into(),
        }],
        false,
    );
    env.sources
        .fail_fetch(photo, DomainError::ScrapeSourceUnavailable);
    let (_job_id, _total, events) = run_to_end(&env, "refusal").await;
    assert_eq!(events.last().unwrap().state, ActorPhotoRunState::Done);
    assert_eq!(env.store.actor_photo("a", "葵つかさ").unwrap(), None);
    assert_eq!(
        env.store
            .missing_photo_count("a", env.store.now_ms())
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn aph_r4_dmm_serves_an_actor_missing_from_javdb_and_is_asked_once() {
    let sql = "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES
                 ('a','w1','r','scraped',1,'SSIS-001',1,1);
               INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES
                 (1,'a','actor','葵つかさ','葵つかさ'),
                 (2,'a','actor','乙白さやか','乙白さやか');
               INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES
                 ('a','w1',1,'actor',0),('a','w1',2,'actor',1);";
    let env = make_env(sql).await;
    env.sources.answer(
        "SSIS-001",
        vec![PhotoActor {
            name: "Other Actor".into(),
            photo: "https://c0.jdbstatic.com/avatars/ot/Ot01.jpg".into(),
        }],
        false,
    );
    env.sources.dmm_answer(
        "葵つかさ",
        PhotoActor {
            name: "葵つかさ".into(),
            photo: "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/aoi.jpg".into(),
        },
    );
    env.sources.dmm_answer(
        "乙白さやか",
        PhotoActor {
            name: "乙白さやか".into(),
            photo: "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/oto.jpg".into(),
        },
    );
    let (_job_id, total, events) = run_to_end(&env, "dmm").await;
    assert_eq!(total, 2);
    let last = events.last().unwrap();
    assert_eq!(last.state, ActorPhotoRunState::Done);
    assert_eq!(last.found, 2);
    assert_eq!(env.sources.dmm_calls(), ["葵つかさ", "乙白さやか"]);
    assert!(env.sources.work_calls().is_empty());
    assert_eq!(env.sources.fetch_calls().len(), 2);
    for folded in ["葵つかさ", "乙白さやか"] {
        assert_eq!(
            env.store.actor_photo("a", folded).unwrap(),
            Some(vec![9, 8, 7])
        );
    }
}

#[tokio::test]
async fn aph_r1_actor_photo_urls_return_addresses_without_picture_bytes() {
    let sql = "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name,work_count) VALUES
                 (1,'a','actor','Ada','ada',1);
               INSERT INTO library_actor_photos(account_scope,folded_name,state,checked_at,work_count,image)
                 VALUES ('a','ada','ok',1234,1,X'0102');";
    let env = make_env(sql).await;
    let rows = env.service.actor_photo_urls(&env.sid, &[1]).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entity_id, 1);
    assert_eq!(rows[0].photo_at, 1234);
    assert_eq!(
        std::mem::size_of_val(&rows[0]),
        16,
        "an address row is (entity_id, photo_at) without picture bytes"
    );
}

/// Actors 1, 2, ... named `Actor <n>`; each has the listed codes, newest first.
fn actors_sql(actors: &[&[&str]]) -> String {
    let mut sql = String::new();
    let mut known = HashSet::new();
    for (index, codes) in actors.iter().enumerate() {
        let id = index + 1;
        sql.push_str(&format!(
            "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name)
             VALUES ({id},'a','actor','Actor {id}','actor{id}');"
        ));
        for (age, code) in codes.iter().enumerate() {
            if known.insert(code.to_string()) {
                sql.push_str(&format!(
                    "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,release_date,discovered_at,updated_at)
                     VALUES ('a','w-{code}','r','scraped',1,'{code}','2025-01-{:02}',1,1);",
                    20 - age
                ));
            }
            sql.push_str(&format!(
                "INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord)
                 VALUES ('a','w-{code}',{id},'actor',{index});"
            ));
        }
    }
    sql
}

fn javdb_photo(id: usize) -> PhotoActor {
    PhotoActor {
        name: format!("Actor {id}"),
        photo: format!("https://c0.jdbstatic.com/avatars/ac/Ac{id}t.jpg"),
    }
}

fn dmm_photo(id: usize) -> PhotoActor {
    PhotoActor {
        name: format!("Actor {id}"),
        photo: format!("https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/actor{id}.jpg"),
    }
}

impl Env {
    fn missing(&self) -> u64 {
        self.store
            .missing_photo_count("a", self.store.now_ms())
            .unwrap()
    }
}

const FIVE: [&str; 5] = ["SSIS-001", "SSIS-002", "SSIS-003", "SSIS-004", "SSIS-005"];

fn five_actors_sql() -> String {
    actors_sql(&[
        &FIVE[0..1],
        &FIVE[1..2],
        &FIVE[2..3],
        &FIVE[3..4],
        &FIVE[4..5],
    ])
}

#[tokio::test]
async fn aph_r7_closed_door_and_dmm_down_end_the_run_failed_after_three_requests() {
    let env = make_env(&five_actors_sql()).await;
    for (index, code) in FIVE.into_iter().enumerate() {
        env.sources.close_code(code);
        env.sources
            .fail_dmm(&format!("Actor {}", index + 1), DomainError::NetworkFailed);
    }
    let (_, total, events) = run_to_end(&env, "n1-closed").await;
    assert_eq!(total, 5);
    let last = events.last().unwrap();
    assert_eq!(
        env.sources.dmm_calls().len(),
        3,
        "a closed door is no answer"
    );
    assert_eq!(last.state, ActorPhotoRunState::Failed);
    assert!(last.javdb_closed);
    assert_eq!((last.found, last.remaining), (0, 5));
    assert_eq!(env.missing(), 5, "a failed source writes no row");
}

#[tokio::test]
async fn aph_r7_a_dead_picture_host_takes_only_its_own_site_out() {
    let env = make_env(&five_actors_sql()).await;
    for (index, code) in FIVE.into_iter().enumerate() {
        let photo = javdb_photo(index + 1);
        env.sources
            .fail_fetch(&photo.photo, DomainError::NetworkFailed);
        env.sources.answer(code, vec![photo], false);
    }
    env.sources.dmm_answer("Actor 5", dmm_photo(5));
    let (_, _, events) = run_to_end(&env, "n1-pictures").await;
    let dead = |url: &&String| url.contains("jdbstatic");
    assert_eq!(
        env.sources.fetch_calls().iter().filter(dead).count(),
        3,
        "an answered page says nothing about the picture host"
    );
    let last = events.last().unwrap();
    assert_eq!((last.state, last.found), (ActorPhotoRunState::Done, 1));
    assert!(last.javdb_closed);
    assert_eq!(env.sources.work_calls().len(), 3);
    assert_eq!(env.missing(), 4, "a site that is out proves nothing");
}

/// S4: the site names the same picture of an actor for each of the works.
#[tokio::test]
async fn aph_r7_one_address_without_a_picture_is_asked_and_counted_once() {
    for error in [
        DomainError::NetworkFailed,
        DomainError::ScrapeSourceUnavailable,
        DomainError::SourceUnreadable,
    ] {
        let env = make_env(&actors_sql(&[&FIVE[0..3], &FIVE[3..4]])).await;
        env.sources.fail_fetch(&javdb_photo(1).photo, error);
        for code in &FIVE[0..3] {
            env.sources.answer(code, vec![javdb_photo(1)], false);
        }
        env.sources.answer(FIVE[3], vec![javdb_photo(2)], false);
        let (_, _, events) = run_to_end(&env, "s4-address").await;
        assert_eq!(
            env.sources.fetch_calls(),
            [javdb_photo(1).photo, javdb_photo(2).photo],
            "{error:?}"
        );
        let last = events.last().unwrap();
        assert_eq!(
            (last.state, last.found, last.javdb_closed),
            (ActorPhotoRunState::Done, 1, false),
            "{error:?}: one address is one failure, JavDB is still asked"
        );
        let nothing_there = error == DomainError::SourceUnreadable;
        assert_eq!(env.missing(), u64::from(!nothing_there), "{error:?}");
    }
}

#[tokio::test]
async fn aph_r7_two_dead_picture_hosts_end_the_run_failed() {
    let env = make_env(&five_actors_sql()).await;
    for (index, code) in FIVE.into_iter().enumerate() {
        let (first, second) = (javdb_photo(index + 1), dmm_photo(index + 1));
        for photo in [&first, &second] {
            env.sources
                .fail_fetch(&photo.photo, DomainError::NetworkFailed);
        }
        env.sources.answer(code, vec![first], false);
        env.sources
            .dmm_answer(&format!("Actor {}", index + 1), second);
    }
    let (_, _, events) = run_to_end(&env, "n1-both").await;
    assert_eq!(env.sources.fetch_calls().len(), 6);
    assert_eq!(events.last().unwrap().state, ActorPhotoRunState::Failed);
    assert_eq!(env.missing(), 5);
}

#[tokio::test]
async fn aph_r7_a_picture_of_dmm_does_not_hide_the_dead_picture_host_of_javdb() {
    // Odd actors get their picture from DMM, even ones only from the dead host.
    let codes: Vec<String> = (1..=8).map(|n| format!("SSIS-{n:03}")).collect();
    let rows: Vec<[&str; 1]> = codes.iter().map(|code| [code.as_str()]).collect();
    let actors: Vec<&[&str]> = rows.iter().map(|row| row.as_slice()).collect();
    let env = make_env(&actors_sql(&actors)).await;
    for (index, code) in codes.iter().enumerate() {
        let id = index + 1;
        if id % 2 == 1 {
            env.sources
                .dmm_answer(&format!("Actor {id}"), dmm_photo(id));
        } else {
            let photo = javdb_photo(id);
            env.sources
                .fail_fetch(&photo.photo, DomainError::NetworkFailed);
            env.sources.answer(code, vec![photo], false);
        }
    }
    let (_, _, events) = run_to_end(&env, "n1-hosts").await;
    let last = events.last().unwrap();
    assert_eq!((last.state, last.found), (ActorPhotoRunState::Done, 4));
    let dead = env
        .sources
        .fetch_calls()
        .iter()
        .filter(|url| url.contains("jdbstatic"))
        .count();
    assert_eq!(dead, 3);
}

#[tokio::test]
async fn aph_r7_javdb_down_counts_like_a_closed_door_and_dmm_goes_on() {
    let env = make_env(&five_actors_sql()).await;
    for code in FIVE {
        env.sources.fail_code(code, DomainError::NetworkFailed);
    }
    env.sources.dmm_answer("Actor 5", dmm_photo(5));
    let (_, _, events) = run_to_end(&env, "n1-javdb").await;
    let last = events.last().unwrap();
    assert_eq!(last.state, ActorPhotoRunState::Done);
    assert_eq!(last.found, 1);
    assert!(last.javdb_closed);
    assert_eq!(env.sources.work_calls().len(), 3);
    assert_eq!(env.sources.dmm_calls().len(), 5);
    assert_eq!(env.missing(), 4);
}

#[tokio::test]
async fn aph_r7_dmm_down_leaves_javdb_and_writes_no_none_row() {
    let env = make_env(&five_actors_sql()).await;
    for index in 1..=5 {
        env.sources
            .fail_dmm(&format!("Actor {index}"), DomainError::NetworkFailed);
    }
    env.sources.answer("SSIS-005", vec![javdb_photo(5)], false);
    let (_, _, events) = run_to_end(&env, "n1-dmm").await;
    let last = events.last().unwrap();
    assert_eq!(last.state, ActorPhotoRunState::Done);
    assert_eq!(last.found, 1);
    assert_eq!(env.sources.dmm_calls().len(), 3);
    assert_eq!(env.sources.work_calls().len(), 5);
    assert_eq!(
        env.missing(),
        4,
        "an actor for whom DMM failed or was skipped is asked again next time"
    );
}

#[tokio::test]
async fn lc89_r1_javdb_serves_an_actor_whose_dmm_picture_is_missing_or_refused() {
    for error in [
        DomainError::SourceUnreadable,
        DomainError::ScrapeSourceUnavailable,
    ] {
        let env = make_env(&actors_sql(&[&["SSIS-001"], &["SSIS-001"]])).await;
        env.sources
            .answer("SSIS-001", vec![javdb_photo(1), javdb_photo(2)], false);
        env.sources.dmm_answer("Actor 1", dmm_photo(1));
        env.sources.dmm_answer("Actor 2", dmm_photo(2));
        for id in [1, 2] {
            env.sources.fail_fetch(&dmm_photo(id).photo, error);
        }
        let (_, _, events) = run_to_end(&env, "n2").await;
        let last = events.last().unwrap();
        assert_eq!(last.state, ActorPhotoRunState::Done, "{error:?}");
        assert_eq!(last.found, 2, "{error:?}");
        assert_eq!(env.sources.dmm_calls(), ["Actor 1", "Actor 2"], "{error:?}");
        assert_eq!(env.sources.work_calls(), ["SSIS-001"], "{error:?}");
        for folded in ["actor1", "actor2"] {
            assert_eq!(
                env.store.actor_photo("a", folded).unwrap(),
                Some(vec![9, 8, 7]),
                "{error:?}"
            );
        }
    }
}

#[tokio::test]
async fn lc89_r1_dmm_is_asked_first() {
    let env = make_env(&actors_sql(&[
        &["SSIS-001"],
        &["SSIS-002"],
        &["FC2 PPV 123"],
    ]))
    .await;
    env.sources.dmm_answer("Actor 1", dmm_photo(1));
    for (code, id) in [("SSIS-001", 1), ("SSIS-002", 2), ("FC2 PPV 123", 3)] {
        env.sources.answer(code, vec![javdb_photo(id)], false);
    }
    let (_, _, events) = run_to_end(&env, "dmm-first").await;
    assert_eq!(events.last().unwrap().found, 3);
    let sorted = |mut calls: Vec<String>| {
        calls.sort();
        calls
    };
    assert_eq!(env.sources.dmm_calls(), ["Actor 1", "Actor 2", "Actor 3"]);
    assert_eq!(
        sorted(env.sources.work_calls()),
        ["FC2 PPV 123", "SSIS-002"],
        "a picture of DMM needs no page of JavDB"
    );
}

#[tokio::test]
async fn lc98_photo_run_asks_dmm_by_name_before_javdb() {
    let env = make_env(&actors_sql(&[&["SSIS-001"], &["SSIS-002"]])).await;
    env.sources.dmm_answer("Actor 1", dmm_photo(1));
    env.sources.answer("SSIS-002", vec![javdb_photo(2)], false);
    let (_, _, events) = run_to_end(&env, "lc98-order").await;
    assert_eq!(events.last().unwrap().found, 2);
    let ordered: Vec<_> = env
        .sources
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("dmm:") || call.starts_with("javdb:"))
        .collect();
    assert_eq!(
        ordered,
        ["dmm:Actor 1", "dmm:Actor 2", "javdb:SSIS-002"],
        "DMM is asked by name for each performer before JavDB by code"
    );
}

#[tokio::test]
async fn lc98_uncensored_work_asks_dmm_by_name_too() {
    let env = make_env(&actors_sql(&[&["FC2 PPV 123"]])).await;
    env.sources.dmm_answer("Actor 1", dmm_photo(1));
    let (_, _, events) = run_to_end(&env, "lc98-uncensored").await;
    assert_eq!(events.last().unwrap().found, 1);
    assert_eq!(env.sources.dmm_calls(), ["Actor 1"]);
    assert!(env.sources.work_calls().is_empty());
}

#[tokio::test]
async fn lc89_r2_skipped_performer_stays_missing() {
    let env = make_env(&five_actors_sql()).await;
    env.sources.skip_code("SSIS-001");
    env.sources.dmm_answer("Actor 5", dmm_photo(5));
    let (_, _, events) = run_to_end(&env, "allowance").await;
    let last = events.last().unwrap();
    assert_eq!((last.state, last.found), (ActorPhotoRunState::Done, 1));
    assert!(!last.javdb_closed, "an allowance is no refusal");
    assert_eq!(env.sources.work_calls().len(), 1);
    assert_eq!(env.missing(), 4, "they are asked again in the next run");
}

#[tokio::test]
async fn aph_r4_only_missing_pictures_of_both_sources_lead_to_a_none_row() {
    let (missing, refused) = (
        DomainError::SourceUnreadable,
        DomainError::ScrapeSourceUnavailable,
    );
    for (javdb, dmm, left) in [
        (missing, missing, 0),
        (missing, refused, 1),
        (refused, missing, 1),
        (refused, refused, 1),
    ] {
        let env = make_env(&actors_sql(&[&["SSIS-001"]])).await;
        env.sources.answer("SSIS-001", vec![javdb_photo(1)], false);
        env.sources.dmm_answer("Actor 1", dmm_photo(1));
        env.sources.fail_fetch(&javdb_photo(1).photo, javdb);
        env.sources.fail_fetch(&dmm_photo(1).photo, dmm);
        let (_, _, events) = run_to_end(&env, "n2-none").await;
        assert_eq!(events.last().unwrap().state, ActorPhotoRunState::Done);
        assert_eq!(env.sources.fetch_calls().len(), 2, "{javdb:?} {dmm:?}");
        assert_eq!(env.missing(), left, "{javdb:?} {dmm:?}");
    }
}

#[tokio::test]
async fn aph_r4_a_dmm_error_does_not_end_the_search_in_the_older_codes() {
    let env = make_env(&actors_sql(&[&["SSIS-009", "SSIS-001"]])).await;
    env.sources.fail_dmm("Actor 1", DomainError::NetworkFailed);
    env.sources.answer("SSIS-001", vec![javdb_photo(1)], false);
    let (_, _, events) = run_to_end(&env, "n7").await;
    assert_eq!(env.sources.dmm_calls(), ["Actor 1"]);
    assert_eq!(env.sources.work_calls(), ["SSIS-009", "SSIS-001"]);
    assert_eq!(events.last().unwrap().found, 1);
}

#[tokio::test]
async fn aph_r4_a_code_javdb_cannot_be_asked_for_counts_as_no_answer() {
    let env = make_env(&actors_sql(&[
        &["FC2 PPV 123", "SSIS-001"],
        &["FC2 PPV 123"],
    ]))
    .await;
    env.sources
        .fail_code("FC2 PPV 123", DomainError::InvalidInput);
    env.sources.answer("SSIS-001", vec![javdb_photo(1)], false);
    let (_, _, events) = run_to_end(&env, "n8").await;
    let last = events.last().unwrap();
    assert_eq!((last.state, last.found), (ActorPhotoRunState::Done, 1));
    assert_eq!(
        env.missing(),
        0,
        "the actor without another code gets a none row, the button goes away"
    );
}

#[tokio::test]
async fn aph_r7_an_early_end_reports_the_total_of_the_start() {
    // Stopped before the run has read its actors.
    let env = make_env(&five_actors_sql()).await;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let started = env
        .service
        .actor_photos_start(&env.sid, "n9-stop", tx)
        .unwrap();
    env.service
        .actor_photos_cancel(&env.sid, &started.job_id)
        .unwrap();
    let last = wait_terminal(&mut rx).await;
    assert_eq!(last.state, ActorPhotoRunState::Stopped);
    assert_eq!((started.total, last.total, last.remaining), (5, 5, 5));

    // A storage error at the first statement.
    let env = make_env(&five_actors_sql()).await;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    env.service
        .actor_photos_start(&env.sid, "n9-storage", tx)
        .unwrap();
    rusqlite::Connection::open(env._dir.path().join("library.sqlite3"))
        .unwrap()
        .execute_batch("DROP TABLE library_actor_photos")
        .unwrap();
    let last = wait_terminal(&mut rx).await;
    assert_eq!(last.state, ActorPhotoRunState::Failed);
    assert_eq!((last.total, last.remaining), (5, 5));
}

#[tokio::test(start_paused = true)]
async fn aph_r7_cancel_during_a_hanging_dmm_request_ends_without_release() {
    let env = make_env(&actors_sql(&[&["SSIS-001"]])).await;
    let (entered, _never_released) = env.sources.gate_dmm("Actor 1");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let started = env
        .service
        .actor_photos_start(&env.sid, "hang-dmm", tx)
        .unwrap();
    entered.await.unwrap();
    env.service
        .actor_photos_cancel(&env.sid, &started.job_id)
        .unwrap();
    let last = wait_terminal(&mut rx).await;
    assert_eq!(last.state, ActorPhotoRunState::Stopped);
    assert_eq!(env.missing(), 1);
}

fn attach_write_photos(h: &library_support::Harness, photos: Arc<FakeSources>) {
    h.service
        .attach_photo_jobs(Arc::new(PhotoJobs::new(photos)));
}

fn retry_photo_op(h: &library_support::Harness, actors: &[&str]) -> WriteOp {
    let op = WriteOp {
        op_id: "lc98".into(),
        folder_id: "w".into(),
        step: WriteOpStep::Upload,
        attempt: 0,
        error_code: None,
        updated_at: 1,
        payload: WriteOpPayload {
            root_id: "w".into(),
            video_id: None,
            candidate: ScrapeCandidate {
                candidate_id: "lc98".into(),
                source: ScrapeSourceKind::Dmm,
                cover: CoverSource::NoOfficialCover,
                metadata: NfoMetadata {
                    code: "ABC-123".into(),
                    title: "one".into(),
                    actors: actors.iter().map(|name| (*name).to_owned()).collect(),
                    ..Default::default()
                },
                diff: Default::default(),
            },
            overwrite_cover: false,
            files: Vec::new(),
            prepared: false,
            nfo_only: false,
            failed_pictures: Vec::new(),
            records_replaced: false,
            old_cover: None,
        },
    };
    h.store.upsert_write_op("a", &op).unwrap();
    op
}

#[tokio::test]
async fn lc98_the_write_brings_the_photo_of_a_new_performer() {
    let h = library_support::Harness::new().await;
    let photos = FakeSources::new();
    photos.dmm_answer(
        "A",
        PhotoActor {
            name: "A".into(),
            photo: "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/a.jpg".into(),
        },
    );
    attach_write_photos(&h, photos.clone());

    h.write(false).await;

    assert_eq!(photos.dmm_calls(), ["A", "B"]);
    assert!(h.cloud().staged.iter().any(|(name, _)| name == "A.jpg"));
    assert_eq!(h.source.picture_calls.lock().unwrap().as_slice(), ["a.jpg"]);
    assert!(h.store.find_actor_avatar("a", "A").unwrap().is_some());
    assert!(h.store.find_actor_avatar("a", "B").unwrap().is_none());
}

#[tokio::test]
async fn lc98_a_known_photo_causes_no_request() {
    // An address already in the metadata.
    let h = library_support::Harness::new().await;
    h.source.avatar.store(true, SeqCst);
    let photos = FakeSources::new();
    attach_write_photos(&h, photos.clone());
    h.write(false).await;
    assert!(photos.dmm_calls().is_empty());

    // A photo already in the drive.
    let h = library_support::Harness::new().await;
    h.store.set_actor_avatar("a", "A", "drive-a").unwrap();
    h.store.set_actor_avatar("a", "B", "drive-b").unwrap();
    let photos = FakeSources::new();
    attach_write_photos(&h, photos.clone());
    h.write(false).await;
    assert!(photos.dmm_calls().is_empty());

    // A stored `ok` photo.
    let h = library_support::Harness::new().await;
    for name in ["a", "b"] {
        h.store
            .save_actor_photo("a", name, "ok", 10, 1, Some(&[1]))
            .unwrap();
    }
    let photos = FakeSources::new();
    attach_write_photos(&h, photos.clone());
    h.write(false).await;
    assert!(photos.dmm_calls().is_empty());

    // An operation that is already prepared is not asked again on retry.
    let h = library_support::Harness::new().await;
    let photos = FakeSources::new();
    attach_write_photos(&h, photos.clone());
    h.cloud().fail_call = Some(("upload .movie.nfo.mpk-aaaaaaaaaaaa.tmp".into(), false));
    let op = h.fail().await;
    assert!(op.payload.prepared);
    assert_eq!(photos.dmm_calls(), ["A", "B"]);
    h.retry(&op).await;
    assert_eq!(photos.dmm_calls(), ["A", "B"]);
}

#[tokio::test(start_paused = true)]
async fn lc98_at_most_three_names_and_ten_seconds_a_work() {
    let h = library_support::Harness::new().await;
    let op = retry_photo_op(&h, &["A", "B", "C", "D"]);
    let photos = FakeSources::new();
    attach_write_photos(&h, photos.clone());
    h.service
        .write_retry(&h.sid, &op.op_id, &h.ports)
        .await
        .unwrap();
    assert_eq!(photos.dmm_calls(), ["A", "B", "C"]);

    let h = library_support::Harness::new().await;
    let op = retry_photo_op(&h, &["A", "B"]);
    let photos = FakeSources::new();
    let (_entered, _release) = photos.gate_dmm("A");
    attach_write_photos(&h, photos.clone());
    let started = tokio::time::Instant::now();
    h.service
        .write_retry(&h.sid, &op.op_id, &h.ports)
        .await
        .unwrap();
    assert_eq!(started.elapsed(), Duration::from_millis(10_000));
    assert_eq!(photos.dmm_calls(), ["A"]);
}

#[tokio::test]
async fn lc98_a_failed_photo_costs_no_write() {
    let h = library_support::Harness::new().await;
    let photos = FakeSources::new();
    photos.fail_dmm("A", DomainError::NetworkFailed);
    photos.fail_dmm("B", DomainError::ScrapeSourceUnavailable);
    attach_write_photos(&h, photos);
    h.write(false).await;
    assert_eq!(h.metadata().title, "one");
    assert_eq!(h.cloud().count("movie.nfo"), 1);
    assert!(h.store.find_actor_avatar("a", "A").unwrap().is_none());
    assert!(h.store.find_actor_avatar("a", "B").unwrap().is_none());

    // A session change while the question waits still fences the write.
    let h = library_support::Harness::new().await;
    let photos = FakeSources::new();
    let (entered, release) = photos.gate_dmm("A");
    attach_write_photos(&h, photos);
    let (job, _) = h.preview().await;
    let folders = ["w".into()];
    let commit = h
        .service
        .commit(&h.sid, &job, &folders, false, false, &h.ports);
    let interrupt = async {
        entered.await.unwrap();
        h.logout().await;
        release.send(()).unwrap();
    };
    let (result, ()) = tokio::join!(commit, interrupt);
    assert_eq!(result, Err(DomainError::SessionChanged));
    assert!(h.metadata().title.is_empty());
    assert!(h.cloud().staged.is_empty());
}

#[tokio::test]
async fn lc98_the_work_chosen_out_of_several_gets_its_photo() {
    let h = library_support::Harness::new().await;
    h.source.ambiguous.store(true, SeqCst);
    let photos = FakeSources::new();
    photos.dmm_answer(
        "A",
        PhotoActor {
            name: "A".into(),
            photo: "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/a.jpg".into(),
        },
    );
    attach_write_photos(&h, photos.clone());
    let (job, outcome) = h.preview().await;
    assert!(matches!(outcome, ScrapeOutcome::Ambiguous(_)));
    assert!(photos.dmm_calls().is_empty());
    h.service.choose(&h.sid, &job, "w", "two").unwrap();
    h.commit(&job, false).await.unwrap();
    assert_eq!(h.metadata().title, "two");
    assert!(h.store.find_actor_avatar("a", "A").unwrap().is_some());
    assert_eq!(photos.dmm_calls(), ["A", "B"]);
}

#[tokio::test]
async fn lc98_the_preview_asks_for_no_photo() {
    let h = library_support::Harness::new().await;
    let photos = FakeSources::new();
    photos.dmm_answer("A", dmm_photo(1));
    attach_write_photos(&h, photos.clone());
    let (job, outcome) = h.preview().await;
    assert!(matches!(outcome, ScrapeOutcome::Matched(_)));
    assert!(photos.dmm_calls().is_empty());
    assert!(photos.fetch_calls().is_empty());
    h.service.cancel(&h.sid, &job);
}
