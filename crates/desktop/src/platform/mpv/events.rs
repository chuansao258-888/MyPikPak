//! Event loop, async-argument lifetime pinning, and non-blocking event
//! forwarding for one mpv client (M8-R69, M8-R77, M8-R79).

use std::collections::HashMap;
use std::ffi::CString;
use std::os::raw::c_int;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc::Sender};
use std::time::Instant;

use super::ffi::{
    MPV_END_FILE_REASON_EOF, MPV_END_FILE_REASON_ERROR, MPV_ERROR_LOADING_FAILED,
    MPV_EVENT_COMMAND_REPLY, MPV_EVENT_END_FILE, MPV_EVENT_FILE_LOADED, MPV_EVENT_NONE,
    MPV_EVENT_PLAYBACK_RESTART, MPV_EVENT_PROPERTY_CHANGE, MPV_EVENT_SHUTDOWN, MPV_FORMAT_DOUBLE,
    MPV_FORMAT_FLAG, MPV_FORMAT_INT64, MPV_FORMAT_NODE, MPV_FORMAT_STRING, MpvApi, MpvEventEndFile,
    MpvEventProperty, MpvHandle, MpvNode, MpvNodeList, MpvValue, cstr_to_string, node_to_value,
};
use super::swap::parse_track_list;
use crate::platform::diag;
use mypikpak_domain::playback::{
    MediaTrack, PlaybackEvent, PlaybackEventKind, PlaybackFailure, PlaybackPhase, PlaybackState,
    SessionKey,
};

pub use crate::limits::MPV_CONTROLLER_TICK_MIN_INTERVAL;
use crate::limits::{MPV_EOF_FAILURE_MARGIN_MS, MPV_PLAY_STEP_MAX_MS, MPV_SEEK_TARGET_REACHED_MS};

fn failure_for_record(
    recorded: Option<mypikpak_core::playback::UpstreamFailureClass>,
) -> PlaybackFailure {
    if recorded == Some(mypikpak_core::playback::UpstreamFailureClass::NetworkFailed) {
        PlaybackFailure::NetworkFailed
    } else {
        PlaybackFailure::LinkExpired
    }
}

/// Maps libmpv end-file error and source locality to `PlaybackFailure` (M8-R86).
/// Local file sources always yield `MediaUnavailable`; a network load failure
/// consults the stream failure lookup for this generation's stream id and is
/// `NetworkFailed` only when the proxy recorded a network class for it, else
/// `LinkExpired` (auth class or no record; FB-12). Unplayable formats yield
/// `MediaUnavailable`, unless the proxy holds a failure: a file whose bytes never
/// came has an unknown format too (LC-76 f).
pub fn map_mpv_failure(
    mpv_error: c_int,
    is_local_file: bool,
    lookup: Option<&dyn mypikpak_core::playback::StreamFailureLookup>,
    stream_id: Option<&str>,
) -> PlaybackFailure {
    let recorded = standing_failure(is_local_file, lookup, stream_id);
    match mpv_error {
        MPV_ERROR_LOADING_FAILED | 0 if !is_local_file => failure_for_record(recorded),
        _ if recorded.is_some() => failure_for_record(recorded),
        _ => PlaybackFailure::MediaUnavailable,
    }
}

