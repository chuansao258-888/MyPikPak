#![allow(dead_code)]

use std::{
    collections::VecDeque,
    future::{Future, poll_fn},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicUsize, Ordering},
    },
    task::Poll,
    time::Duration,
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::ForegroundActivityGate,
    playback::{
        MediaBytes, MediaContent, MediaDescriptor, OpenedPlayback, PinFuture, PlaybackDiag,
        PlaybackRemote, PlaybackService, ResolvedOpen, SiblingSource, SiblingsPage,
        ports::{LocalFilmSource, LocalFolderFilm},
    },
};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, MediaCategory, MediaEntryRef, MediaVariant, PlaybackAction, SessionKey,
        StreamGrant, VariantLabel,
    },
};
use tokio::task::JoinHandle;

use crate::playback_common::{Harness, Latch, TestPorts, entry, with_timeout};

pub const WINDOW: &str = "viewer-switch";
pub const SECONDARY: &str = "viewer-secondary";
pub const DEADLINE: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Open,
    Resolve,
    Refresh,
    Bytes,
}

pub enum Reply {
    Ready,
    Grantless,
    Fallback,
    Fail(DomainError),
    Park(Arc<Latch>, Box<Reply>),
    Close(Weak<PlaybackService>),
}

#[derive(Default)]
pub struct Remote {
    pub calls: Mutex<Vec<(Call, String)>>,
    scripts: Mutex<VecDeque<(String, Reply)>>,
    pub cancelled: AtomicUsize,
}

struct InFlight<'a> {
    cancelled: &'a AtomicUsize,
    done: bool,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        if !self.done {
            self.cancelled.fetch_add(1, Ordering::SeqCst);
        }
    }
}

fn descriptor() -> MediaDescriptor {
    MediaDescriptor {
        duration_ms: 60_000,
        variants: vec![MediaVariant {
            variant_id: "original".into(),
            label: VariantLabel::Original,
            selectable: true,
        }],
    }
}

impl Remote {
    pub fn script(&self, id: &str, reply: Reply) {
        self.scripts.lock().unwrap().push_back((id.into(), reply));
    }

    pub fn park(&self, id: &str, reply: Reply) -> Arc<Latch> {
        let gate = Latch::new();
        self.script(id, Reply::Park(gate.clone(), Box::new(reply)));
        gate
    }

    fn log(&self, call: Call, id: &EntryId) -> usize {
        let mut calls = self.calls.lock().unwrap();
        calls.push((call, id.0.clone()));
        calls.len()
    }

    pub fn for_entry(&self, id: &str) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(call, target)| (target == id).then_some(*call))
            .collect()
    }

    fn reply(&self, id: &EntryId) -> Reply {
        let mut scripts = self.scripts.lock().unwrap();
        let Some(index) = scripts.iter().position(|(target, _)| target == &id.0) else {
            return Reply::Ready;
        };
        scripts.remove(index).unwrap().1
    }
}

impl PlaybackRemote for Remote {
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

    fn resolve_open<'a>(
        &'a self,
        _: &'a str,
        id: &'a EntryId,
    ) -> PinFuture<'a, Result<Option<ResolvedOpen>, DomainError>> {
        Box::pin(async move {
            let count = self.log(Call::Open, id);
            let mut in_flight = InFlight {
                cancelled: &self.cancelled,
                done: false,
            };
            let mut reply = self.reply(id);
            if let Reply::Park(gate, after) = reply {
                park(&gate).await;
                reply = *after;
            }
            if let Reply::Close(ref service) = reply {
                let service = service.upgrade().unwrap();
                let close_result = poll_fn(|cx| {
                    // Route close and the provider result through the same
                    // poll, so abort alone cannot stop publication.
                    let mut future = Box::pin(service.close_window(WINDOW));
                    Poll::Ready(future.as_mut().poll(cx))
                })
                .await;
                assert!(close_result.is_ready());
            }
            in_flight.done = true;
            match reply {
                Reply::Fail(error) => Err(error),
                Reply::Fallback => Ok(None),
                _ => Ok(Some(ResolvedOpen {
                    entry: entry(&id.0, MediaCategory::Video, Some("root")),
                    descriptor: descriptor(),
                    initial_grant: (!matches!(reply, Reply::Grantless))
                        .then(|| StreamGrant::new(format!("grant-{}-{count}", id.0))),
                })),
            }
        })
    }

    fn resolve<'a>(
        &'a self,
        _: &'a str,
        id: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        Box::pin(async move {
            self.log(Call::Resolve, id);
            Ok(descriptor())
        })
    }

    fn refresh<'a>(
        &'a self,
        _: &'a str,
        id: &'a EntryId,
        _: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
        Box::pin(async move {
            self.log(Call::Refresh, id);
            Ok(StreamGrant::new(format!("refresh-{}", id.0)))
        })
    }
}

