//! Candidate player construction and atomic handoff helpers (M8-R88, M8-R89).

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mypikpak_core::playback::{MediaStart, PinFuture, SubtitleStart};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{
    MediaTrack, PlaybackEvent, PlaybackEventKind, PlaybackPhase, SessionKey, StreamGrant, TrackKind,
};
use tokio::sync::mpsc;

/// Test seam for the M8-R90 10-minute pause timer.
pub trait PauseClock: Send + Sync {
    fn sleep(&self, dur: Duration) -> PinFuture<'_, ()>;
}

pub(crate) struct SystemPauseClock;

impl PauseClock for SystemPauseClock {
    fn sleep(&self, dur: Duration) -> PinFuture<'_, ()> {
        Box::pin(mypikpak_core::retry::sleep_for(dur))
    }
}

pub(crate) type LiveSlot = (Arc<Player>, Arc<AtomicBool>, Arc<Mutex<EventTrackState>>);
pub(crate) type PendingStart = (SessionKey, MediaStart, ResolvedGrant);

pub(crate) type PauseObserver = Arc<dyn Fn(&SessionKey, bool) + Send + Sync>;

pub(crate) struct SessionSlot {
    pub player: Option<Arc<Player>>,
    pub forward_enabled: Arc<AtomicBool>,
    pub track_state: Arc<Mutex<EventTrackState>>,
    pub pending: Option<PendingStart>,
    /// FB-12: loopback proxy stream id bound to this playback generation.
    pub stream_id: Option<String>,
    pub temp_subtitles: HashMap<String, PathBuf>,
    pub retired_subtitles: Vec<PathBuf>,
    pub released: bool,
    pub timer_handle: Option<TimerHandle>,
    pub silence_active: bool,
    pub silence_lock: Arc<Mutex<()>>,
}

impl SessionSlot {
    pub(crate) fn insert_temp_subtitle(&mut self, grant_id: String, path: PathBuf) {
        if let Some(old) = self.temp_subtitles.insert(grant_id, path) {
            self.retired_subtitles.push(old);
        }
    }

    pub(crate) fn merge_temp_subtitles(&mut self, subs: &mut HashMap<String, PathBuf>) {
        for (grant, path) in subs.drain() {
            self.insert_temp_subtitle(grant, path);
        }
    }
}

pub(crate) fn set_audio_silence(player: &Player, enabled: bool) {
    let _ = player.set_property_string("audio-stream-silence", if enabled { "yes" } else { "no" });
    let _ = player.command(&["ao-reload"]);
}

use super::controller::TimerHandle;
use super::events::{EventForwarder, EventTrackState, translate_event};

/// M8-R98-A window-reveal notification: (window label, got first frame).
/// Registered by the wiring layer on the controller, installed on every
/// player before its `loadfile` is sent.
pub type LabelRevealNotify = Arc<dyn Fn(&str, bool) + Send + Sync>;
use super::ffi::{MpvApi, MpvValue};
use super::player::{MpvError, Player, fixed_options};
use super::subtitle_fs::{cleanup_temp_files, write_private_subtitle_file};

#[derive(Clone, PartialEq, Eq)]
pub struct SecretText(String);

impl SecretText {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretText([REDACTED])")
    }
}

/// FB-12: a resolved grant URL plus the loopback proxy stream id when the URL
/// is proxied (the mpv controller keeps it per playback generation).
#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedGrant {
    pub url: SecretText,
    pub stream_id: Option<String>,
}

impl ResolvedGrant {
    pub fn new(url: SecretText, stream_id: Option<String>) -> Self {
        Self { url, stream_id }
    }

    pub fn direct(url: SecretText) -> Self {
        Self {
            url,
            stream_id: None,
        }
    }
}

impl fmt::Debug for ResolvedGrant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedGrant")
            .field("url", &self.url)
            .field("stream_id", &self.stream_id)
            .finish()
    }
}

/// Desktop-side grant resolver port (M8-R81).
pub trait GrantResolver: Send + Sync {
    fn resolve(&self, account: &str, grant: &StreamGrant) -> Result<SecretText, DomainError>;