#[derive(Clone, Debug)]
pub enum MpvDecodedEvent {
    Property(String, MpvValue),
    PlaybackRestart,
    FileLoaded,
    EndFile { reason: c_int, error: c_int },
    Shutdown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Life {
    Open,
    Closing,
    Closed,
}

pub(crate) struct RawHandle(pub *mut MpvHandle);

// SAFETY: mpv client handles are thread-safe per handle; the wrapper stops and
// joins the event thread before calling `terminate_destroy` exactly once.
unsafe impl Send for RawHandle {}
// SAFETY: same as above.
unsafe impl Sync for RawHandle {}

/// Pins async command node buffers until libmpv emits `COMMAND_REPLY` (M8-R77).
pub(crate) struct ArgKeep {
    pub(crate) _strings: Vec<CString>,
    pub(crate) _nodes: Vec<MpvNode>,
    pub(crate) _list: Box<MpvNodeList>,
}

// SAFETY: only accessed under `Shared::keep` mutex; pointers inside are read by
// libmpv's worker thread until `COMMAND_REPLY`.
unsafe impl Send for ArgKeep {}
// SAFETY: same as above.
unsafe impl Sync for ArgKeep {}

pub(crate) struct Shared {
    pub(crate) waiters: Mutex<HashMap<u64, Sender<c_int>>>,
    pub(crate) restart_waiters: Mutex<Vec<Sender<()>>>,
    pub(crate) loaded_waiters: Mutex<Vec<Sender<Result<(), c_int>>>>,
    pub(crate) keep: Mutex<HashMap<u64, ArgKeep>>,
    pub(crate) next_userdata: AtomicU64,
    pub(crate) terminate_calls: AtomicU32,
    pub(crate) closing: AtomicBool,
    pub(crate) stopped: AtomicBool,
    pub(crate) in_wait_event: AtomicBool,
    /// M8-R98-A reveal hook, fired from the restart/END_FILE arms below.
    pub(crate) reveal: super::reveal::RevealSignal,
    pub(crate) instance_id: u64,
}

impl Shared {
    pub(crate) fn new() -> Self {
        Self {
            waiters: Mutex::new(HashMap::new()),
            restart_waiters: Mutex::new(Vec::new()),
            loaded_waiters: Mutex::new(Vec::new()),
            keep: Mutex::new(HashMap::new()),
            next_userdata: AtomicU64::new(100),
            terminate_calls: AtomicU32::new(0),
            closing: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            in_wait_event: AtomicBool::new(false),
            reveal: super::reveal::RevealSignal::default(),
            instance_id: diag::playback_switch_instance_id(),
        }
    }
}

pub(crate) type EventForwarder = Arc<dyn Fn(MpvDecodedEvent) + Send + Sync>;

fn decode_property_value(prop: &MpvEventProperty) -> MpvValue {
    if prop.data.is_null() {
        return MpvValue::None;
    }
    match prop.format {
        // SAFETY: `prop.data` points to `c_int` for `MPV_FORMAT_FLAG`.
        MPV_FORMAT_FLAG => MpvValue::Flag(unsafe { *(prop.data as *const c_int) } != 0),
        // SAFETY: `prop.data` points to `i64` for `MPV_FORMAT_INT64`.
        MPV_FORMAT_INT64 => MpvValue::Int(unsafe { *(prop.data as *const i64) }),
        // SAFETY: `prop.data` points to `f64` for `MPV_FORMAT_DOUBLE`.
        MPV_FORMAT_DOUBLE => MpvValue::Double(unsafe { *(prop.data as *const f64) }),
        // SAFETY: `prop.data` points to `*const c_char` for `MPV_FORMAT_STRING`.
        MPV_FORMAT_STRING => {
            MpvValue::String(unsafe { cstr_to_string(*(prop.data as *const *const c_char)) })
        }
        // SAFETY: `prop.data` points to `MpvNode` for `MPV_FORMAT_NODE`.
        MPV_FORMAT_NODE => node_to_value(unsafe { &*(prop.data as *const MpvNode) }),
        _ => MpvValue::None,
    }
}

use std::os::raw::c_char;

/// Event thread body: polls `mpv_wait_event` with a bounded timeout, routes
/// async command replies, and forwards decoded events without waiting for core.
pub(crate) fn event_loop(
    api: Arc<dyn MpvApi>,
    h: RawHandle,
    shared: Arc<Shared>,
    forward: EventForwarder,
) {
    loop {
        if shared.stopped.load(Ordering::SeqCst) {
            break;
        }
        shared.in_wait_event.store(true, Ordering::SeqCst);
        // SAFETY: `h.0` stays valid until this thread exits and is joined.
        let ev = unsafe { api.wait_event(h.0, 0.1) };
        shared.in_wait_event.store(false, Ordering::SeqCst);
        if ev.is_null() {
            break;
        }
        // SAFETY: `wait_event` returns a valid `MpvEvent` until the next call.
        let ev = unsafe { &*ev };
        match ev.event_id {
            MPV_EVENT_NONE => continue,
            MPV_EVENT_SHUTDOWN => {
                forward(MpvDecodedEvent::Shutdown);
                break;
            }
            MPV_EVENT_COMMAND_REPLY => {
                mypikpak_core::sync::lock(&shared.keep).remove(&ev.reply_userdata);
                if let Some(tx) =
                    mypikpak_core::sync::lock(&shared.waiters).remove(&ev.reply_userdata)
                {
                    let _ = tx.send(ev.error);
                }
            }
            MPV_EVENT_PLAYBACK_RESTART => {
                // VWR-B13: before draining the waiters, so the native line
                // precedes the core's `switch_started`.
                diag::playback_timeline_mark_once(diag::PlaybackTimelineOnce::FirstRestart);
                diag::playback_switch_native_mark(shared.instance_id, "first_frame");
                diag::diag_event!(diag::LogLevel::Debug, "mpv", "mpv.playback_restart", "ok");
                shared.reveal.fire(true);
                let waiters: Vec<_> = mypikpak_core::sync::lock(&shared.restart_waiters)
                    .drain(..)
                    .collect();
                for tx in waiters {
                    let _ = tx.send(());
                }
                forward(MpvDecodedEvent::PlaybackRestart);
            }
            MPV_EVENT_FILE_LOADED => {
                diag::playback_timeline_mark_once(diag::PlaybackTimelineOnce::FileLoaded);
                diag::playback_switch_native_mark(shared.instance_id, "file_loaded");
                diag::diag_event!(diag::LogLevel::Info, "mpv", "mpv.file_loaded", "ok");
                let waiters: Vec<_> = mypikpak_core::sync::lock(&shared.loaded_waiters)
                    .drain(..)
                    .collect();
                for tx in waiters {
                    let _ = tx.send(Ok(()));
                }
                forward(MpvDecodedEvent::FileLoaded);
            }
            MPV_EVENT_END_FILE if !ev.data.is_null() => {
                // SAFETY: `END_FILE` carries `MpvEventEndFile` in `ev.data`.
                let end = unsafe { &*(ev.data as *const MpvEventEndFile) };
                let level = if end.reason == MPV_END_FILE_REASON_ERROR {
                    diag::LogLevel::Warn
                } else {
                    diag::LogLevel::Info
                };
                let reason = end.reason.to_string();
                let error = end.error.to_string();
                let code = if end.reason == MPV_END_FILE_REASON_ERROR {
                    "error"
                } else {
                    "ok"
                };
                diag::log_event(
                    level,
                    "mpv",
                    &diag::DiagEvent {
                        op: "mpv.end_file",
                        code,
                        elapsed_ms: None,
                        fields: &[("reason", &reason), ("error", &error)],
                    },
                );
                if end.reason == MPV_END_FILE_REASON_ERROR {
                    let waiters: Vec<_> = mypikpak_core::sync::lock(&shared.loaded_waiters)
                        .drain(..)
                        .collect();
                    for tx in waiters {
                        let _ = tx.send(Err(end.error));
                    }
                }
                // M8-R98-A: error/EOF before any restart reveals the
                // hidden window so its error UI is visible.
                if matches!(
                    end.reason,
                    MPV_END_FILE_REASON_ERROR | MPV_END_FILE_REASON_EOF
                ) {
                    shared.reveal.fire(false);
                }
                forward(MpvDecodedEvent::EndFile {
                    reason: end.reason,
                    error: end.error,
                });
            }
            MPV_EVENT_PROPERTY_CHANGE if !ev.data.is_null() => {
                // SAFETY: `PROPERTY_CHANGE` carries `MpvEventProperty` in `ev.data`.
                let prop = unsafe { &*(ev.data as *const MpvEventProperty) };
                // SAFETY: `prop.name` is a valid C string in `MpvEventProperty`.
                let name = unsafe { cstr_to_string(prop.name) };
                let value = decode_property_value(prop);
                if name == "paused-for-cache"
                    && let MpvValue::Flag(buffering) = value
                {
                    let level = if buffering {
                        diag::LogLevel::Warn
                    } else {
                        diag::LogLevel::Info
                    };
                    let buffering_text = if buffering { "true" } else { "false" };
                    diag::diag_event!(
                        level,
                        "mpv",
                        "mpv.paused_for_cache",
                        "ok",
                        buffering = buffering_text
                    );
                }
                forward(MpvDecodedEvent::Property(name, value));
            }
            _ => {}
        }
    }
    shared.stopped.store(true, Ordering::SeqCst);
}

pub(crate) struct EventTrackState {
    not_started_phase: PlaybackPhase,
    started: bool,
    position_ms: u64,
    duration_ms: u64,
    seek_target_ms: Option<u64>,
    /// Where the user or the start last sent playback.
    asked_ms: u64,
    /// Where the playback that has gone on without a jump began.
    run_start_ms: u64,
    paused: bool,
    paused_for_cache: bool,
    seeking: bool,
    eof_reached: bool,
    terminal_failure: Option<PlaybackFailure>,
    last_tick_at: Option<Instant>,
    tracks: Vec<MediaTrack>,
    audio_track: Option<String>,
    subtitle_track: Option<String>,
    snapshot_sent: bool,
}

impl Default for EventTrackState {
    fn default() -> Self {
        Self {
            not_started_phase: PlaybackPhase::Loading,
            started: false,
            position_ms: 0,
            duration_ms: 0,
            seek_target_ms: None,
            asked_ms: 0,
            run_start_ms: 0,
            paused: false,
            paused_for_cache: false,
            seeking: false,
            eof_reached: false,
            terminal_failure: None,
            last_tick_at: None,
            tracks: Vec::new(),
            audio_track: None,
            subtitle_track: None,
            snapshot_sent: false,
        }
    }
}

impl EventTrackState {
    pub(crate) fn new(not_started_phase: PlaybackPhase) -> Self {
        Self {
            not_started_phase,
            ..Self::default()
        }
    }
    pub(crate) fn position_ms(&self) -> u64 {
        self.position_ms
    }

