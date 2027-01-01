//! VWR-B13 (PERF-V1 Phase 0): the debug switch timeline.
//!
//! Proves attempt identity (one open attempt per window, overlapping IPCs
//! flagged) and instance attribution (native marks bind to the attempt by
//! player instance id before `loadfile`, so old or failed candidates never
//! join the new attempt). Switch behaviour itself is unchanged; these tests
//! read only the emitted `op=playback_timeline` lines.

use std::{
    sync::Arc,
    sync::atomic::Ordering,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    playback::{
        DefaultAppOpener, FilmSource, HistoryService, HostActionSink, MediaDescriptor,
        PlaybackClock, PlaybackDiag, PlaybackRemote, PlaybackService, SiblingsPage,
    },
    session::SessionService,
};
use mypikpak_desktop::{
    platform::{
        credentials::FakeCredentialStore,
        diag::{
            PlaybackSwitchDiag, playback_switch_bind, playback_switch_native_mark,
            playback_switch_return, playback_switch_start, playback_timeline_lines,
            playback_timeline_reset,
        },
        mpv::{GrantResolver, MpvController, SecretText},
    },
    wiring::run_event_pump,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, MediaCategory, MediaEntryRef, MediaVariant, PlaybackAction, SessionKey,
        StreamGrant, VariantLabel,
    },
};
use mypikpak_provider_fake::auth::{Account, FakeAuth};
use tokio::sync::mpsc;

use super::fake_ffi::{FakeMpvApi, QueuedEvent};
use super::waiting::wait_until_async;

use mypikpak_core::playback::PinFuture;

#[path = "subtitle_auto.rs"]
mod subtitle_auto;

fn block(f: impl std::future::Future<Output = ()>) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(f);
}

fn switch_lines(request: u64) -> Vec<String> {
    let tag = format!(" switch={request} window=");
    playback_timeline_lines()
        .into_iter()
        .filter(|line| line.contains(&tag))
        .collect()
}

fn mark_of(line: &str) -> String {
    line.split("mark=")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_default()
        .to_owned()
}

pub(super) fn mark_seq(request: u64) -> Vec<String> {
    switch_lines(request).iter().map(|l| mark_of(l)).collect()
}

async fn marks_with_retirement_checked(request: u64) -> Vec<String> {
    wait_until_async("retirement mark", || {
        has_mark(request, "switch_old_released")
    })
    .await;
    let mut marks = mark_seq(request);
    let committed = marks
        .iter()
        .position(|mark| mark == "switch_committed")
        .unwrap();
    let released = marks
        .iter()
        .position(|mark| mark == "switch_old_released")
        .unwrap();
    assert!(committed < released, "{marks:?}");
    assert_eq!(count_mark(request, "switch_old_released"), 1);
    marks.remove(released);
    marks
}

fn t_ms_of(line: &str) -> i64 {
    line.split("t_ms=")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .unwrap_or(i64::MIN)
}

fn has_mark(request: u64, mark: &str) -> bool {
    mark_seq(request).iter().any(|m| m == mark)
}

fn count_mark(request: u64, mark: &str) -> usize {
    mark_seq(request).iter().filter(|m| *m == mark).count()
}

struct StaticResolver;
impl GrantResolver for StaticResolver {
    fn resolve(&self, _account: &str, grant: &StreamGrant) -> Result<SecretText, DomainError> {
        Ok(SecretText::new(format!(
            "https://cdn.example.invalid/{}.mp4",
            grant.expose()
        )))
    }
}

struct RealClock;
impl PlaybackClock for RealClock {
    fn now_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }
}

struct StubRemote;
impl PlaybackRemote for StubRemote {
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
        _: &'a str,
        _: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        Box::pin(async {
            Ok(MediaDescriptor {
                duration_ms: 60_000,
                variants: vec![MediaVariant {
                    variant_id: "orig".into(),
                    label: VariantLabel::Original,
                    selectable: true,
                }],
            })
        })
    }
    fn refresh<'a>(
        &'a self,
        _: &'a str,
        _: &'a EntryId,
        _: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
        Box::pin(async { Ok(StreamGrant::new("g-switch".into())) })
    }
}

fn video_ref(id: &str) -> MediaEntryRef {
    MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId(id.into()),
        entry_name: format!("{id}.mp4"),
        category: MediaCategory::Video,
        parent_id: None,
        size_bytes: None,
        modified_at: None,
    }
}

