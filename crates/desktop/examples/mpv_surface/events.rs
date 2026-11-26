//! Player event vocabulary: the event enum, the single-consumer inbox, the
//! per-client shared state and the event thread loop.

use std::os::raw::c_int;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::ffi::{
    MPV_EVENT_COMMAND_REPLY, MPV_EVENT_FILE_LOADED, MPV_EVENT_LOG_MESSAGE, MPV_EVENT_NONE,
    MPV_EVENT_PLAYBACK_RESTART, MPV_EVENT_PROPERTY_CHANGE, MPV_EVENT_SHUTDOWN, MpvApi,
    MpvEventCommand, MpvEventLogMessage, MpvEventProperty, describe_error,
};
use crate::player::Mh;

/// Events forwarded from the mpv event thread to the single consumer.
pub enum PlayerEvent {
    /// (property name, current value)
    Property(String, serde_json::Value),
    PlaybackRestart,
    FileLoaded,
    /// (level, text)
    Log(String, String),
    /// screenshot-raw reply
    Shot(Result<ScreenshotFrame, String>),
    /// (parsed result node, mpv error code)
    Reply(serde_json::Value, c_int),
    Shutdown,
}

/// One decoded `screenshot-raw video` frame (format reported by mpv).
pub struct ScreenshotFrame {
    pub format: String,
    pub width: i64,
    pub height: i64,
    pub stride: i64,
    pub pixels: Vec<u8>,
}

/// Lifecycle states; commands are accepted only while `Open` (M8-R49).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Life {
    Open,
    Closing,
    Closed,
}

/// Cross-thread copy of the opaque handle (module SAFETY note in player.rs).
pub(crate) struct RawHandle(pub Mh);
// SAFETY: mpv client handles are documented thread-safe; the wrapper
// terminates each exactly once and its event thread stops first.
unsafe impl Send for RawHandle {}
// SAFETY: same as above.
unsafe impl Sync for RawHandle {}

/// Argument storage for an async command; pins the node buffers until mpv
/// has completed the command (the reply event arrived). Only libmpv ever
/// dereferences the pointers inside, under its own locking.
pub(crate) struct ArgKeep {
    pub(crate) _strings: Vec<std::ffi::CString>,
    pub(crate) _nodes: Vec<crate::ffi::MpvNode>,
    pub(crate) _list: Box<crate::ffi::MpvNodeList>,
}
// SAFETY: ArgKeep is stored behind a Mutex; the pinning exists precisely so
// libmpv's worker thread can read the buffers safely.
unsafe impl Send for ArgKeep {}
// SAFETY: same as above.
unsafe impl Sync for ArgKeep {}

pub(crate) type Waiters = std::collections::HashMap<u64, Sender<PlayerEvent>>;

/// State shared between the API threads and the event thread.
pub struct Shared {
    pub(crate) waiters: Mutex<Waiters>,
    pub(crate) keep: Mutex<std::collections::HashMap<u64, ArgKeep>>,
    pub(crate) next_userdata: AtomicU64,
    pub(crate) terminate_calls: AtomicU32,
    pub(crate) life: Mutex<Life>,
    pub(crate) stopped: AtomicBool,
}

impl Shared {
    pub(crate) fn new() -> Self {
        Self {
            waiters: Mutex::new(Waiters::new()),
            keep: Mutex::new(std::collections::HashMap::new()),
            next_userdata: AtomicU64::new(100),
            terminate_calls: AtomicU32::new(0),
            life: Mutex::new(Life::Open),
            stopped: AtomicBool::new(false),
        }
    }
}

/// Consumer side of the player event stream (single consumer by design).
pub struct Inbox {
    rx: Receiver<PlayerEvent>,
}

impl Inbox {
    pub(crate) fn new(rx: Receiver<PlayerEvent>) -> Self {
        Self { rx }
    }

