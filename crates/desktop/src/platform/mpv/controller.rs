//! `MediaSessionController` v2 implementation backed by libmpv (M8-R79..R90).

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use mypikpak_core::playback::PinFuture;
use mypikpak_domain::{
    error::DomainError,
    playback::{PlaybackEvent, PlaybackPhase, SessionKey},
};
use tokio::sync::mpsc;

use super::ffi::MpvApi;
use super::player::Player;
use super::proxy_option::MpvProxyOption;
use super::subtitle_fs::{
    cleanup_retired_files, cleanup_stale_subtitle_temp_files, cleanup_temp_files,
};
pub use super::swap::{GrantResolver, ResolvedGrant, SecretText, WidLookup};
use super::swap::{
    LabelRevealNotify, LiveSlot, MPV_PAUSE_SILENCE_TIMEOUT, PauseClock, PauseObserver, SessionSlot,
    SystemPauseClock, map_cmd_err, set_audio_silence,
};

pub(crate) struct TimerHandle {
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
    join: tokio::task::JoinHandle<()>,
}

impl TimerHandle {
    pub(crate) fn new(
        cancel: tokio::sync::oneshot::Sender<()>,
        join: tokio::task::JoinHandle<()>,
    ) -> Self {
        Self {
            cancel: Some(cancel),
            join,
        }
    }
}

impl Drop for TimerHandle {
    fn drop(&mut self) {
        if let Some(tx) = self.cancel.take() {
            let _ = tx.send(());
        }
        self.join.abort();
    }
}

pub(super) type ReleasedKeys = Mutex<VecDeque<(String, String, u64)>>;

/// Snapshot of the controller fields every player build takes into its
/// blocking construct call.
pub(super) struct PlayerInputs {
    pub api: Arc<dyn MpvApi>,
    pub allow_file: bool,
    pub ao_null: bool,
    pub sink: mpsc::UnboundedSender<PlaybackEvent>,
    pub key: SessionKey,
    pub observer: Option<PauseObserver>,
    pub reveal: Option<LabelRevealNotify>,
    pub proxy_option: String,
    pub stream_id: Option<String>,
    pub failure_lookup: Option<Arc<dyn mypikpak_core::playback::StreamFailureLookup>>,
}
pub(super) type SessionMap = Arc<Mutex<HashMap<(String, u64), SessionSlot>>>;

struct TimerDrop(Arc<AtomicUsize>);
impl Drop for TimerDrop {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct MpvController {
    pub(super) api: Arc<dyn MpvApi>,
    pub(super) resolver: Arc<dyn GrantResolver>,
    pub(super) wid_lookup: WidLookup,
    pub(super) allow_file_in_debug: bool,
    pub(super) ao_null: bool,
    pub(super) clock: Arc<dyn PauseClock>,
    pub(super) event_sink: mpsc::UnboundedSender<PlaybackEvent>,
    pub(super) sessions: SessionMap,
    pub(super) released_keys: ReleasedKeys,
    pub(super) active_timers: Arc<AtomicUsize>,
    pub(super) reveal_hook: Mutex<Option<LabelRevealNotify>>,
    prewarm_ran: AtomicBool,
    pub(super) proxy_option: Arc<RwLock<MpvProxyOption>>,
}

impl MpvController {
    pub fn new(
        api: Arc<dyn MpvApi>,
        resolver: Arc<dyn GrantResolver>,
        wid_lookup: WidLookup,
        allow_file_in_debug: bool,
        event_sink: mpsc::UnboundedSender<PlaybackEvent>,
    ) -> Self {
        Self::build(
            api,
            resolver,
            wid_lookup,
            allow_file_in_debug,
            false,
            Arc::new(SystemPauseClock),
            event_sink,
            Arc::new(RwLock::new(MpvProxyOption::default())),
        )
    }

    pub fn new_with_proxy(
        api: Arc<dyn MpvApi>,
        resolver: Arc<dyn GrantResolver>,
        wid_lookup: WidLookup,
        allow_file_in_debug: bool,
        event_sink: mpsc::UnboundedSender<PlaybackEvent>,
        proxy_option: Arc<RwLock<MpvProxyOption>>,
    ) -> Self {
        Self::build(
            api,
            resolver,
            wid_lookup,
            allow_file_in_debug,
            false,
            Arc::new(SystemPauseClock),
            event_sink,
            proxy_option,
        )
    }