impl MediaContent for Remote {
    fn image<'a>(
        &'a self,
        _: &'a str,
        id: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        Box::pin(async move {
            self.log(Call::Bytes, id);
            Err(DomainError::SourceUnreadable)
        })
    }

    fn thumbnail<'a>(
        &'a self,
        account: &'a str,
        id: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        self.image(account, id)
    }
}

async fn park(gate: &Latch) {
    tokio::time::timeout(Duration::from_secs(60), gate.park())
        .await
        .expect("test gate timed out");
}

#[derive(Default)]
struct Film {
    local: Option<Vec<MediaEntryRef>>,
    remote: Vec<MediaEntryRef>,
    page_gate: Mutex<Option<Arc<Latch>>>,
}

impl LocalFilmSource for Film {
    fn folder_film(
        &self,
        _: &str,
        _: Option<&EntryId>,
        _: MediaCategory,
    ) -> Option<LocalFolderFilm> {
        self.local.clone().map(|items| LocalFolderFilm {
            items,
            complete: false,
        })
    }
}

impl SiblingSource for Film {
    fn siblings_page<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a EntryId>,
        _: MediaCategory,
        _: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
        Box::pin(async move {
            let gate = self.page_gate.lock().unwrap().take();
            if let Some(gate) = gate {
                park(&gate).await;
            }
            Ok(SiblingsPage {
                items: self.remote.clone(),
                next_cursor: None,
            })
        })
    }
}