    /// Pumps events until `pred` matches or the deadline passes.
    pub fn wait_for(
        &mut self,
        pred: impl Fn(&PlayerEvent) -> bool,
        deadline: Instant,
    ) -> Result<PlayerEvent, crate::ffi::ProbeError> {
        use crate::ffi::ProbeError;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ProbeError::StepTimeout("inbox wait".into()));
            }
            match self.rx.recv_timeout(left) {
                Ok(ev) if pred(&ev) => return Ok(ev),
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return Err(ProbeError::StepTimeout("inbox wait".into()));
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(ProbeError::Mpv("event thread ended".into()));
                }
            }
        }
    }

    pub fn try_drain(&mut self) -> Vec<PlayerEvent> {
        self.rx.try_iter().take(4096).collect()
    }
}

impl std::fmt::Debug for Inbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Inbox")
    }
}

/// The event thread body: bounded `mpv_wait_event` polls, decodes payloads
/// (decoding itself lives in `barcode.rs`), routes command replies to their
/// waiters and forwards everything else to the inbox.
///
/// SAFETY: every `ev.data` cast below is guarded by the `event_id` tag and
/// the payload layouts documented in mpv `client.h`; `ev` stays valid until
/// the next `wait_event` call on this handle, and all copies happen inside
/// this iteration.
pub(crate) fn event_loop(
    api: Arc<dyn MpvApi>,
    h: RawHandle,
    shared: Arc<Shared>,
    tx: Sender<PlayerEvent>,
) {
    loop {
        if shared.stopped.load(Ordering::SeqCst) {
            break;
        }
        // The bounded timeout keeps the thread joinable even without SHUTDOWN.
        // SAFETY: handle is valid until terminate_destroy; the bounded timeout is honored by mpv.
        let ev = unsafe { api.wait_event(h.0, 0.1) };
        if ev.is_null() {
            break;
        }
        // SAFETY: mpv_wait_event returned a valid event struct (or NONE) per client.h.
        let ev = unsafe { &*ev };
        let decoded = match ev.event_id {
            MPV_EVENT_NONE => continue,
            MPV_EVENT_SHUTDOWN => Some(PlayerEvent::Shutdown),
            MPV_EVENT_LOG_MESSAGE => {
                // SAFETY: LOG_MESSAGE events carry mpv_event_log_message in data.
                let m = unsafe { &*(ev.data as *const MpvEventLogMessage) };
                let level = crate::ffi::cstr_to_string(m.level);
                let text = crate::ffi::cstr_to_string(m.text);
                Some(PlayerEvent::Log(level, text))
            }
            MPV_EVENT_PROPERTY_CHANGE => {
                // SAFETY: PROPERTY_CHANGE events carry mpv_event_property in data.
                let p = unsafe { &*(ev.data as *const MpvEventProperty) };
                let name = crate::ffi::cstr_to_string(p.name);
                let value = crate::barcode::node_value_from_property(p);
                Some(PlayerEvent::Property(name, value))
            }
            MPV_EVENT_PLAYBACK_RESTART => Some(PlayerEvent::PlaybackRestart),
            MPV_EVENT_FILE_LOADED => Some(PlayerEvent::FileLoaded),
            MPV_EVENT_COMMAND_REPLY => {
                // SAFETY: COMMAND_REPLY events carry mpv_event_command in data.
                let cmd = unsafe { &*(ev.data as *const MpvEventCommand) };
                let out = if ev.reply_userdata == crate::player::REPLY_SCREENSHOT {
                    let frame = if ev.error < 0 {
                        Err(describe_error(&api, ev.error))
                    } else {
                        crate::barcode::parse_screenshot(&cmd.result)
                    };
                    PlayerEvent::Shot(frame)
                } else {
                    PlayerEvent::Reply(crate::barcode::node_to_json(&cmd.result), ev.error)
                };
                match shared.waiters.lock().unwrap().remove(&ev.reply_userdata) {
                    Some(sender) => {
                        let _ = sender.send(out);
                        continue;
                    }
                    None => Some(out),
                }
            }
            // Ignored ids keep the stream total (OBS-01).
            _ => None,
        };
        if let Some(ev) = decoded
            && tx.send(ev).is_err()
        {
            break;
        }
    }
    shared.stopped.store(true, Ordering::SeqCst);
}