    pub(crate) fn set_seek_target(&mut self, position_ms: u64) {
        self.seek_target_ms = Some(position_ms);
        self.asked_ms = position_ms;
    }

    fn is_step(&self, position_ms: u64) -> bool {
        self.position_ms.abs_diff(position_ms) <= MPV_PLAY_STEP_MAX_MS
    }

    fn set_position(&mut self, position_ms: u64) {
        if !self.is_step(position_ms) {
            self.run_start_ms = position_ms;
        }
        self.position_ms = position_ms;
    }

    /// Whether `position_ms` lies in the last seconds, where a video ends normally.
    fn is_near_end(&self, position_ms: u64) -> bool {
        self.duration_ms != 0
            && self.duration_ms.saturating_sub(position_ms) <= MPV_EOF_FAILURE_MARGIN_MS
    }

    /// After a seek that found no data mpv itself goes to the end of the file. Before
    /// that it reports the target as its position, so having been there proves nothing:
    /// only playback that ran into the last seconds has reached the end.
    fn is_own_jump(&self, run_start_ms: u64) -> bool {
        self.is_near_end(run_start_ms) && !self.is_near_end(self.asked_ms)
    }

    fn failure_position_ms(&self) -> u64 {
        self.seek_target_ms.unwrap_or(self.position_ms)
    }

    fn is_buffering(&self) -> bool {
        self.paused_for_cache || self.seeking
    }