struct StubFilms;
impl FilmSource for StubFilms {
    fn entry<'a>(
        &'a self,
        _: &'a str,
        id: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaEntryRef, DomainError>> {
        let id = id.clone();
        Box::pin(async move { Ok(video_ref(&id.0)) })
    }
    fn siblings<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a EntryId>,
        _: MediaCategory,
        _: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
        Box::pin(async {
            Ok(SiblingsPage {
                items: vec![video_ref("e1"), video_ref("e2")],
                next_cursor: None,
            })
        })
    }
}

struct StubHost;
impl HostActionSink for StubHost {
    fn request<'a>(
        &'a self,
        _: &'a mypikpak_domain::playback::ViewerHostAction,
        _: &'a MediaEntryRef,
        _: &'a SessionKey,
    ) -> PinFuture<'a, Result<bool, DomainError>> {
        Box::pin(async { Ok(true) })
    }
}

struct StubOpener;
impl DefaultAppOpener for StubOpener {
    fn open<'a>(&'a self, _: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

/// Service + mpv controller on the fake FFI, wired through the real
/// `PlaybackSwitchDiag` port (the production `build_playback_services` shape).
struct Stack {
    api: Arc<FakeMpvApi>,
    svc: Arc<PlaybackService>,
    sid: String,
    _dir: tempfile::TempDir,
}

impl Stack {
    async fn build(tag: &'static str) -> Self {
        Self::build_with_pump(tag, true).await
    }