#[derive(Default)]
pub struct Diag(pub Mutex<Vec<&'static str>>);

impl PlaybackDiag for Diag {
    fn switch_resolve_done(&self, _: &str, source: &'static str) {
        self.0.lock().unwrap().push(source);
    }

    fn switch_started(&self, _: &str) {
        self.0.lock().unwrap().push("started");
    }

    fn switch_committed(&self, _: &str) {
        self.0.lock().unwrap().push("committed");
    }

    fn switch_old_released(&self, _: &str) {
        self.0.lock().unwrap().push("old_released");
    }
}

pub struct Rig {
    pub auth: Harness,
    pub service: Arc<PlaybackService>,
    pub remote: Arc<Remote>,
    pub controller: Arc<TestPorts>,
    pub diag: Arc<Diag>,
    pub foreground: Arc<ForegroundActivityGate>,
    film: Arc<Film>,
}

pub type SwitchTask = JoinHandle<Result<OpenedPlayback, DomainError>>;

pub fn video(id: &str) -> MediaEntryRef {
    entry(id, MediaCategory::Video, Some("root"))
}

impl Rig {
    pub async fn new() -> Self {
        Self::with_film(None, (1..=5).map(|n| video(&format!("{n:02}"))).collect()).await
    }

    pub async fn with_film(local: Option<Vec<MediaEntryRef>>, items: Vec<MediaEntryRef>) -> Self {
        let auth = Harness::new().await;
        let cap = CapabilityService::new(
            include_str!("../../../../specs/providers/pikpak/catalog.json"),
            &[("media.stream.resolve", AdapterKind::Fake)],
        )
        .unwrap();
        let remote = Arc::new(Remote::default());
        let controller = TestPorts::shared(items.clone());
        let diag = Arc::new(Diag::default());
        let foreground = Arc::new(ForegroundActivityGate::default());
        let film = Arc::new(Film {
            local,
            remote: items,
            page_gate: Mutex::default(),
        });
        let service = PlaybackService::new(
            Arc::new(cap),
            auth.session.clone(),
            remote.clone(),
            controller.clone(),
            controller.clone(),
            auth.history.clone(),
            controller.clone(),
            controller.clone(),
        )
        .with_sibling_source(film.clone())
        .with_local_film_source(film.clone())
        .with_media_content(remote.clone())
        .with_diag(diag.clone())
        .with_foreground_gate(foreground.clone());
        Self {
            auth,
            service: Arc::new(service),
            remote,
            controller,
            diag,
            foreground,
            film,
        }
    }

    pub async fn open(&self, window: &str, id: &str) -> OpenedPlayback {
        with_timeout(
            "open",
            self.service
                .open(&self.auth.session_id, window, EntryId(id.into())),
        )
        .await
        .unwrap()
    }

    pub async fn ready(&self, id: &str) -> OpenedPlayback {
        self.open(WINDOW, id).await;
        self.siblings(WINDOW).await;
        self.current()
    }

    pub async fn siblings(&self, window: &str) {
        with_timeout("siblings", self.service.wait_for_siblings(window)).await;
    }

    pub async fn close(&self) {
        with_timeout("close", self.service.close_window(WINDOW)).await;
    }

    pub fn current(&self) -> OpenedPlayback {
        self.service.bootstrap(WINDOW).unwrap().opened
    }

    pub async fn select(&self, key: &SessionKey, id: &str) -> Result<OpenedPlayback, DomainError> {
        with_timeout(
            "select",
            self.service.control(
                key,
                &self.auth.session_id,
                PlaybackAction::Select(EntryId(id.into())),
            ),
        )
        .await
    }

    pub fn spawn_select(&self, key: &SessionKey, id: &str) -> SwitchTask {
        let service = self.service.clone();
        let session = self.auth.session_id.clone();
        let key = key.clone();
        let action = PlaybackAction::Select(EntryId(id.into()));
        tokio::spawn(async move { service.control(&key, &session, action).await })
    }

    pub fn spawn_close(&self) -> JoinHandle<()> {
        let service = self.service.clone();
        tokio::spawn(async move { service.close_window(WINDOW).await })
    }

    pub fn gate_siblings(&self) -> Arc<Latch> {
        let gate = Latch::new();
        *self.film.page_gate.lock().unwrap() = Some(gate.clone());
        gate
    }

    pub fn fail_start(&self, error: DomainError) {
        *self.controller.start_error.lock().unwrap() = Some(error);
    }

    pub fn gate_release(&self) -> Arc<Latch> {
        let gate = Latch::new();
        *self.controller.release_gate.lock().unwrap() = Some(gate.clone());
        gate
    }

    pub fn starts(&self) -> usize {
        self.controller.start.load(Ordering::SeqCst)
    }

    pub fn marks(&self) -> Vec<&'static str> {
        self.diag.0.lock().unwrap().clone()
    }

    pub fn grants(&self) -> Vec<String> {
        self.controller
            .m8b
            .started_with
            .lock()
            .unwrap()
            .iter()
            .map(|(_, start)| start.grant.expose().to_owned())
            .collect()
    }

    pub fn released(&self) -> Vec<SessionKey> {
        self.controller.released_keys.lock().unwrap().clone()
    }

    pub async fn prefetch(&self, id: &str) {
        until("prefetch", || !self.remote.for_entry(id).is_empty()).await;
    }
}

pub async fn until(label: &'static str, condition: impl Fn() -> bool) {
    with_timeout(label, async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await;
}

pub async fn entered(gate: &Latch) {
    with_timeout("gate entered", gate.entered()).await;
}

pub async fn join<T>(task: JoinHandle<T>) -> T {
    with_timeout("task joined", task).await.unwrap()
}

pub async fn flush_ready_tasks() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}