    fn current_phase(&self) -> PlaybackPhase {
        if !self.started {
            return self.not_started_phase;
        }
        if let Some(failure) = self.terminal_failure {
            return PlaybackPhase::Failed(failure);
        }
        if self.eof_reached && self.paused {
            PlaybackPhase::Ended
        } else if self.is_buffering() {
            PlaybackPhase::Buffering
        } else if self.paused {
            PlaybackPhase::Paused
        } else {
            PlaybackPhase::Playing
        }
    }

    pub(crate) fn snapshot_if_needed(&mut self, key: &SessionKey) -> Vec<PlaybackEvent> {
        if self.snapshot_sent {
            return Vec::new();
        }
        self.snapshot_sent = true;
        let phase = self.current_phase();
        let pb_state = PlaybackState {
            phase,
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
            audio_track: self.audio_track.clone(),
            subtitle_track: self.subtitle_track.clone(),
            tracks: self.tracks.clone(),
            ..PlaybackState::default()
        };
        let mut started = state_changed_event(key, phase, self.position_ms, self.duration_ms);
        started.state = Some(pb_state.clone());
        vec![
            started,
            PlaybackEvent {
                session: key.clone(),
                kind: PlaybackEventKind::TracksChanged,
                state: Some(pb_state),
                position_ms: None,
                tracks: Some(self.tracks.clone()),
                film: None,
            },
        ]
    }
}

fn standing_failure(
    is_local_file: bool,
    lookup: Option<&dyn mypikpak_core::playback::StreamFailureLookup>,
    stream_id: Option<&str>,
) -> Option<mypikpak_core::playback::UpstreamFailureClass> {
    if is_local_file {
        return None;
    }
    lookup.and_then(|lookup| stream_id.and_then(|id| lookup.last_stream_failure(id)))
}

fn eof_end_or_failure(
    state: &EventTrackState,
    is_local_file: bool,
    lookup: Option<&dyn mypikpak_core::playback::StreamFailureLookup>,
    stream_id: Option<&str>,
) -> Option<(PlaybackFailure, u64)> {
    let recorded = standing_failure(is_local_file, lookup, stream_id)?;
    let failure = failure_for_record(Some(recorded));
    // The end is where playback stands, not where the user wanted to go.
    if !state.is_near_end(state.position_ms) {
        Some((failure, state.failure_position_ms()))
    } else if state.is_own_jump(state.run_start_ms) {
        Some((failure, state.asked_ms))
    } else {
        None
    }
}

fn failure_event(
    key: &SessionKey,
    st: &mut EventTrackState,
    failure: PlaybackFailure,
    position_ms: u64,
) -> PlaybackEvent {
    st.started = true;
    st.position_ms = position_ms;
    st.seek_target_ms = None;
    st.terminal_failure = Some(failure);
    PlaybackEvent {
        session: key.clone(),
        kind: PlaybackEventKind::Failed,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Failed(failure),
            position_ms,
            duration_ms: st.duration_ms,
            ..PlaybackState::default()
        }),
        position_ms: Some(position_ms),
        tracks: None,
        film: None,
    }
}