    /// FB-12: resolves the grant and returns the loopback proxy stream id when
    /// the URL is proxied; direct resolvers keep the default (no stream id).
    fn resolve_stream(
        &self,
        account: &str,
        grant: &StreamGrant,
    ) -> Result<ResolvedGrant, DomainError> {
        Ok(ResolvedGrant::direct(self.resolve(account, grant)?))
    }

    /// FB-12: proxy failure lookup used to classify mpv loading failures for
    /// the grant's stream id.
    fn failure_lookup(&self) -> Option<Arc<dyn mypikpak_core::playback::StreamFailureLookup>> {
        None
    }
}

pub type WidLookup = Arc<dyn Fn(&str) -> Option<u64> + Send + Sync>;

pub(crate) fn redact_init_detail(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    for token in msg.split_whitespace() {
        if !out.is_empty() {
            out.push('_');
        }
        if token.contains("://") {
            out.push_str("[REDACTED]");
        } else {
            for ch in token.chars() {
                if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':' | '(' | ')') {
                    out.push(ch);
                } else {
                    out.push('_');
                }
            }
        }
    }
    if out.is_empty() {
        "unknown".to_owned()
    } else {
        out
    }
}

pub(crate) fn map_cmd_err(err: MpvError) -> DomainError {
    match err {
        MpvError::Closed => DomainError::StaleSession,
        MpvError::Init(ref msg) => {
            let detail = redact_init_detail(msg);
            crate::platform::diag::record_detail("playback_open", "player_init_failed", &detail);
            DomainError::UnsupportedCapability
        }
        MpvError::Timeout(_) => DomainError::NetworkFailed,
        MpvError::InvalidInput(_) => DomainError::InvalidInput,
        MpvError::Api(_) => DomainError::DriveNotFound,
    }
}

pub(crate) fn apply_start_properties(
    player: &Player,
    start: &MediaStart,
    resolved_url: &SecretText,
    force_muted_paused: bool,
    temp_subs: &mut HashMap<String, PathBuf>,
) -> Result<(), DomainError> {
    if start.position_ms > 0 {
        let start_arg = format!("+{:.3}", start.position_ms as f64 / 1000.0);
        player
            .set_property_string("start", &start_arg)
            .map_err(map_cmd_err)?;
    }
    let speed = format!("{:.2}", start.rate.millis() as f64 / 1000.0);
    player
        .set_property_string("speed", &speed)
        .map_err(map_cmd_err)?;
    player
        .set_property_string("volume", &start.volume.min(100).to_string())
        .map_err(map_cmd_err)?;
    let mute_val = if force_muted_paused || start.muted {
        "yes"
    } else {
        "no"
    };
    let pause_val = if force_muted_paused || start.paused {
        "yes"
    } else {
        "no"
    };
    player
        .set_property_string("mute", mute_val)
        .map_err(map_cmd_err)?;
    player
        .set_property_string("pause", pause_val)
        .map_err(map_cmd_err)?;
    if let Some(ref aid) = start.audio_track {
        let _ = player.set_property_string("aid", aid);
    }
    if let Some(SubtitleStart::Embedded(ref sid)) = start.subtitle {
        let _ = player.set_property_string("sid", sid);
    }
    crate::platform::diag::playback_timeline_mark("loadfile_sent");
    // VWR-B13: instance-attributed mark for the open switch attempt (no-op
    // when this player is not the one bound to an attempt).
    crate::platform::diag::playback_switch_native_mark(player.instance_id(), "loadfile_sent");
    // The native video child must stay opaque black when mpv has no frame
    // (idle / after EndFile error), so the workspace cannot show through.
    let _ = player.set_property_string("background-color", "#000000");
    let host = redacted_stream_host(resolved_url.expose());
    let start_ms = start.position_ms.to_string();
    crate::platform::diag::log_event(
        crate::platform::diag::LogLevel::Info,
        "mpv",
        &crate::platform::diag::DiagEvent {
            op: "mpv.loadfile",
            code: "ok",
            elapsed_ms: None,
            fields: &[
                ("host", &host),
                ("start_ms", &start_ms),
                ("paused", pause_val),
            ],
        },
    );
    player
        .command(&["loadfile", resolved_url.expose()])
        .map_err(map_cmd_err)?;
    if let Some(SubtitleStart::Local(ref src)) = start.subtitle {
        attach_start_subtitle(
            &src.grant_id,
            temp_subs,
            || write_private_subtitle_file(src),
            |path| {
                let path_str = path.to_string_lossy().into_owned();
                player.command_async(&["sub-add", &path_str, "select"], MPV_COMMAND_TIMEOUT)
            },
        );
    }
    Ok(())
}

