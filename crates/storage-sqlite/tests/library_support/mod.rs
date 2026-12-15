mod nfo;
use super::session_common::*;
use mypikpak_core::library::{
    ports::*,
    scrape::{queue::Sources, throttle::*},
    write::WritePorts,
    *,
};
use mypikpak_domain::{library::*, transfers::SourceGrantId};
use mypikpak_storage_sqlite::SqliteTransferStore;
use std::{
    sync::{
        MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};
use tokio::sync::{Notify, mpsc::*};

pub async fn bounded<T>(f: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), f)
        .await
        .unwrap()
}
#[derive(Default)]
pub struct Source {
    pub calls: AtomicUsize,
    pub cover: AtomicBool,
    pub ambiguous: AtomicBool,
    pub miss: AtomicBool,
    pub block: AtomicBool,
    pub avatar: AtomicBool,
    pub resume: Notify,
    started: Notify,
}
impl ScrapeSource for Source {
    fn lookup<'a>(
        &'a self,
        _: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            self.calls.fetch_add(1, SeqCst);
            self.started.notify_one();
            if self.block.load(SeqCst) {
                self.resume.notified().await;
            }
            if self.miss.load(SeqCst) {
                return Ok(vec![]);
            }
            let cover = self.cover.load(SeqCst);
            let candidate = |id: &str| ScrapeCandidate {
                candidate_id: id.into(),
                source: ScrapeSourceKind::Dmm,
                cover: if cover {
                    CoverSource::DmmOfficialHd
                } else {
                    CoverSource::NoOfficialCover
                },
                diff: Default::default(),
                metadata: NfoMetadata {
                    code: code.into(),
                    title: id.into(),
                    original_title: "original".into(),
                    rating: Some(4.),
                    plot: "plot".into(),
                    release_date: "2020-01-01".into(),
                    runtime_min: Some(80),
                    series: "s".into(),
                    studio: "studio".into(),
                    label: "label".into(),
                    directors: vec!["d".into()],
                    actors: vec!["A".into(), "B".into()],
                    tags: vec!["t".into()],
                    actor_thumbs: if self.avatar.load(SeqCst) {
                        ["A", "B"]
                            .into_iter()
                            .map(|a| {
                                (
                                    a.to_string(),
                                    format!("https://awsimgsrc.dmm.co.jp/{a}.jpg"),
                                )
                            })
                            .collect()
                    } else {
                        Default::default()
                    },
                    fanart: if cover {
                        "https://awsimgsrc.dmm.co.jp/cover.jpg".into()
                    } else {
                        String::new()
                    },
                    ..Default::default()
                },
            };
            let mut v = vec![candidate("one")];
            if self.ambiguous.load(SeqCst) {
                v.push(candidate("two"));
            }
            Ok(v)
        })
    }
}
impl ScrapeHttp for Source {
    fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        panic!("unexpected network")
    }
}
impl Diagnostics for Source {
    fn record(&self, _: Site, _: u16, _: Duration) {}
}
impl CoverResolver for Source {
    fn resolve<'a>(
        &'a self,
        _: &'a dyn ScrapeHttp,
        _: &'a dyn LibraryStore,
        _: &'a mut ScrapeCandidate,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn image<'a>(&'a self, _: &'a dyn ScrapeHttp, url: &'a str) -> LibraryFuture<'a, Vec<u8>> {
        assert!(url.starts_with("https://awsimgsrc.dmm.co.jp/"));
        Box::pin(async { Ok(vec![1]) })
    }
}
#[derive(Default)]
pub struct Cloud {
    entries: Vec<(String, CloudEntry)>,
    pub calls: Vec<String>,
    pub grants: Vec<String>,
    pub requests: Vec<String>,
    pub rename_fail: bool,
    pub lost: bool,
    pub quota: bool,
    pub logout: Option<Arc<SessionService>>,
    outcome: Option<UploadOutcome>,
}
impl Cloud {
    pub fn add(&mut self, dir: &str, id: &str, name: &str, folder: bool) {
        self.entries.push((
            dir.into(),
            CloudEntry {
                id: id.into(),
                name: name.into(),
                folder,
                sha1: "a".repeat(40),
            },
        ));
    }
    pub fn count(&self, name: &str) -> usize {
        self.entries.iter().filter(|(_, e)| e.name == name).count()
    }
}
#[derive(Default)]
struct Host(Mutex<Cloud>);
impl StagingPort for Host {
    fn stage<'a>(&'a self, _: &'a str, bytes: Vec<u8>) -> LibraryFuture<'a, String> {
        assert!(!bytes.is_empty());
        Box::pin(async { Ok("a".repeat(40)) })
    }
    fn grant<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: &'a str,
        name: &'a str,
    ) -> LibraryFuture<'a, SourceGrantId> {
        Box::pin(async move {
            let mut c = self.0.lock().unwrap();
            c.grants.push(name.into());
            Ok(SourceGrantId(c.grants.len().to_string()))
        })
    }
}
impl CloudWritePort for Host {
    fn list<'a>(&'a self, _: &'a str, dir: &'a str) -> LibraryFuture<'a, Vec<CloudEntry>> {
        Box::pin(async move {
            Ok(self
                .0
                .lock()
                .unwrap()
                .entries
                .iter()
                .filter(|(d, _)| d == dir)
                .map(|(_, e)| e.clone())
                .collect())
        })
    }
    fn create_folder<'a>(
        &'a self,
        _: &'a str,
        parent: &'a str,
        name: &'a str,
    ) -> LibraryFuture<'a, String> {
        Box::pin(async move {
            let mut c = self.0.lock().unwrap();
            c.calls.push(format!("create {name}"));
            c.add(parent, name, name, true);
            Ok(name.into())
        })
    }
    fn move_video<'a>(&'a self, _: &'a str, id: &'a str, dir: &'a str) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            let mut c = self.0.lock().unwrap();
            c.calls.push(format!("move {dir}"));
            c.add(dir, id, "video", false);
            Ok(())
        })
    }
    fn enqueue<'a>(
        &'a self,
        _: &'a str,
        dir: &'a str,
        request: &'a str,
        grant: SourceGrantId,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            let mut c = self.0.lock().unwrap();
            c.calls.push("enqueue".into());
            assert_eq!(grant.0, c.grants.len().to_string());
            assert!(!c.requests.contains(&request.into()));
            c.requests.push(request.into());
            if std::mem::take(&mut c.quota) {
                c.outcome = Some(UploadOutcome::Failed {
                    code: "quota_exceeded".into(),
                });
                return Ok(());
            }
            let name = c.grants.last().unwrap().clone();
            let id = grant.0;
            c.add(dir, &id, &name, false);
            if std::mem::take(&mut c.lost) {
                return Err(OutcomeUnknown);
            }
            c.outcome = Some(UploadOutcome::Completed {
                entry_id: id,
                final_name: name,
            });
            Ok(())
        })
    }
    fn upload_outcome<'a>(&'a self, _: &'a str, _: &'a str) -> LibraryFuture<'a, UploadOutcome> {
        Box::pin(async move { Ok(self.0.lock().unwrap().outcome.take().unwrap()) })
    }
    fn trash<'a>(&'a self, _: &'a str, id: &'a str) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            let mut c = self.0.lock().unwrap();
            c.calls.push(format!("trash {id}"));
            c.entries.retain(|(_, e)| e.id != id);
            Ok(())
        })
    }
    fn rename<'a>(&'a self, s: &'a str, id: &'a str, name: &'a str) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            let logout = {
                let mut c = self.0.lock().unwrap();
                if std::mem::take(&mut c.rename_fail) {
                    return Err(NetworkFailed);
                }
                c.calls.push(format!("rename {name}"));
                c.entries
                    .iter_mut()
                    .find(|(_, e)| e.id == id)
                    .unwrap()
                    .1
                    .name = name.into();
                c.logout.take()
            };
            if let Some(session) = logout {
                session.logout(logout_session(s)).await.unwrap();
            }
            Ok(())
        })
    }
}
pub struct Harness {
    pub service: Arc<LibraryService>,
    pub sid: String,
    pub session: Arc<SessionService>,
    pub store: Arc<SqliteTransferStore>,
    pub ports: WritePorts,
    pub source: Arc<Source>,
    pub fallback: Arc<Source>,
    host: Arc<Host>,
    dir: tempfile::TempDir,
}
impl Harness {
    pub async fn new() -> Self {
        let auth = Fixture::default();
        let session = auth.build("library");
        let sid = login(&auth, &session, "a").await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lib.db");
        let store = Arc::new(SqliteTransferStore::open(&path).unwrap());
        let service = Arc::new(LibraryService::new(session.clone(), store.clone()));
        rusqlite::Connection::open(&path).unwrap().execute_batch("INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES('a','w','r','unscraped',1,'ABC-123',1,1),('a','z','r','unscraped',1,'ABC-456',1,1);
 INSERT INTO search_index_generations(account_scope,generation,state,started_at) VALUES('a',1,'active',1);
 INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,modified_at) VALUES('a',1,'v','w','a.mp4','a.mp4','file','video',100,1);").unwrap();
        let host = Arc::new(Host::default());
        let source = Arc::new(Source::default());
        let fallback = Arc::new(Source::default());
        let queue = Arc::new(PreviewQueue {
            http: Arc::new(ThrottledHttp::new(source.clone(), source.clone())),
            sources: Sources {
                primary: source.clone(),
                fallback: Some(fallback.clone()),
                covers: source.clone(),
            },
        });
        let ports = WritePorts {
            queue,
            staging: host.clone(),
            cloud: host.clone(),
            events: unbounded_channel().0,
        };
        Self {
            service,
            sid,
            session,
            store,
            ports,
            source,
            fallback,
            host,
            dir,
        }
    }
    pub fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("lib.db")
    }
    pub fn sql(&self, sql: &str) {
        rusqlite::Connection::open(self.path())
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }
    pub fn loose(&self) {
        self.sql("UPDATE library_works SET root_id='w' WHERE folder_id='w'");
    }
    pub fn cloud(&self) -> MutexGuard<'_, Cloud> {
        self.host.0.lock().unwrap()
    }
    pub fn metadata(&self) -> NfoMetadata {
        self.store.work_metadata("a", "w").unwrap()
    }
    pub fn ops(&self) -> Vec<WriteOp> {
        self.service.write_ops_list(&self.sid).unwrap()
    }
    pub fn start(&self) -> (String, UnboundedReceiver<ScrapeProgressEvent>) {
        let (tx, rx) = unbounded_channel();
        let job = self
            .service
            .preview(
                &self.sid,
                vec!["w".into(), "z".into()],
                self.ports.queue.clone(),
                tx,
            )
            .unwrap();
        (job, rx)
    }
    pub async fn started(&self) {
        bounded(self.source.started.notified()).await;
    }
    pub async fn logout(&self) {
        self.session
            .logout(logout_session(&self.sid))
            .await
            .unwrap();
    }
    pub async fn preview(&self) -> (String, ScrapeOutcome) {
        let (job, mut rx) = self.start();
        let event = bounded(rx.recv()).await.unwrap();
        assert_eq!(event.job_id, job);
        assert_eq!(event.session_id, self.sid);
        assert_eq!(event.folder_id, "w");
        bounded(rx.recv()).await.unwrap();
        (job, event.outcome)
    }
    pub async fn commit(&self, job: &str, overwrite: bool) -> Result<Vec<String>, DomainError> {
        self.commit_with_subtitles(job, overwrite, false).await
    }
    pub async fn commit_with_subtitles(
        &self,
        job: &str,
        overwrite: bool,
        with_subtitles: bool,
    ) -> Result<Vec<String>, DomainError> {
        bounded(self.service.commit(
            &self.sid,
            job,
            &["w".into()],
            overwrite,
            with_subtitles,
            &self.ports,
        ))
        .await
    }
    pub async fn write(&self, overwrite: bool) {
        let (job, _) = self.preview().await;
        self.commit(&job, overwrite).await.unwrap();
        self.service.cancel(&self.sid, &job);
    }
    pub async fn fail(&self) -> WriteOp {
        let (job, _) = self.preview().await;
        assert!(self.commit(&job, false).await.is_err());
        self.ops().remove(0)
    }
    pub async fn retry(&self, op: &WriteOp) {
        bounded(self.service.write_retry(&self.sid, &op.op_id, &self.ports))
            .await
            .unwrap();
    }
}