pub(crate) fn translate_event(
    key: &SessionKey,
    state_lock: &Mutex<EventTrackState>,
    is_local_file: bool,
    lookup: Option<&dyn mypikpak_core::playback::StreamFailureLookup>,
    stream_id: Option<&str>,
    decoded: MpvDecodedEvent,
) -> Vec<PlaybackEvent> {
    let mut out = Vec::new();
    let mut st = mypikpak_core::sync::lock(state_lock);
    // LC-76 b: nothing that mpv sends after the failure may replace it (keep-open
    // pauses, a late restart, a tick of the old position). The next start is new state.
    if st.terminal_failure.is_some() && !matches!(decoded, MpvDecodedEvent::Shutdown) {
        return out;
    }
    match decoded {
        MpvDecodedEvent::Property(name, value) => match name.as_str() {
            "time-pos" => {
                if let MpvValue::Double(secs) = value
                    && secs.is_finite()
                {
                    let position_ms = (secs.max(0.0) * 1000.0).round() as u64;
                    if !st.is_step(position_ms)
                        && st.is_own_jump(position_ms)
                        && standing_failure(is_local_file, lookup, stream_id).is_some()
                    {
                        return out;
                    }
                    st.set_position(position_ms);
                    if let Some(target) = st.seek_target_ms
                        && st.position_ms.abs_diff(target) <= MPV_SEEK_TARGET_REACHED_MS
                    {
                        st.seek_target_ms = None;
                    }
                    let now = crate::platform::clock::monotonic_now();
                    let due = st.last_tick_at.is_none_or(|prev| {
                        now.duration_since(prev) >= MPV_CONTROLLER_TICK_MIN_INTERVAL
                    });
                    if due {
                        st.last_tick_at = Some(now);
                        out.push(PlaybackEvent {
                            session: key.clone(),
                            kind: PlaybackEventKind::PositionTick,
                            state: None,
                            position_ms: Some(st.position_ms),
                            tracks: None,
                            film: None,
                        });
                    }
                }
            }
            "duration" => {
                if let MpvValue::Double(secs) = value
                    && secs.is_finite()
                {
                    st.duration_ms = (secs.max(0.0) * 1000.0).round() as u64;
                }
            }
            "pause" => {
                if let MpvValue::Flag(paused) = value {
                    st.paused = paused;
                    if st.started {
                        let phase = if st.eof_reached && paused {
                            PlaybackPhase::Ended
                        } else if paused {
                            PlaybackPhase::Paused
                        } else {
                            st.eof_reached = false;
                            PlaybackPhase::Playing
                        };
                        out.push(state_changed_event(
                            key,
                            phase,
                            st.position_ms,
                            st.duration_ms,
                        ));
                    }
                }
            }
            "paused-for-cache" | "seeking" => {
                if let MpvValue::Flag(flag) = value {
                    let was_buffering = st.is_buffering();
                    if name == "paused-for-cache" {
                        st.paused_for_cache = flag;
                    } else {
                        st.seeking = flag;
                    }
                    let now_buffering = st.is_buffering();
                    if st.started && was_buffering != now_buffering {
                        if now_buffering {
                            out.push(PlaybackEvent {
                                session: key.clone(),
                                kind: PlaybackEventKind::Buffering,
                                state: None,
                                position_ms: Some(st.position_ms),
                                tracks: None,
                                film: None,
                            });
                        } else {
                            let phase = if st.eof_reached && st.paused {
                                PlaybackPhase::Ended
                            } else if st.paused {
                                PlaybackPhase::Paused
                            } else {
                                PlaybackPhase::Playing
                            };
                            out.push(state_changed_event(
                                key,
                                phase,
                                st.position_ms,
                                st.duration_ms,
                            ));
                        }
                    }
                }
            }
            "eof-reached" => {
                if let MpvValue::Flag(true) = value {
                    if let Some((failure, position_ms)) =
                        eof_end_or_failure(&st, is_local_file, lookup, stream_id)
                    {
                        out.push(failure_event(key, &mut st, failure, position_ms));
                    } else {
                        st.eof_reached = true;
                        out.push(state_changed_event(
                            key,
                            PlaybackPhase::Ended,
                            st.position_ms,
                            st.duration_ms,
                        ));
                    }
                } else if let MpvValue::Flag(false) = value {
                    st.eof_reached = false;
                }
            }
            "track-list" => {
                let (tracks, audio_track, subtitle_track) = parse_track_list(&value);
                st.tracks = tracks.clone();
                st.audio_track = audio_track.clone();
                st.subtitle_track = subtitle_track.clone();
                let pb_state = PlaybackState {
                    phase: st.current_phase(),
                    position_ms: st.position_ms,
                    duration_ms: st.duration_ms,
                    audio_track,
                    subtitle_track,
                    tracks: tracks.clone(),
                    ..PlaybackState::default()
                };
                out.push(PlaybackEvent {
                    session: key.clone(),
                    kind: PlaybackEventKind::TracksChanged,
                    state: Some(pb_state),
                    position_ms: None,
                    tracks: Some(tracks),
                    film: None,
                });
            }
            _ => {}
        },
        MpvDecodedEvent::EndFile { reason, error } => {
            st.started = true;
            if reason == MPV_END_FILE_REASON_EOF {
                if let Some((failure, position_ms)) =
                    eof_end_or_failure(&st, is_local_file, lookup, stream_id)
                {
                    out.push(failure_event(key, &mut st, failure, position_ms));
                } else {
                    st.eof_reached = true;
                    out.push(state_changed_event(
                        key,
                        PlaybackPhase::Ended,
                        st.position_ms,
                        st.duration_ms,
                    ));
                }
            } else if reason == MPV_END_FILE_REASON_ERROR {
                let failure = map_mpv_failure(error, is_local_file, lookup, stream_id);
                let position_ms = st.failure_position_ms();
                out.push(failure_event(key, &mut st, failure, position_ms));
            }
        }
        MpvDecodedEvent::Shutdown => {
            out.push(PlaybackEvent {
                session: key.clone(),
                kind: PlaybackEventKind::Closed,
                state: None,
                position_ms: None,
                tracks: None,
                film: None,
            });
        }
        MpvDecodedEvent::PlaybackRestart => {
            st.started = true;
            st.seeking = false;
            st.last_tick_at = None;
            out.push(state_changed_event(
                key,
                st.current_phase(),
                st.position_ms,
                st.duration_ms,
            ));
        }
        MpvDecodedEvent::FileLoaded => {}
    }
    out
}

