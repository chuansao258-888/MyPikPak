//! Safe wrapper over one mpv client: creation, fixed options, commands,
//! observed properties, one event thread and an exactly-once close
//! (M8-R46, M8-R49, M8-R52).
//!
//! SAFETY of every block below: pointers passed to the API table are
//! wrapper-owned and outlive the call, and handles obey the `MpvApi`
//! contract (create/terminate once, wait_event result valid until next call).

use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_void};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::events::{Inbox, Life, PlayerEvent, RawHandle, ScreenshotFrame, Shared, event_loop};
use crate::ffi::{
    self, MPV_FORMAT_INT64, MPV_FORMAT_NODE, MpvApi, MpvHandle, MpvNode, MpvNodeList, MpvNodeUnion,
    ProbeError, ProbeResult, cstr, cstr_to_string, describe_error,
};

pub type Mh = *mut MpvHandle;
type Vm = *mut c_void;

pub const REPLY_SCREENSHOT: u64 = 2;

/// Fixed options from M8-R46; setting any of them must succeed (failure is
/// an error, never ignored). `silent` selects ao=null for the headless
/// probe; the visible mode needs real audio output (M8-R50).
pub fn fixed_options(silent: bool) -> Vec<(&'static str, String)> {
    let mut o: Vec<(&str, String)> = [
        "config",
        "load-scripts",
        "ytdl",
        "osc",
        "input-default-bindings",
        "input-vo-keyboard",
        "terminal",
        "audio-display",
    ]
    .into_iter()
    .map(|k| (k, "no".to_string()))
    .collect();
    o.extend(
        [
            ("hwdec", "auto-safe"),
            ("vo", "gpu-next"),
            ("gpu-api", "d3d11"),
            ("keep-open", "yes"),
            ("idle", "yes"),
            // The probe only ever loads local files (M8-R46).
            ("demuxer-lavf-o", "protocol_whitelist=file"),
            ("msg-level", "all=v"),
        ]
        .into_iter()
        .map(|(k, v)| (k, v.to_string())),
    );
    if silent {
        o.push(("ao", "null".into()));
    }
    o
}

/// A live mpv client. Commands after `close` return errors instead of
/// touching a destroyed handle (M8-R49).
pub struct Player {
    api: Arc<dyn MpvApi>,
    handle: Mutex<Mh>,
    shared: Arc<Shared>,
    event_thread: Mutex<Option<JoinHandle<()>>>,
}

// SAFETY: the mpv client API is thread-safe per handle; every entry point
// checks the lifecycle lock before dereferencing the handle.
unsafe impl Send for Player {}
// SAFETY: see above.
unsafe impl Sync for Player {}

impl std::fmt::Debug for Player {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player")
            .field("terminate_calls", &self.terminate_calls())
            .finish()
    }
}