    async fn build_with_pump(tag: &'static str, subtitle_auto: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let catalog = include_str!("../../../../specs/providers/pikpak/catalog.json");
        let cap = Arc::new(
            CapabilityService::new(
                catalog,
                &[
                    ("auth.session.login", AdapterKind::Fake),
                    ("media.stream.resolve", AdapterKind::Fake),
                    ("media.stream.refresh", AdapterKind::Fake),
                ],
            )
            .unwrap(),
        );
        let sess = Arc::new(SessionService::new(
            format!("pv1-{tag}"),
            cap.clone(),
            Some(Arc::new(FakeAuth::default())),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        ));
        let sid = sess
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        let hist = Arc::new(HistoryService::new(
            Arc::new(RealClock),
            Arc::new(|| Some("tok".into())),
            sess.clone(),
        ));
        let api = Arc::new(FakeMpvApi::default());
        let (tx, rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(MpvController::new(
            api.clone(),
            Arc::new(StaticResolver),
            Arc::new(|_| Some(0x7f01)),
            false,
            tx,
        ));
        let svc = Arc::new(
            PlaybackService::new(
                cap,
                sess,
                Arc::new(StubRemote),
                Arc::new(StubFilms),
                ctrl,
                hist,
                Arc::new(StubOpener),
                Arc::new(StubHost),
            )
            .with_diag(Arc::new(PlaybackSwitchDiag)),
        );
        if subtitle_auto {
            tokio::spawn(run_event_pump(svc.clone(), rx));
        } else {
            let svc = svc.clone();
            tokio::spawn(async move {
                let mut rx = rx;
                while let Some(event) = rx.recv().await {
                    if let Some(key) = svc.apply_media_event_sync(event) {
                        svc.run_reconnect(key).await;
                    }
                }
            });
        }
        Self {
            api,
            svc,
            sid,
            _dir: dir,
        }
    }

    /// Open `viewer-1` on `e1` and wait until the [e1, e2] film queue lands.
    async fn opened(self: &Arc<Self>) -> mypikpak_core::playback::OpenedPlayback {
        let op = self
            .svc
            .open(&self.sid, "viewer-1", EntryId("e1".into()))
            .await
            .unwrap();
        self.svc.wait_for_siblings("viewer-1").await;
        op
    }

    fn spawn_step(
        self: &Arc<Self>,
        key: &SessionKey,
    ) -> tokio::task::JoinHandle<Result<mypikpak_core::playback::OpenedPlayback, DomainError>> {
        let svc = self.svc.clone();
        let sid = self.sid.clone();
        let key = key.clone();
        tokio::spawn(async move { svc.control(&key, &sid, PlaybackAction::StepNext).await })
    }
}

#[test]
fn switch_marks_in_causal_order() {
    let _serial = super::timeline_lock();
    block(async {
        let stack = Arc::new(Stack::build("causal").await);
        playback_timeline_reset();
        let op = stack.opened().await;
        let req = playback_switch_start("viewer-1");
        let stepped = stack
            .svc
            .control(&op.key, &stack.sid, PlaybackAction::StepNext)
            .await
            .unwrap();
        assert_eq!(stepped.key.generation, op.key.generation + 1);
        // The first frame of the new instance arrives before the IPC returns.
        stack.api.push_event(1, QueuedEvent::PlaybackRestart);
        wait_until_async("first_frame attributed", || has_mark(req, "first_frame")).await;
        playback_switch_return("viewer-1", req);
        assert_eq!(
            marks_with_retirement_checked(req).await,
            [
                "switch_ipc_start",
                "switch_resolve_done",
                "loadfile_sent",
                "file_loaded",
                "switch_started",
                "switch_committed",
                "first_frame",
                "switch_ipc_return",
            ]
        );
        let lines = switch_lines(req);
        assert!(
            lines.iter().all(|l| l.contains("window=viewer-1")),
            "{lines:?}"
        );
        assert!(lines.iter().all(|l| !l.contains("overlapped")), "{lines:?}");
        assert_eq!(
            lines
                .iter()
                .filter(|l| l.contains("source=network"))
                .count(),
            1
        );
        let times: Vec<i64> = lines.iter().map(|l| t_ms_of(l)).collect();
        assert_eq!(times.first(), Some(&0), "switch_ipc_start anchors t_ms=0");
        assert!(
            times.windows(2).all(|w| w[0] <= w[1]),
            "t_ms non-decreasing: {lines:?}"
        );
    });
}

#[test]
fn two_windows_do_not_mix() {
    let _serial = super::timeline_lock();
    block(async {
        let stack = Arc::new(Stack::build("twowin").await);
        playback_timeline_reset();
        let a = stack.opened().await;
        let b = stack
            .svc
            .open(&stack.sid, "viewer-2", EntryId("e1".into()))
            .await
            .unwrap();
        stack.svc.wait_for_siblings("viewer-2").await;
        let req_a = playback_switch_start("viewer-1");
        let req_b = playback_switch_start("viewer-2");
        let sa = stack.svc.clone();
        let sb = stack.svc.clone();
        let sid_a = stack.sid.clone();
        let sid_b = stack.sid.clone();
        let (ra, rb) = tokio::join!(
            sa.control(&a.key, &sid_a, PlaybackAction::StepNext),
            sb.control(&b.key, &sid_b, PlaybackAction::StepNext),
        );
        ra.unwrap();
        rb.unwrap();
        playback_switch_return("viewer-1", req_a);
        playback_switch_return("viewer-2", req_b);
        assert_ne!(req_a, req_b);
        // Concurrent switches only ever partition by window: cross-window
        // overlap is NOT an overlap (the flag is per window attempt).
        let la = switch_lines(req_a);
        let lb = switch_lines(req_b);
        assert!(
            la.iter().all(|l| l.contains("window=viewer-1"))
                && lb.iter().all(|l| l.contains("window=viewer-2")),
            "{la:?} {lb:?}"
        );
        assert!(
            la.iter().all(|l| !l.contains("overlapped"))
                && lb.iter().all(|l| !l.contains("overlapped")),
            "{la:?} {lb:?}"
        );
        let expected = [
            "switch_ipc_start",
            "switch_resolve_done",
            "loadfile_sent",
            "file_loaded",
            "switch_started",
            "switch_committed",
            "switch_ipc_return",
        ];
        assert_eq!(marks_with_retirement_checked(req_a).await, expected);
        assert_eq!(marks_with_retirement_checked(req_b).await, expected);
    });
}

#[test]
fn old_instance_restart_not_attributed() {
    let _serial = super::timeline_lock();
    block(async {
        let stack = Arc::new(Stack::build("oldinst").await);
        playback_timeline_reset();
        let op = stack.opened().await;
        let req = playback_switch_start("viewer-1");
        // Keep the candidate blocked in `start` so both players are alive.
        stack
            .api
            .auto_loaded_on_loadfile
            .store(false, Ordering::SeqCst);
        let task = stack.spawn_step(&op.key);
        wait_until_async("candidate player created", || {
            stack.api.handles_count() == 2
        })
        .await;
        // A restart from the OLD instance never joins the attempt.
        stack.api.push_event(0, QueuedEvent::PlaybackRestart);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(count_mark(req, "first_frame"), 0);
        stack.api.push_event(1, QueuedEvent::FileLoaded);
        task.await.unwrap().unwrap();
        // After commit the old instance is still unbound: restarts drop.
        stack.api.push_event(0, QueuedEvent::PlaybackRestart);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(count_mark(req, "first_frame"), 0);
        // The bound instance fires exactly once.
        stack.api.push_event(1, QueuedEvent::PlaybackRestart);
        wait_until_async("new instance restart attributed", || {
            count_mark(req, "first_frame") == 1
        })
        .await;
        stack.api.push_event(1, QueuedEvent::PlaybackRestart);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(count_mark(req, "first_frame"), 1);
        playback_switch_return("viewer-1", req);
    });
}

#[test]
fn failed_candidate_then_retry_same_generation_attributed_to_new_instance() {
    let _serial = super::timeline_lock();
    playback_timeline_reset();
    let req = playback_switch_start("viewer-9");
    playback_switch_bind("viewer-9", 401);
    playback_switch_native_mark(401, "loadfile_sent");
    // Same-generation retry rebinds the attempt: the failed candidate's late
    // events are dropped, the new instance carries file_loaded/first_frame.
    playback_switch_bind("viewer-9", 402);
    playback_switch_native_mark(401, "file_loaded");
    playback_switch_native_mark(401, "first_frame");
    playback_switch_native_mark(402, "loadfile_sent");
    playback_switch_native_mark(402, "file_loaded");
    let diag = PlaybackSwitchDiag;
    diag.switch_started("viewer-9");
    playback_switch_native_mark(402, "first_frame");
    playback_switch_native_mark(402, "first_frame");
    playback_switch_return("viewer-9", req);
    assert_eq!(
        mark_seq(req),
        [
            "switch_ipc_start",
            "loadfile_sent",
            "loadfile_sent",
            "file_loaded",
            "switch_started",
            "first_frame",
            "switch_ipc_return",
        ]
    );
    assert_eq!(count_mark(req, "file_loaded"), 1);
    assert_eq!(count_mark(req, "first_frame"), 1);
}

#[test]
fn native_event_before_slot_insert_attributed_by_instance() {
    let _serial = super::timeline_lock();
    block(async {
        let stack = Arc::new(Stack::build("preinsert").await);
        playback_timeline_reset();
        let op = stack.opened().await;
        let req = playback_switch_start("viewer-1");
        stack
            .api
            .auto_loaded_on_loadfile
            .store(false, Ordering::SeqCst);
        let task = stack.spawn_step(&op.key);
        // mpv plays nothing before `loadfile`, and the instance is bound by then.
        wait_until_async("candidate player got loadfile", || {
            stack.api.handles_count() == 2 && stack.api.command_seen(1, "loadfile")
        })
        .await;
        // The candidate is still blocked awaiting file-loaded: its slot is
        // not inserted and nothing is committed, yet the restart lands on the
        // attempt through the instance binding alone.
        stack.api.push_event(1, QueuedEvent::PlaybackRestart);
        wait_until_async("first_frame marked before commit", || {
            has_mark(req, "first_frame")
        })
        .await;
        assert!(
            !task.is_finished(),
            "the switch still awaits file-loaded when the restart was attributed"
        );
        stack.api.push_event(1, QueuedEvent::FileLoaded);
        task.await.unwrap().unwrap();
        playback_switch_return("viewer-1", req);
        let got = mark_seq(req);
        let restart = got.iter().position(|m| m == "first_frame").unwrap();
        let started = got.iter().position(|m| m == "switch_started").unwrap();
        assert!(
            restart < started,
            "native marks precede the core marks: {got:?}"
        );
    });
}

#[test]
fn overlapping_switch_ipcs_flagged() {
    let _serial = super::timeline_lock();
    playback_timeline_reset();
    let first = playback_switch_start("viewer-o");
    // A second switch IPC for the same window while the first is open: both
    // attempts are flagged and excluded from statistics.
    let second = playback_switch_start("viewer-o");
    let diag = PlaybackSwitchDiag;
    diag.switch_started("viewer-o");
    playback_switch_return("viewer-o", second);
    playback_switch_return("viewer-o", first);
    let first_lines = switch_lines(first);
    let second_lines = switch_lines(second);
    assert!(
        first_lines
            .iter()
            .any(|l| l.contains("mark=switch_overlapped") && l.contains("overlapped=1")),
        "{first_lines:?}"
    );
    assert!(
        second_lines.iter().all(|l| l.contains("overlapped=1")),
        "{second_lines:?}"
    );
    // Core milestones route to the newest attempt only.
    assert_eq!(count_mark(first, "switch_started"), 0);
    assert_eq!(count_mark(second, "switch_started"), 1);
    // The superseded attempt's late return emits nothing further.
    assert_eq!(mark_seq(first), ["switch_ipc_start", "switch_overlapped"]);
    assert_eq!(
        mark_seq(second),
        ["switch_ipc_start", "switch_started", "switch_ipc_return"]
    );
}