pub(crate) fn state_changed_event(
    key: &SessionKey,
    phase: PlaybackPhase,
    position_ms: u64,
    duration_ms: u64,
) -> PlaybackEvent {
    PlaybackEvent {
        session: key.clone(),
        kind: PlaybackEventKind::StateChanged,
        state: Some(PlaybackState {
            phase,
            position_ms,
            duration_ms,
            ..PlaybackState::default()
        }),
        position_ms: Some(position_ms),
        tracks: None,
        film: None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::platform::mpv::ffi::{
        MPV_ERROR_NOTHING_TO_PLAY, MPV_ERROR_UNKNOWN_FORMAT, MPV_ERROR_UNSUPPORTED,
    };
    use mypikpak_core::playback::{StreamFailureLookup, UpstreamFailureClass};
    use mypikpak_domain::playback::{PlaybackId, WindowLabel};

    struct FixedLookup(Option<UpstreamFailureClass>);

    impl StreamFailureLookup for FixedLookup {
        fn record_stream_failure(&self, _stream_id: &str, _class: UpstreamFailureClass) {}

        fn last_stream_failure(&self, _stream_id: &str) -> Option<UpstreamFailureClass> {
            self.0
        }
    }

    fn key() -> SessionKey {
        SessionKey {
            playback_id: PlaybackId("playback".into()),
            window_label: WindowLabel("viewer".into()),
            generation: 1,
        }
    }

    fn phase(events: Vec<PlaybackEvent>) -> PlaybackPhase {
        events
            .into_iter()
            .find_map(|event| event.state.map(|state| state.phase))
            .expect("state event")
    }

    fn state_at(position_ms: u64, duration_ms: u64) -> Mutex<EventTrackState> {
        Mutex::new(EventTrackState {
            started: true,
            position_ms,
            duration_ms,
            ..EventTrackState::default()
        })
    }

    fn translate(
        state: &Mutex<EventTrackState>,
        lookup: Option<&FixedLookup>,
        is_local_file: bool,
        decoded: MpvDecodedEvent,
    ) -> Vec<PlaybackEvent> {
        translate_event(
            &key(),
            state,
            is_local_file,
            lookup.map(|lookup| lookup as &dyn StreamFailureLookup),
            Some("stream-1"),
            decoded,
        )
    }

    fn assert_single_phase(events: &[PlaybackEvent], expected: PlaybackPhase) {
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].state.as_ref().expect("state").phase, expected);
        assert_eq!(
            events[0].kind,
            if matches!(expected, PlaybackPhase::Failed(_)) {
                PlaybackEventKind::Failed
            } else {
                PlaybackEventKind::StateChanged
            }
        );
    }

    fn eof_property() -> MpvDecodedEvent {
        MpvDecodedEvent::Property("eof-reached".into(), MpvValue::Flag(true))
    }

    fn end_file_eof() -> MpvDecodedEvent {
        MpvDecodedEvent::EndFile {
            reason: MPV_END_FILE_REASON_EOF,
            error: 0,
        }
    }

    #[test]
    fn pause_property_before_restart_emits_no_playing() {
        let state = Mutex::new(EventTrackState::default());
        let events = translate_event(
            &key(),
            &state,
            false,
            None,
            None,
            MpvDecodedEvent::Property("pause".into(), MpvValue::Flag(false)),
        );
        assert!(events.is_empty());
    }

    #[test]
    fn first_playback_restart_emits_playing() {
        let state = Mutex::new(EventTrackState::default());
        let events = translate_event(
            &key(),
            &state,
            false,
            None,
            None,
            MpvDecodedEvent::PlaybackRestart,
        );
        assert_eq!(phase(events), PlaybackPhase::Playing);
    }

    #[test]
    fn paused_start_reports_paused_after_restart() {
        let state = Mutex::new(EventTrackState::default());
        let _ = translate_event(
            &key(),
            &state,
            false,
            None,
            None,
            MpvDecodedEvent::Property("pause".into(), MpvValue::Flag(true)),
        );
        let events = translate_event(
            &key(),
            &state,
            false,
            None,
            None,
            MpvDecodedEvent::PlaybackRestart,
        );
        assert_eq!(phase(events), PlaybackPhase::Paused);
    }

    #[test]
    fn snapshot_before_restart_reports_not_started_phase() {
        let key = key();
        let mut first = EventTrackState::new(PlaybackPhase::Loading);
        assert_eq!(
            phase(first.snapshot_if_needed(&key)),
            PlaybackPhase::Loading
        );

        let mut candidate = EventTrackState::new(PlaybackPhase::Buffering);
        assert_eq!(
            phase(candidate.snapshot_if_needed(&key)),
            PlaybackPhase::Buffering
        );
    }

    #[test]
    fn error_end_file_before_restart_still_fails() {
        let state = Mutex::new(EventTrackState::default());
        let events = translate_event(
            &key(),
            &state,
            false,
            None,
            None,
            MpvDecodedEvent::EndFile {
                reason: MPV_END_FILE_REASON_ERROR,
                error: MPV_ERROR_LOADING_FAILED,
            },
        );
        assert_eq!(
            phase(events),
            PlaybackPhase::Failed(PlaybackFailure::LinkExpired)
        );
    }

    #[test]
    fn seeking_and_cache_stall_emit_buffering_and_restore_phase() {
        let key = key();
        let state = Mutex::new(EventTrackState::default());
        let _ = translate_event(
            &key,
            &state,
            false,
            None,
            None,
            MpvDecodedEvent::PlaybackRestart,
        );

        let seeking_on = translate_event(
            &key,
            &state,
            false,
            None,
            None,
            MpvDecodedEvent::Property("seeking".into(), MpvValue::Flag(true)),
        );
        assert_eq!(seeking_on.len(), 1);
        assert_eq!(seeking_on[0].kind, PlaybackEventKind::Buffering);

        // A track-list refresh while buffering keeps Buffering phase.
        let tracks_mid = translate_event(
            &key,
            &state,
            false,
            None,
            None,
            MpvDecodedEvent::Property("track-list".into(), MpvValue::Array(Vec::new())),
        );
        assert_eq!(
            tracks_mid[0].state.as_ref().unwrap().phase,
            PlaybackPhase::Buffering
        );

        let restarted = translate_event(
            &key,
            &state,
            false,
            None,
            None,
            MpvDecodedEvent::PlaybackRestart,
        );
        assert_eq!(phase(restarted), PlaybackPhase::Playing);
    }

    #[test]
    fn lc76_a_eof_property_uses_standing_failure_class() {
        let network = FixedLookup(Some(UpstreamFailureClass::NetworkFailed));
        let state = state_at(10_000, 60_000);
        let events = translate(&state, Some(&network), false, eof_property());
        assert_single_phase(
            &events,
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
        );

        let auth = FixedLookup(Some(UpstreamFailureClass::AuthExpired));
        let state = state_at(10_000, 60_000);
        let events = translate(&state, Some(&auth), false, eof_property());
        assert_single_phase(&events, PlaybackPhase::Failed(PlaybackFailure::LinkExpired));

        let no_record = FixedLookup(None);
        let state = state_at(10_000, 60_000);
        let events = translate(&state, Some(&no_record), false, eof_property());
        assert_single_phase(&events, PlaybackPhase::Ended);
    }

    #[test]
    fn lc76_a_eof_property_respects_margin_unknown_duration_and_local_files() {
        let network = FixedLookup(Some(UpstreamFailureClass::NetworkFailed));
        let state = state_at(10_000, 60_000);
        let events = translate(&state, Some(&network), false, eof_property());
        assert_single_phase(
            &events,
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
        );

        let state = state_at(55_000, 60_000);
        let events = translate(&state, Some(&network), false, eof_property());
        assert_single_phase(&events, PlaybackPhase::Ended);

        let state = state_at(56_000, 60_000);
        let events = translate(&state, Some(&network), false, eof_property());
        assert_single_phase(&events, PlaybackPhase::Ended);

        let state = state_at(10_000, 0);
        let events = translate(&state, Some(&network), false, eof_property());
        assert_single_phase(
            &events,
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
        );

        let state = state_at(10_000, 60_000);
        let events = translate(&state, Some(&network), true, eof_property());
        assert_single_phase(&events, PlaybackPhase::Ended);
    }

    #[test]
    fn lc76_a_end_file_eof_uses_standing_failure_class() {
        let network = FixedLookup(Some(UpstreamFailureClass::NetworkFailed));
        let state = state_at(10_000, 60_000);
        let events = translate(&state, Some(&network), false, end_file_eof());
        assert_single_phase(
            &events,
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
        );

        let auth = FixedLookup(Some(UpstreamFailureClass::AuthExpired));
        let state = state_at(10_000, 60_000);
        let events = translate(&state, Some(&auth), false, end_file_eof());
        assert_single_phase(&events, PlaybackPhase::Failed(PlaybackFailure::LinkExpired));

        let no_record = FixedLookup(None);
        let state = state_at(10_000, 60_000);
        let events = translate(&state, Some(&no_record), false, end_file_eof());
        assert_single_phase(&events, PlaybackPhase::Ended);
    }

    #[test]
    fn lc76_a_end_file_eof_respects_margin_unknown_duration_and_local_files() {
        let network = FixedLookup(Some(UpstreamFailureClass::NetworkFailed));
        let state = state_at(10_000, 60_000);
        let events = translate(&state, Some(&network), false, end_file_eof());
        assert_single_phase(
            &events,
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
        );

        let state = state_at(55_000, 60_000);
        let events = translate(&state, Some(&network), false, end_file_eof());
        assert_single_phase(&events, PlaybackPhase::Ended);

        let state = state_at(10_000, 0);
        let events = translate(&state, Some(&network), false, end_file_eof());
        assert_single_phase(
            &events,
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
        );

        let state = state_at(10_000, 60_000);
        let events = translate(&state, Some(&network), true, end_file_eof());
        assert_single_phase(&events, PlaybackPhase::Ended);
    }

    #[test]
    fn lc76_b_failed_eof_suppresses_late_keep_open_properties() {
        let network = FixedLookup(Some(UpstreamFailureClass::NetworkFailed));
        for first in [eof_property(), end_file_eof()] {
            let state = state_at(10_000, 60_000);
            let events = translate(&state, Some(&network), false, first);
            assert_single_phase(
                &events,
                PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
            );

            for name in ["pause", "seeking", "paused-for-cache", "eof-reached"] {
                let events = translate(
                    &state,
                    Some(&network),
                    false,
                    MpvDecodedEvent::Property(name.into(), MpvValue::Flag(true)),
                );
                assert!(events.is_empty(), "{name}: {events:?}");
            }
            for late in [
                MpvDecodedEvent::PlaybackRestart,
                MpvDecodedEvent::Property("time-pos".into(), MpvValue::Double(3.0)),
                end_file_eof(),
            ] {
                let events = translate(&state, Some(&network), false, late.clone());
                assert!(events.is_empty(), "{late:?}: {events:?}");
            }
        }
    }

    #[test]
    fn lc76_a_a_seek_to_the_last_seconds_without_network_is_not_the_end() {
        let network = FixedLookup(Some(UpstreamFailureClass::NetworkFailed));
        let state = state_at(48_000, 720_000);
        mypikpak_core::sync::lock(&state).set_seek_target(719_000);
        let events = translate(&state, Some(&network), false, eof_property());
        assert_single_phase(
            &events,
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
        );
        assert_eq!(events[0].position_ms, Some(719_000));
    }

    fn tick_at(seconds: f64) -> MpvDecodedEvent {
        MpvDecodedEvent::Property("time-pos".into(), MpvValue::Double(seconds))
    }

    /// The events of the live check on 2026-12-27: during the seek mpv reports the
    /// target as its position, then it goes to the end by itself.
    #[test]
    fn lc76_a_mpv_going_to_the_end_after_a_seek_without_data_is_not_the_end() {
        let network = FixedLookup(Some(UpstreamFailureClass::NetworkFailed));
        // The failure is on record before the jump, or only after it.
        for before in [Some(&network), None] {
            let state = state_at(254_000, 730_616);
            mypikpak_core::sync::lock(&state).set_seek_target(621_000);
            let _ = translate(&state, before, false, tick_at(621.0));
            let _ = translate(&state, before, false, MpvDecodedEvent::PlaybackRestart);
            for seconds in [730.2, 730.6] {
                let events = translate(&state, before, false, tick_at(seconds));
                assert!(before.is_none() || events.is_empty(), "{events:?}");
            }
            let events = translate(&state, Some(&network), false, eof_property());
            assert_single_phase(
                &events,
                PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
            );
            assert_eq!(events[0].position_ms, Some(621_000));
        }
    }

    #[test]
    fn lc76_a_playback_that_runs_into_the_last_seconds_ends() {
        let network = FixedLookup(Some(UpstreamFailureClass::NetworkFailed));
        // From a seek before the last seconds, and from one into them.
        for target in [720_000, 728_000] {
            let state = state_at(1_000, 730_616);
            mypikpak_core::sync::lock(&state).set_seek_target(target);
            for ms in (target..730_616).step_by(500) {
                let _ = translate(&state, Some(&network), false, tick_at(ms as f64 / 1_000.0));
            }
            let events = translate(&state, Some(&network), false, eof_property());
            assert_single_phase(&events, PlaybackPhase::Ended);
        }
        // A video of three seconds has nothing but last seconds.
        let state = state_at(0, 3_000);
        let _ = translate(&state, Some(&network), false, tick_at(2.9));
        let events = translate(&state, Some(&network), false, eof_property());
        assert_single_phase(&events, PlaybackPhase::Ended);
    }

    #[test]
    fn lc76_f_an_unknown_format_without_data_is_the_failure_of_the_stream() {
        let network = FixedLookup(Some(UpstreamFailureClass::NetworkFailed));
        let auth = FixedLookup(Some(UpstreamFailureClass::AuthExpired));
        for error in [
            MPV_ERROR_UNKNOWN_FORMAT,
            MPV_ERROR_NOTHING_TO_PLAY,
            MPV_ERROR_UNSUPPORTED,
        ] {
            let of = |lookup: Option<&FixedLookup>, local| {
                let lookup = lookup.map(|lookup| lookup as &dyn StreamFailureLookup);
                map_mpv_failure(error, local, lookup, Some("stream-1"))
            };
            assert_eq!(of(Some(&network), false), PlaybackFailure::NetworkFailed);
            assert_eq!(of(Some(&auth), false), PlaybackFailure::LinkExpired);
            assert_eq!(of(None, false), PlaybackFailure::MediaUnavailable);
            assert_eq!(of(Some(&network), true), PlaybackFailure::MediaUnavailable);
        }
    }

    #[test]
    fn lc76_c_seek_target_is_failure_position_until_reached() {
        let network = FixedLookup(Some(UpstreamFailureClass::NetworkFailed));
        let state = Mutex::new({
            let mut state = EventTrackState {
                started: true,
                duration_ms: 720_000,
                ..EventTrackState::default()
            };
            state.set_seek_target(621_000);
            state
        });
        let _ = translate(
            &state,
            Some(&network),
            false,
            MpvDecodedEvent::Property("time-pos".into(), MpvValue::Double(48.0)),
        );
        let events = translate(&state, Some(&network), false, eof_property());
        assert_single_phase(
            &events,
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
        );
        assert_eq!(events[0].position_ms, Some(621_000));
        assert_eq!(
            events[0].state.as_ref().expect("state").position_ms,
            621_000
        );

        let state = Mutex::new({
            let mut state = EventTrackState::new(PlaybackPhase::Loading);
            assert_eq!(state.seek_target_ms, None);
            state.started = true;
            state.duration_ms = 720_000;
            state.set_seek_target(621_000);
            state
        });
        for secs in [620.0, 700.0] {
            let _ = translate(
                &state,
                Some(&network),
                false,
                MpvDecodedEvent::Property("time-pos".into(), MpvValue::Double(secs)),
            );
        }
        let events = translate(&state, Some(&network), false, eof_property());
        assert_single_phase(
            &events,
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
        );
        assert_eq!(events[0].position_ms, Some(700_000));
        assert_eq!(
            events[0].state.as_ref().expect("state").position_ms,
            700_000
        );
    }
}