    #[doc(hidden)]
    pub fn with_clock(
        api: Arc<dyn MpvApi>,
        resolver: Arc<dyn GrantResolver>,
        wid_lookup: WidLookup,
        allow_file_in_debug: bool,
        clock: Arc<dyn PauseClock>,
        event_sink: mpsc::UnboundedSender<PlaybackEvent>,
    ) -> Self {
        Self::build(
            api,
            resolver,
            wid_lookup,
            allow_file_in_debug,
            false,
            clock,
            event_sink,
            Arc::new(RwLock::new(MpvProxyOption::default())),
        )
    }

    #[doc(hidden)]
    pub fn new_for_smoke_test(
        api: Arc<dyn MpvApi>,
        resolver: Arc<dyn GrantResolver>,
        wid_lookup: WidLookup,
        allow_file_in_debug: bool,
        ao_null: bool,
        event_sink: mpsc::UnboundedSender<PlaybackEvent>,
    ) -> Self {
        Self::build(
            api,
            resolver,
            wid_lookup,
            allow_file_in_debug,
            ao_null,
            Arc::new(SystemPauseClock),
            event_sink,
            Arc::new(RwLock::new(MpvProxyOption::default())),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        api: Arc<dyn MpvApi>,
        resolver: Arc<dyn GrantResolver>,
        wid_lookup: WidLookup,
        allow_file_in_debug: bool,
        ao_null: bool,
        clock: Arc<dyn PauseClock>,
        event_sink: mpsc::UnboundedSender<PlaybackEvent>,
        proxy_option: Arc<RwLock<MpvProxyOption>>,
    ) -> Self {
        cleanup_stale_subtitle_temp_files();
        Self {
            api,
            resolver,
            wid_lookup,
            allow_file_in_debug,
            ao_null,
            clock,
            event_sink,
            sessions: Arc::new(Mutex::new(HashMap::new())),
            released_keys: Mutex::new(VecDeque::new()),
            active_timers: Arc::new(AtomicUsize::new(0)),
            reveal_hook: Mutex::new(None),
            prewarm_ran: AtomicBool::new(false),
            proxy_option,
        }
    }

    /// M8-R98-A: wiring installs the window-reveal notification here; every
    /// player built by this controller gets it before its `loadfile`.
    pub fn set_reveal_hook(&self, notify: LabelRevealNotify) {
        *mypikpak_core::sync::lock(&self.reveal_hook) = Some(notify);
    }

    /// M8-R98b-3: one-shot, silent GPU/VO pre-warm (measured cold-first-frame
    /// cost minus warm). Creates and destroys a media-less dummy player on a
    /// blocking thread against a never-shown off-screen window; no session,
    /// no file, no visible window (PK-010), failures ignored.
    pub fn prewarm(self: &Arc<Self>) {
        if self.prewarm_ran.swap(true, Ordering::SeqCst) {
            return;
        }
        let api = self.api.clone();
        let proxy_option = mypikpak_core::sync::read(&self.proxy_option).0.clone();
        crate::wiring::registry().spawn(
            "mpv.controller.prewarm",
            mypikpak_core::tasks::TaskScope::Global,
            async move {
                let ran = mypikpak_core::tasks::spawn_blocking(move || {
                    super::prewarm::run_dummy_player(api, &proxy_option);
                })
                .await;
                // Failures are silent by ruling; a cancelled blocking task only
                // means the app is shutting down.
                let _ = ran;
            },
        );
    }

    #[doc(hidden)]
    pub fn session_count(&self) -> usize {
        mypikpak_core::sync::lock(&self.sessions).len()
    }

    #[doc(hidden)]
    pub fn active_timer_count(&self) -> usize {
        self.active_timers.load(Ordering::SeqCst)
    }

    #[doc(hidden)]
    pub fn released_key_count(&self) -> usize {
        mypikpak_core::sync::lock(&self.released_keys).len()
    }

    // reuse-ignore: snapshots controller fields for a player build; start_and_wait_sync performs the build
    pub(super) fn player_inputs(
        &self,
        key: &SessionKey,
        stream_id: Option<String>,
    ) -> PlayerInputs {
        PlayerInputs {
            api: self.api.clone(),
            allow_file: self.allow_file_in_debug,
            ao_null: self.ao_null,
            sink: self.event_sink.clone(),
            key: key.clone(),
            observer: self.pause_observer(),
            reveal: mypikpak_core::sync::lock(&self.reveal_hook).clone(),
            proxy_option: mypikpak_core::sync::read(&self.proxy_option).0.clone(),
            stream_id,
            failure_lookup: self.resolver.failure_lookup(),
        }
    }

    pub(super) fn pause_observer(&self) -> Option<PauseObserver> {
        let rt = tokio::runtime::Handle::try_current().ok()?;
        let (sessions, clock, active_timers) = (
            self.sessions.clone(),
            self.clock.clone(),
            self.active_timers.clone(),
        );
        Some(Arc::new(move |key, is_paused| {
            Self::sync_pause_slot(&sessions, &clock, &active_timers, &rt, key, is_paused);
        }))
    }

    pub(super) fn sync_pause_slot(
        sessions: &SessionMap,
        clock: &Arc<dyn PauseClock>,
        active_timers: &Arc<AtomicUsize>,
        rt: &tokio::runtime::Handle,
        key: &SessionKey,
        is_paused: bool,
    ) {
        let map_key = (key.window_label.0.clone(), key.generation);
        let mut guard = mypikpak_core::sync::lock(sessions);
        let Some(slot) = guard.get_mut(&map_key) else {
            return;
        };
        if slot.released || slot.player.is_none() {
            return;
        }
        if is_paused {
            if !slot.silence_active || slot.timer_handle.is_some() {
                return;
            }
            let (s2, c2, a2, rt2) = (
                sessions.clone(),
                clock.clone(),
                active_timers.clone(),
                rt.clone(),
            );
            let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
            a2.fetch_add(1, Ordering::SeqCst);
            let drop_guard = TimerDrop(a2);
            let join = crate::wiring::registry().spawn_on(
                rt,
                "mpv.controller.pause_timer",
                mypikpak_core::tasks::TaskScope::Global,
                async move {
                    let _drop_guard = drop_guard;
                    tokio::select! {
                        _ = cancel_rx => return,
                        _ = c2.sleep(MPV_PAUSE_SILENCE_TIMEOUT) => {}
                    }
                    let (player, slock) = {
                        let mut g = mypikpak_core::sync::lock(&s2);
                        let Some(sl) = g.get_mut(&map_key) else {
                            return;
                        };
                        if sl.timer_handle.take().is_none() || sl.released || !sl.silence_active {
                            return;
                        }
                        sl.silence_active = false;
                        (sl.player.clone(), sl.silence_lock.clone())
                    };
                    if let Some(p) = player {
                        let _ = rt2
                            .spawn_blocking(move || {
                                let _guard = mypikpak_core::sync::lock(&slock);
                                let still_disabled = mypikpak_core::sync::lock(&s2)
                                    .get(&map_key)
                                    .is_some_and(|sl| !sl.released && !sl.silence_active);
                                if still_disabled {
                                    set_audio_silence(&p, false);
                                }
                            })
                            .await;
                    }
                },
            );
            slot.timer_handle = Some(TimerHandle::new(cancel_tx, join));
        } else {
            slot.timer_handle = None;
            if !slot.silence_active {
                slot.silence_active = true;
                if let Some(p) = slot.player.clone() {
                    let slock = slot.silence_lock.clone();
                    let s2 = sessions.clone();
                    rt.spawn_blocking(move || {
                        let _guard = mypikpak_core::sync::lock(&slock);
                        let still_active = mypikpak_core::sync::lock(&s2)
                            .get(&map_key)
                            .is_some_and(|sl| !sl.released && sl.silence_active);
                        if still_active {
                            set_audio_silence(&p, true);
                        }
                    });
                }
            }
        }
    }

    /// Attaches the newly created viewer window HWND when `playback_open`
    /// creates the window after `PlaybackService::open` called `start` (M8-R85).
    pub async fn attach_window(&self, window_label: &str, wid: u64) -> Result<(), DomainError> {
        let (key, start, resolved) = {
            let mut guard = mypikpak_core::sync::lock(&self.sessions);
            let Some((_, slot)) = guard
                .iter_mut()
                .find(|((w, _), s)| w == window_label && !s.released && s.pending.is_some())
            else {
                return Ok(());
            };
            let Some(pending) = slot.pending.take() else {
                return Ok(());
            };
            let stream_id = pending.2.stream_id.clone();
            slot.stream_id = stream_id;
            pending
        };
        let inputs = self.player_inputs(&key, resolved.stream_id.clone());
        let start_paused = start.paused;
        let built = mypikpak_core::tasks::spawn_blocking(move || {
            super::swap::build_player_sync(
                inputs.api,
                inputs.allow_file,
                inputs.ao_null,
                inputs.sink,
                &inputs.key,
                wid,
                &start,
                &resolved.url,
                inputs.stream_id,
                inputs.failure_lookup,
                false,
                true,
                PlaybackPhase::Loading,
                inputs.observer,
                inputs.reveal,
                &inputs.proxy_option,
            )
        })
        .await;

        let (player, fwd, track_state, mut temp_subs, _) = match built {
            Ok(Ok(b)) => b,
            Ok(Err(err)) => {
                if let Some(mut slot) = mypikpak_core::sync::lock(&self.sessions)
                    .remove(&(key.window_label.0.clone(), key.generation))
                {
                    cleanup_temp_files(&mut slot.temp_subtitles);
                    cleanup_retired_files(&mut slot.retired_subtitles);
                }
                return Err(err);
            }
            Err(_) => {
                if let Some(mut slot) = mypikpak_core::sync::lock(&self.sessions)
                    .remove(&(key.window_label.0.clone(), key.generation))
                {
                    cleanup_temp_files(&mut slot.temp_subtitles);
                    cleanup_retired_files(&mut slot.retired_subtitles);
                }
                return Err(DomainError::DriveNotFound);
            }
        };

        let inserted = {
            let mut guard = mypikpak_core::sync::lock(&self.sessions);
            if let Some(slot) = guard.get_mut(&(window_label.to_owned(), key.generation))
                && !slot.released
            {
                slot.player = Some(player.clone());
                slot.forward_enabled = fwd;
                slot.track_state = track_state;
                slot.merge_temp_subtitles(&mut temp_subs);
                true
            } else {
                false
            }
        };
        if !inserted {
            Self::discard_player(player, temp_subs, Vec::new()).await;
        } else if start_paused && let Ok(rt) = tokio::runtime::Handle::try_current() {
            Self::sync_pause_slot(
                &self.sessions,
                &self.clock,
                &self.active_timers,
                &rt,
                &key,
                true,
            );
        }
        Ok(())
    }

    pub(super) async fn discard_player(
        player: Arc<Player>,
        mut temp_subs: HashMap<String, PathBuf>,
        mut retired_subs: Vec<PathBuf>,
    ) {
        let _ = mypikpak_core::tasks::spawn_blocking(move || player.close()).await;
        cleanup_temp_files(&mut temp_subs);
        cleanup_retired_files(&mut retired_subs);
    }

    /// Runs one blocking mpv call on the live player off the async workers.
    pub(super) fn run_on_live_player<'a, T, F>(
        &'a self,
        key: &'a SessionKey,
        op: F,
    ) -> PinFuture<'a, Result<T, DomainError>>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Player>) -> Result<T, DomainError> + Send + 'static,
    {
        let key = key.clone();
        Box::pin(async move {
            let (player, _, _) = self.live_player(&key)?;
            mypikpak_core::tasks::spawn_blocking(move || op(player))
                .await
                .map_err(|_| DomainError::DriveNotFound)?
        })
    }

    pub(super) fn set_prop<'a>(
        &'a self,
        key: &'a SessionKey,
        prop: &'static str,
        val: String,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.run_on_live_player(key, move |player| {
            player.set_property_string(prop, &val).map_err(map_cmd_err)
        })
    }

    pub(super) fn live_player(&self, key: &SessionKey) -> Result<LiveSlot, DomainError> {
        let guard = mypikpak_core::sync::lock(&self.sessions);
        let Some(slot) = guard.get(&(key.window_label.0.clone(), key.generation)) else {
            return Err(DomainError::StaleSession);
        };
        if slot.released {
            return Err(DomainError::StaleSession);
        }
        let player = slot.player.clone().ok_or(DomainError::InvalidInput)?;
        Ok((
            player,
            slot.forward_enabled.clone(),
            slot.track_state.clone(),
        ))
    }
}