impl Player {
    /// Creates and initializes a client. `wid` must be a real off-screen
    /// HWND before `mpv_initialize` (M8-R52); 0 is rejected outright.
    pub fn new(
        api: Arc<dyn MpvApi>,
        options: &[(&str, String)],
        wid: u64,
    ) -> ProbeResult<(Player, Inbox)> {
        if wid == 0 {
            return Err(ProbeError::Usage(
                "wid=0 rejected: mpv would open its own visible window (M8-R52)".into(),
            ));
        }
        // SAFETY: api was validated by the loader; create has no inputs.
        let handle = unsafe { api.create() };
        if handle.is_null() {
            return Err(ProbeError::Mpv("mpv_create returned NULL".into()));
        }
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared::new());
        let mut created = Player {
            api: api.clone(),
            handle: Mutex::new(handle),
            event_thread: Mutex::new(None),
            shared,
        };
        // The event thread starts before fallible setup so every cleanup
        // path observes SHUTDOWN.
        created.start_event_thread(&tx);
        if let Err(e) = created.setup(api.as_ref(), options, handle, wid) {
            let _ = created.close();
            return Err(e);
        }
        Ok((created, Inbox::new(rx)))
    }

    /// Options -> wid -> initialize -> log level, in order; each failure is
    /// returned, never ignored (M8-R46, M8-R52).
    fn setup(
        &mut self,
        api: &dyn MpvApi,
        options: &[(&str, String)],
        handle: Mh,
        wid: u64,
    ) -> ProbeResult<()> {
        for (name, value) in options {
            self.set_property_string(name, value)?;
        }
        let wv = wid as i64;
        let name = c"wid".as_ptr();
        // SAFETY: `wv` outlives the call; c"wid" is a literal without interior NUL.
        let code = unsafe {
            api.set_property(
                handle,
                name,
                MPV_FORMAT_INT64,
                &wv as *const i64 as *const c_void,
            )
        };
        self.ok("set wid", code)?;
        // SAFETY: handle is live and not yet initialized.
        let code = unsafe { api.initialize(handle) };
        self.ok("mpv_initialize", code)?;
        // SAFETY: live initialized handle; c"v" is a literal.
        let code = unsafe { api.request_log_messages(handle, c"v".as_ptr()) };
        self.ok("request_log_messages(v)", code)
    }

    fn start_event_thread(&mut self, tx: &Sender<PlayerEvent>) {
        let api = self.api.clone();
        let shared = self.shared.clone();
        let tx = tx.clone();
        let raw = RawHandle(*self.handle.lock().unwrap());
        let spawned = std::thread::Builder::new()
            .name("mpv-probe-events".into())
            .spawn(move || event_loop(api, raw, shared, tx));
        match spawned {
            Ok(t) => *self.event_thread.lock().unwrap() = Some(t),
            Err(_) => self.shared.stopped.store(true, Ordering::SeqCst),
        }
    }

    fn ok(&self, verb: &str, code: c_int) -> ProbeResult<()> {
        if code < 0 {
            return Err(self.mpv_err(verb, code));
        }
        Ok(())
    }

    fn mpv_err(&self, verb: &str, code: c_int) -> ProbeError {
        ProbeError::Mpv(format!(
            "{verb} failed: {}",
            describe_error(&self.api, code)
        ))
    }

    fn live_handle(&self) -> ProbeResult<Mh> {
        let life = self.shared.life.lock().unwrap();
        if *life != Life::Open {
            return Err(ProbeError::Closed);
        }
        let h = *self.handle.lock().unwrap();
        if h.is_null() {
            return Err(ProbeError::Closed);
        }
        Ok(h)
    }

    pub fn command(&self, args: &[&str]) -> ProbeResult<()> {
        let handle = self.live_handle()?;
        let strings: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = strings.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: ptrs is NULL-terminated and outlives the call.
        let code = unsafe { self.api.command(handle, ptrs.as_ptr()) };
        self.ok(&format!("command {args:?}"), code)
    }

    pub fn set_property_string(&self, name: &str, value: &str) -> ProbeResult<()> {
        let handle = self.live_handle()?;
        let n = cstr(name);
        let v = cstr(value);
        // SAFETY: both CStrings outlive the call.
        let code = unsafe { self.api.set_property_string(handle, n.as_ptr(), v.as_ptr()) };
        self.ok(&format!("set {name}={value}"), code)
    }

    pub fn get_property_string(&self, name: &str) -> ProbeResult<String> {
        let handle = self.live_handle()?;
        let n = cstr(name);
        // SAFETY: name outlives the call; the result is mpv-owned.
        let ptr = unsafe { self.api.get_property_string(handle, n.as_ptr()) };
        if ptr.is_null() {
            return Err(ProbeError::Mpv(format!("get {name} returned no value")));
        }
        let text = cstr_to_string(ptr);
        // SAFETY: ptr came from this api's get_property_string.
        unsafe { self.api.free(ptr as Vm) };
        Ok(text)
    }

    pub fn get_property_node(&self, name: &str) -> ProbeResult<serde_json::Value> {
        let handle = self.live_handle()?;
        let n = cstr(name);
        let null: *mut c_char = std::ptr::null_mut();
        let mut node = MpvNode {
            u: MpvNodeUnion { string: null },
            format: ffi::MPV_FORMAT_NONE,
        };
        // SAFETY: MPV_FORMAT_NODE matches the MpvNode storage; mpv owns the
        // referenced data until free_node_contents below.
        let code = unsafe {
            let p = &mut node as *mut MpvNode as Vm;
            self.api
                .get_property(handle, n.as_ptr(), MPV_FORMAT_NODE, p)
        };
        if code < 0 {
            return Err(self.mpv_err(&format!("get {name} (node)"), code));
        }
        let value = crate::barcode::node_to_json(&node);
        // SAFETY: the node was filled by mpv_get_property and is freed once.
        unsafe { self.api.free_node_contents(&mut node) };
        Ok(value)
    }

    pub fn get_property_double(&self, name: &str) -> ProbeResult<f64> {
        let v = self.get_property_node(name)?;
        crate::barcode::json_as_number(&v)
            .ok_or_else(|| ProbeError::Mpv(format!("get {name}: not a number")))
    }

    pub fn get_property_int(&self, name: &str) -> ProbeResult<i64> {
        self.get_property_double(name).map(|f| f as i64)
    }

    pub fn get_property_flag(&self, name: &str) -> ProbeResult<bool> {
        let v = self.get_property_node(name)?;
        v.as_bool()
            .ok_or_else(|| ProbeError::Mpv(format!("get {name}: not a flag")))
    }

    pub fn observe_property(&self, name: &str, format: c_int) -> ProbeResult<()> {
        let handle = self.live_handle()?;
        let n = cstr(name);
        // SAFETY: name outlives the call; format is a valid mpv_format.
        let code = unsafe { self.api.observe_property(handle, 0, n.as_ptr(), format) };
        self.ok(&format!("observe {name}"), code)
    }

    /// Builds a string-array node, registers a waiter, issues the async
    /// command and pins the argument tree (shared.keep) until the reply:
    /// mpv keeps reading the node buffers while the command executes on its
    /// own thread, so dropping the locals at submit was a use-after-free
    /// (flaky access violations in the first full runs).
    fn submit_async(&self, args: &[&str], userdata: u64) -> ProbeResult<Receiver<PlayerEvent>> {
        let handle = self.live_handle()?;
        let (tx, rx) = mpsc::channel();
        self.shared.waiters.lock().unwrap().insert(userdata, tx);
        let strings: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let nodes: Vec<MpvNode> = strings
            .iter()
            .map(|s| MpvNode {
                u: MpvNodeUnion {
                    string: s.as_ptr() as *mut c_char,
                },
                format: ffi::MPV_FORMAT_STRING,
            })
            .collect();
        let kn: *mut *mut c_char = std::ptr::null_mut();
        let mut list = Box::new(MpvNodeList {
            num: nodes.len() as c_int,
            values: nodes.as_ptr() as *mut MpvNode,
            keys: kn,
        });
        let lp: *mut MpvNodeList = &mut *list;
        let node = MpvNode {
            u: MpvNodeUnion { list: lp },
            format: ffi::MPV_FORMAT_NODE_ARRAY,
        };
        // SAFETY: on success the buffers are pinned via ArgKeep until the
        // reply (or close) frees them; on failure mpv did not queue the
        // command, so dropping at end of scope is sound. `node` itself only
        // needs to survive this call (client.h).
        let code = unsafe { self.api.command_node_async(handle, userdata, &node) };
        if code < 0 {
            self.shared.waiters.lock().unwrap().remove(&userdata);
            return Err(self.mpv_err(&format!("async command {args:?} submit"), code));
        }
        let keep = crate::events::ArgKeep {
            _strings: strings,
            _nodes: nodes,
            _list: list,
        };
        self.shared.keep.lock().unwrap().insert(userdata, keep);
        Ok(rx)
    }

    /// Async command with a bounded wait for the reply (never blocks on mpv).
    pub fn command_async(
        &self,
        args: &[&str],
        timeout: Duration,
    ) -> ProbeResult<serde_json::Value> {
        let userdata = self.shared.next_userdata.fetch_add(1, Ordering::SeqCst);
        let rx = self.submit_async(args, userdata)?;
        let out = match rx.recv_timeout(timeout) {
            Ok(PlayerEvent::Reply(value, error)) if error >= 0 => Ok(value),
            Ok(PlayerEvent::Reply(_, error)) => {
                Err(self.mpv_err(&format!("async command {args:?}"), error))
            }
            Ok(_) => Err(ProbeError::Mpv("unexpected reply kind".into())),
            Err(_) => Err(ProbeError::StepTimeout(format!("reply to {args:?}"))),
        };
        // A reply means mpv finished: release the pins. Timeouts keep them
        // until close to stay sound (ERR-03).
        if !matches!(out, Err(ProbeError::StepTimeout(_))) {
            self.shared.keep.lock().unwrap().remove(&userdata);
        }
        self.shared.waiters.lock().unwrap().remove(&userdata);
        out
    }

    /// Issues `screenshot-raw video` asynchronously and waits for the reply.
    pub fn screenshot_raw_video(&self, timeout: Duration) -> ProbeResult<ScreenshotFrame> {
        let rx = self.submit_async(&["screenshot-raw", "video"], REPLY_SCREENSHOT)?;
        let out = match rx.recv_timeout(timeout) {
            Ok(PlayerEvent::Shot(frame)) => {
                frame.map_err(|e| ProbeError::Mpv(format!("screenshot-raw reply: {e}")))
            }
            Ok(_) => Err(ProbeError::Mpv("unexpected reply to screenshot".into())),
            Err(_) => Err(ProbeError::StepTimeout("screenshot-raw reply".into())),
        };
        if !matches!(out, Err(ProbeError::StepTimeout(_))) {
            self.shared.keep.lock().unwrap().remove(&REPLY_SCREENSHOT);
        }
        self.shared
            .waiters
            .lock()
            .unwrap()
            .remove(&REPLY_SCREENSHOT);
        out
    }

    pub fn terminate_calls(&self) -> u32 {
        self.shared.terminate_calls.load(Ordering::SeqCst)
    }

    pub fn event_thread_joined(&self) -> bool {
        self.event_thread.lock().unwrap().is_none()
    }

    /// Closes exactly once: later calls are a no-op (M8-R49). The lifecycle
    /// lock is held throughout, so concurrent commands block until the close
    /// finished and then receive [`ProbeError::Closed`] — never a crash.
    pub fn close(&self) -> ProbeResult<()> {
        let mut life = self.shared.life.lock().unwrap();
        if *life == Life::Closed {
            return Ok(());
        }
        *life = Life::Closing;
        let handle = *self.handle.lock().unwrap();
        // Unblock pending command waits so callers get errors, not hangs.
        let stale: Vec<Sender<PlayerEvent>> = self
            .shared
            .waiters
            .lock()
            .unwrap()
            .drain()
            .map(|(_, s)| s)
            .collect();
        for sender in stale {
            let _ = sender.send(PlayerEvent::Shot(Err("player closed".into())));
        }
        self.shared.keep.lock().unwrap().clear();
        // Stop the event thread BEFORE touching the handle: wait_event on
        // the event thread racing terminate_destroy is a use-after-free
        // (this ordering bug was the flaky access violation in full runs).
        self.shared.stopped.store(true, Ordering::SeqCst);
        let mut joined = true;
        if let Some(t) = self.event_thread.lock().unwrap().take() {
            // The loop checks `stopped` at its <=100 ms wait boundary.
            let deadline = Instant::now() + Duration::from_secs(5);
            while !t.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            joined = t.is_finished();
            if joined {
                let _ = t.join();
            }
        }
        if !joined {
            // Never terminate while another thread may use the handle.
            return Err(ProbeError::StepTimeout(
                "event thread did not stop within 5s".into(),
            ));
        }
        // Grace for in-flight synchronous calls that grabbed the handle
        // while it was still Open; they error out once life != Open.
        std::thread::sleep(Duration::from_millis(200));
        self.shared.terminate_calls.fetch_add(1, Ordering::SeqCst);
        // SAFETY: exactly one terminate_destroy per handle (counter pinned
        // above); no other thread uses the handle at this point.
        unsafe { self.api.terminate_destroy(handle) };
        *self.handle.lock().unwrap() = std::ptr::null_mut();
        *life = Life::Closed;
        Ok(())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.close();
    }
}