/// Attaches a start subtitle without ever failing playback start or swap.
pub(crate) fn attach_start_subtitle(
    grant_id: &str,
    temp_subs: &mut HashMap<String, PathBuf>,
    write: impl FnOnce() -> Result<PathBuf, DomainError>,
    add: impl FnOnce(&Path) -> Result<(), MpvError>,
) {
    let path = match write() {
        Ok(path) => path,
        Err(_) => {
            crate::platform::subtitle_ai::log_step("mpv.sub_add", "write_failed", None, None, None);
            return;
        }
    };
    if add(&path).is_err() {
        let _ = std::fs::remove_file(&path);
        crate::platform::subtitle_ai::log_step("mpv.sub_add", "add_failed", None, None, None);
        return;
    }
    temp_subs.insert(grant_id.to_owned(), path);
}

pub(crate) fn enable_forwarding_with_snapshot(
    sink: &mpsc::UnboundedSender<PlaybackEvent>,
    key: &SessionKey,
    fwd: &AtomicBool,
    ts: &Mutex<EventTrackState>,
) {
    let mut st = mypikpak_core::sync::lock(ts);
    fwd.store(true, Ordering::SeqCst);
    for ev in st.snapshot_if_needed(key) {
        let _ = sink.send(ev);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn handoff_older_sync(
    older: Vec<(Arc<Player>, Arc<AtomicBool>)>,
    sink: &mpsc::UnboundedSender<PlaybackEvent>,
    key: &SessionKey,
    new_player: &Player,
    new_fwd: &AtomicBool,
    new_ts: &Mutex<EventTrackState>,
    muted: bool,
    paused: bool,
) {
    for (old_p, old_fwd) in older {
        old_fwd.store(false, Ordering::SeqCst);
        let _ = old_p.set_property_string("mute", "yes");
        let _ = old_p.set_property_string("pause", "yes");
    }
    enable_forwarding_with_snapshot(sink, key, new_fwd, new_ts);
    if !muted {
        let _ = new_player.set_property_string("mute", "no");
    }
    if !paused {
        let _ = new_player.set_property_string("pause", "no");
    }
}

use crate::limits::MPV_SWITCH_SEEK_SKIP_DRIFT_MS;
pub(crate) use crate::limits::{
    MPV_COMMAND_TIMEOUT, MPV_PAUSE_SILENCE_TIMEOUT, MPV_SWITCH_READY_TIMEOUT,
    MPV_SWITCH_SEEK_TIMEOUT,
};

pub(crate) type BuiltPlayer = (
    Arc<Player>,
    Arc<AtomicBool>,
    Arc<Mutex<EventTrackState>>,
    HashMap<String, PathBuf>,
    std::sync::mpsc::Receiver<Result<(), std::os::raw::c_int>>,
);

pub(crate) fn is_local_url(url: &SecretText) -> bool {
    let raw = url.expose();
    !(raw.starts_with("http://") || raw.starts_with("https://"))
}

fn is_loopback_http_url(url: &str) -> bool {
    url.starts_with("http://127.0.0.1:")
}

/// Extracts only `scheme://host` for diagnostics; never logs path, query, or credentials.
fn redacted_stream_host(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return "local".to_owned();
    };
    let scheme = &url[..scheme_end];
    let after = &url[scheme_end + 3..];
    let host_port = after.split('/').next().unwrap_or("");
    let host = host_port.rsplit('@').next().unwrap_or(host_port);
    format!("{scheme}://{host}")
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn make_forwarder(
    sink: mpsc::UnboundedSender<PlaybackEvent>,
    key: SessionKey,
    forward_enabled: Arc<AtomicBool>,
    track_state: Arc<Mutex<EventTrackState>>,
    is_local_file: bool,
    stream_id: Option<String>,
    failure_lookup: Option<Arc<dyn mypikpak_core::playback::StreamFailureLookup>>,
    on_pause: Option<PauseObserver>,
) -> EventForwarder {
    Arc::new(move |decoded| {
        let events = translate_event(
            &key,
            &track_state,
            is_local_file,
            failure_lookup.as_deref(),
            stream_id.as_deref(),
            decoded,
        );
        if !forward_enabled.load(Ordering::SeqCst) {
            return;
        }
        for ev in events {
            if !forward_enabled.load(Ordering::SeqCst) {
                return;
            }
            if let Some(ref obs) = on_pause
                && ev.kind == PlaybackEventKind::StateChanged
                && let Some(ref st) = ev.state
            {
                let paused = matches!(st.phase, PlaybackPhase::Paused | PlaybackPhase::Ended);
                obs(&key, paused);
            }
            let _ = sink.send(ev);
        }
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_player_sync(
    api: Arc<dyn MpvApi>,
    allow_file_in_debug: bool,
    ao_null: bool,
    sink: mpsc::UnboundedSender<PlaybackEvent>,
    key: &SessionKey,
    wid: u64,
    start: &MediaStart,
    resolved_url: &SecretText,
    stream_id: Option<String>,
    failure_lookup: Option<Arc<dyn mypikpak_core::playback::StreamFailureLookup>>,
    force_muted_paused: bool,
    initial_forward: bool,
    not_started_phase: PlaybackPhase,
    on_pause: Option<PauseObserver>,
    reveal: Option<LabelRevealNotify>,
    proxy_option: &str,
) -> Result<BuiltPlayer, DomainError> {
    let mut options = fixed_options(allow_file_in_debug);
    // Never route the local 127.0.0.1 stream proxy URL through an external HTTP proxy.
    if is_loopback_http_url(resolved_url.expose()) {
        options.push(("http-proxy", ""));
    } else {
        options.push(("http-proxy", proxy_option));
    }
    if ao_null {
        options.push(("ao", "null"));
    }
    let forward_enabled = Arc::new(AtomicBool::new(initial_forward));
    let mut events = EventTrackState::new(not_started_phase);
    if start.position_ms > 0 {
        // LC-76 c: a start inside the video is a seek as well (resume, reconnect).
        events.set_seek_target(start.position_ms);
    }
    let track_state = Arc::new(Mutex::new(events));
    let forwarder = make_forwarder(
        sink,
        key.clone(),
        forward_enabled.clone(),
        track_state.clone(),
        is_local_url(resolved_url),
        stream_id,
        failure_lookup,
        on_pause,
    );
    let player = Arc::new(Player::new(api, &options, wid, forwarder).map_err(map_cmd_err)?);
    // VWR-B13: bind this instance to the window's open switch attempt before
    // `loadfile`; without an open attempt for the window this is a no-op.
    crate::platform::diag::playback_switch_bind(&key.window_label.0, player.instance_id());
    if let Some(notify) = reveal {
        let label = key.window_label.0.clone();
        player.set_reveal_hook(Arc::new(move |ok| notify(&label, ok)));
    }
    let loaded_rx = player.register_loaded_waiter().map_err(map_cmd_err)?;
    let mut temp_subs = HashMap::new();
    if let Err(err) = apply_start_properties(
        &player,
        start,
        resolved_url,
        force_muted_paused,
        &mut temp_subs,
    ) {
        let _ = player.close();
        cleanup_temp_files(&mut temp_subs);
        return Err(err);
    }
    Ok((player, forward_enabled, track_state, temp_subs, loaded_rx))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn start_and_wait_sync(
    api: Arc<dyn MpvApi>,
    allow_file_in_debug: bool,
    ao_null: bool,
    sink: mpsc::UnboundedSender<PlaybackEvent>,
    key: &SessionKey,
    wid: u64,
    start: &MediaStart,
    resolved_url: &SecretText,
    stream_id: Option<String>,
    failure_lookup: Option<Arc<dyn mypikpak_core::playback::StreamFailureLookup>>,
    wait_loaded: bool,
    on_pause: Option<PauseObserver>,
    reveal: Option<LabelRevealNotify>,
    proxy_option: &str,
) -> Result<BuiltPlayer, DomainError> {
    let (p, fwd, ts, mut subs, rx) = build_player_sync(
        api,
        allow_file_in_debug,
        ao_null,
        sink,
        key,
        wid,
        start,
        resolved_url,
        stream_id,
        failure_lookup,
        wait_loaded,
        !wait_loaded,
        // M8-R96: a new open (even beside an older generation) is Loading.
        PlaybackPhase::Loading,
        on_pause,
        reveal,
        proxy_option,
    )?;
    if wait_loaded {
        let ready = rx
            .recv_timeout(MPV_SWITCH_READY_TIMEOUT)
            .ok()
            .is_some_and(|r| r.is_ok());
        if !ready {
            let _ = p.close();
            cleanup_temp_files(&mut subs);
            return Err(DomainError::NetworkFailed);
        }
    }
    Ok((p, fwd, ts, subs, rx))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn switch_candidate_sync(
    api: Arc<dyn MpvApi>,
    allow_file_in_debug: bool,
    ao_null: bool,
    sink: mpsc::UnboundedSender<PlaybackEvent>,
    key: &SessionKey,
    wid: u64,
    start: &MediaStart,
    resolved_url: &SecretText,
    stream_id: Option<String>,
    failure_lookup: Option<Arc<dyn mypikpak_core::playback::StreamFailureLookup>>,
    old_player: &Player,
    old_fwd: &AtomicBool,
    old_ts: &Mutex<EventTrackState>,
    on_pause: Option<PauseObserver>,
    proxy_option: &str,
) -> Result<BuiltPlayer, DomainError> {
    let (cand, cand_fwd, cand_ts, mut subs, loaded_rx) = build_player_sync(
        api,
        allow_file_in_debug,
        ao_null,
        sink.clone(),
        key,
        wid,
        start,
        resolved_url,
        stream_id,
        failure_lookup,
        true,
        false,
        // M8-R96: variant/refresh swap candidates show only the indicator.
        PlaybackPhase::Buffering,
        on_pause,
        // The swap window is already revealed; a candidate restart must not
        // re-arm or re-reveal anything (M8-R98-A gate is one-shot per open).
        None,
        proxy_option,
    )?;
    let ready = loaded_rx
        .recv_timeout(MPV_SWITCH_READY_TIMEOUT)
        .ok()
        .is_some_and(|r| r.is_ok());
    if !ready {
        let _ = cand.close();
        cleanup_temp_files(&mut subs);
        return Err(DomainError::NetworkFailed);
    }
    let pos_ms = mypikpak_core::sync::lock(old_ts).position_ms();
    // `apply_start_properties` already positioned the candidate via `start=+pos`;
    // only issue a follow-up seek when the old stream moved meaningfully while
    // loading. If the candidate already loaded at a non-zero `start.position_ms`,
    // keep that position rather than aborting the whole switch on a slow seek.
    if pos_ms > 0 && pos_ms.abs_diff(start.position_ms) > MPV_SWITCH_SEEK_SKIP_DRIFT_MS {
        mypikpak_core::sync::lock(&cand_ts).set_seek_target(pos_ms);
        if cand.seek_exact(pos_ms, MPV_SWITCH_SEEK_TIMEOUT).is_err() && start.position_ms == 0 {
            let _ = cand.close();
            cleanup_temp_files(&mut subs);
            return Err(DomainError::NetworkFailed);
        }
    }
    old_fwd.store(false, Ordering::SeqCst);
    let _ = old_player.set_property_string("mute", "yes");
    let _ = old_player.set_property_string("pause", "yes");
    enable_forwarding_with_snapshot(&sink, key, &cand_fwd, &cand_ts);
    if !start.muted {
        let _ = cand.set_property_string("mute", "no");
    }
    if !start.paused {
        let _ = cand.set_property_string("pause", "no");
    }
    let dummy_rx = cand.register_loaded_waiter().map_err(map_cmd_err)?;
    Ok((cand, cand_fwd, cand_ts, subs, dummy_rx))
}

pub(crate) fn parse_track_list(
    value: &MpvValue,
) -> (Vec<MediaTrack>, Option<String>, Option<String>) {
    let MpvValue::Array(items) = value else {
        return (Vec::new(), None, None);
    };
    let (mut tracks, mut audio_track, mut subtitle_track) = (Vec::new(), None, None);
    for item in items {
        let MpvValue::Map(fields) = item else {
            continue;
        };
        let field = |k: &str| fields.iter().find(|(fk, _)| fk == k).map(|(_, fv)| fv);
        let get_str = |k: &str| match field(k) {
            Some(MpvValue::String(s)) => Some(s.clone()),
            Some(MpvValue::Int(i)) => Some(i.to_string()),
            _ => None,
        };
        let get_bool = |k: &str| matches!(field(k), Some(MpvValue::Flag(true)));
        let kind = match get_str("type").as_deref() {
            Some("audio") => TrackKind::Audio,
            Some("sub") => TrackKind::Subtitle,
            _ => continue,
        };
        let Some(track_id) = get_str("id") else {
            continue;
        };
        let selected = get_bool("selected");
        let embedded = !get_bool("external");
        let language = get_str("lang");
        let label = get_str("title")
            .or_else(|| language.clone())
            .unwrap_or_else(|| format!("Track {track_id}"));
        if selected {
            match kind {
                TrackKind::Audio => audio_track = Some(track_id.clone()),
                TrackKind::Subtitle => subtitle_track = Some(track_id.clone()),
            }
        }
        tracks.push(MediaTrack {
            track_id,
            kind,
            label,
            language,
            embedded,
            ff_index: get_str("ff-index").and_then(|index| index.parse().ok()),
            forced: get_bool("forced"),
        });
    }
    (tracks, audio_track, subtitle_track)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_init_detail_strips_urls_and_normalizes_whitespace() {
        assert_eq!(
            redact_init_detail("set demuxer-lavf-o: error accessing property (-11)"),
            "set_demuxer-lavf-o:_error_accessing_property_(-11)"
        );
        let redacted = redact_init_detail("failed https://secret.example/path?token=abc init");
        assert!(!redacted.contains("secret.example"));
        assert!(!redacted.contains("token=abc"));
        assert_eq!(redacted, "failed_[REDACTED]_init");
    }

    #[test]
    fn map_cmd_err_maps_init_to_unsupported_capability() {
        assert_eq!(
            map_cmd_err(MpvError::Init("mpv_initialize: error (-11)".into())),
            DomainError::UnsupportedCapability
        );
    }

    #[test]
    fn sai_r7_a_subtitle_that_fails_does_not_stop_the_film() {
        let dir = tempfile::tempdir().unwrap();
        let mut temp_subs = HashMap::new();

        attach_start_subtitle(
            "g-write",
            &mut temp_subs,
            || Err(DomainError::FileFailed),
            |_| Ok(()),
        );
        assert!(temp_subs.is_empty());

        let failed_path = dir.path().join("failed.srt");
        std::fs::write(&failed_path, b"1\n00:00:00,000 --> 00:00:01,000\nhi\n").unwrap();
        attach_start_subtitle(
            "g-add",
            &mut temp_subs,
            || Ok(failed_path.clone()),
            |_| Err(MpvError::Api("sub-add failed".into())),
        );
        assert!(!failed_path.exists());
        assert!(temp_subs.is_empty());

        let ok_path = dir.path().join("ok.srt");
        std::fs::write(&ok_path, b"1\n00:00:00,000 --> 00:00:01,000\nhi\n").unwrap();
        attach_start_subtitle("g-ok", &mut temp_subs, || Ok(ok_path.clone()), |_| Ok(()));
        assert!(ok_path.exists());
        assert_eq!(temp_subs.get("g-ok"), Some(&ok_path));
    }
}
