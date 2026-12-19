//! Safe wrapper over one libmpv client handle (M8-R46, M8-R77, M8-R81, M8-R87).

use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_void};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, RwLock, mpsc};
use std::time::Duration;

use super::events::{ArgKeep, EventForwarder, Life, RawHandle, Shared, event_loop};
use super::ffi::{
    MPV_FORMAT_DOUBLE, MPV_FORMAT_FLAG, MPV_FORMAT_INT64, MPV_FORMAT_NODE, MPV_FORMAT_NODE_ARRAY,
    MPV_FORMAT_STRING, MpvApi, MpvHandle, MpvNode, MpvNodeList, MpvNodeUnion, cstr, describe_error,
};
use super::reveal::RevealHook;

pub use crate::limits::MPV_CLOSE_JOIN_TIMEOUT;

type EventThreadDone = Arc<(Mutex<bool>, Condvar)>;

struct EventThreadExit(EventThreadDone);

impl Drop for EventThreadExit {
    fn drop(&mut self) {
        let (lock, cv) = &*self.0;
        *mypikpak_core::sync::lock(lock) = true;
        cv.notify_all();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MpvError {
    Closed,
    Init(String),
    Timeout(String),
    Api(String),
    InvalidInput(String),
}

impl std::fmt::Display for MpvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed => f.write_str("mpv player is closed"),
            Self::Init(msg) => write!(f, "mpv init error: {msg}"),
            Self::Timeout(op) => write!(f, "mpv timeout: {op}"),
            Self::Api(msg) => write!(f, "mpv error: {msg}"),
            Self::InvalidInput(msg) => write!(f, "mpv invalid input: {msg}"),
        }
    }
}

/// Registered fixed options for production and debug-only local playback
/// (M8-R46, M8-R81, M8-R82). Release builds never allow `file`.
pub fn fixed_options(allow_file_in_debug: bool) -> Vec<(&'static str, &'static str)> {
    #[cfg(debug_assertions)]
    let whitelist = if allow_file_in_debug {
        "protocol_whitelist=file"
    } else {
        r#"protocol_whitelist="http,https,tls,tcp,httpproxy""#
    };
    #[cfg(not(debug_assertions))]
    let whitelist = {
        let _ = allow_file_in_debug;
        r#"protocol_whitelist="http,https,tls,tcp,httpproxy""#
    };

    vec![
        ("config", "no"),
        ("load-scripts", "no"),
        ("ytdl", "no"),
        ("osc", "no"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("terminal", "no"),
        ("audio-display", "no"),
        ("hwdec", "auto-safe"),
        ("vo", "gpu-next"),
        ("gpu-api", "d3d11"),
        ("keep-open", "yes"),
        ("idle", "yes"),
        ("demuxer-lavf-o", whitelist),
        ("network-timeout", "15"),
        ("audio-stream-silence", "yes"),
        ("msg-level", "all=no"),
    ]
}

struct HandleSlot {
    handle: *mut MpvHandle,
    life: Life,
}

pub struct Player {
    api: Arc<dyn MpvApi>,
    slot: RwLock<HandleSlot>,
    shared: Arc<Shared>,
    event_thread: Mutex<Option<EventThreadDone>>,
}

// SAFETY: libmpv client handles are thread-safe; every API call holds a shared
// read lock on `slot` while `close()` holds the exclusive write lock for
// `terminate_destroy` after stopping and joining the event thread (M8-R87).
unsafe impl Send for Player {}
// SAFETY: same as above.
unsafe impl Sync for Player {}

impl std::fmt::Debug for Player {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player")
            .field("terminate_calls", &self.terminate_calls())
            .finish()
    }
}

impl Player {
    pub fn new(
        api: Arc<dyn MpvApi>,
        options: &[(&str, &str)],
        wid: u64,
        forward: EventForwarder,
    ) -> Result<Self, MpvError> {
        if wid == 0 {
            return Err(MpvError::InvalidInput(
                "wid=0 rejected to prevent standalone mpv window".into(),
            ));
        }
        // SAFETY: `api` is validated by the loader or test harness.
        let handle = unsafe { api.create() };
        if handle.is_null() {
            return Err(MpvError::Init("mpv_create returned null".into()));
        }
        let shared = Arc::new(Shared::new());
        let player = Self {
            api,
            slot: RwLock::new(HandleSlot {
                handle,
                life: Life::Open,
            }),
            shared,
            event_thread: Mutex::new(None),
        };
        player.start_event_thread(handle, forward);
        if let Err(err) = player.setup(options, wid) {
            let _ = player.close();
            return Err(err);
        }
        Ok(player)
    }

    /// M8-R98-A: install the window-reveal hook. Must be called before the
    /// `loadfile` command is sent, so no first frame can be missed.
    pub(crate) fn set_reveal_hook(&self, hook: RevealHook) {
        self.shared.reveal.set_hook(hook);
    }

    /// VWR-B13: stable id of this player instance for switch-timeline
    /// attribution (0 for every instance in release builds).
    pub(crate) fn instance_id(&self) -> u64 {
        self.shared.instance_id
    }

    fn start_event_thread(&self, handle: *mut MpvHandle, forward: EventForwarder) {
        let api = self.api.clone();
        let shared = self.shared.clone();
        let raw = RawHandle(handle);
        let done: EventThreadDone = Arc::new((Mutex::new(false), Condvar::new()));
        let signal = done.clone();
        let stop_shared = self.shared.clone();
        let spawned = crate::wiring::registry().spawn_os_thread_with_stop(
            "mypikpak-mpv-events",
            mypikpak_core::tasks::TaskScope::Global,
            move || {
                stop_shared.stopped.store(true, Ordering::SeqCst);
            },
            move || {
                let _exit = EventThreadExit(signal);
                event_loop(api, raw, shared, forward);
            },
        );
        match spawned {
            Ok(()) => *mypikpak_core::sync::lock(&self.event_thread) = Some(done),
            Err(_) => self.shared.stopped.store(true, Ordering::SeqCst),
        }
    }

    fn setup(&self, options: &[(&str, &str)], wid: u64) -> Result<(), MpvError> {
        for (name, value) in options {
            self.set_property_string(name, value)
                .map_err(|e| MpvError::Init(e.to_string()))?;
        }
        let wid_val = wid as i64;
        {
            let guard = mypikpak_core::sync::read(&self.slot);
            let handle = Self::open_handle(&guard)?;
            // SAFETY: `guard` holds shared handle lock; `wid_val` outlives call.
            let code = unsafe {
                self.api.set_property(
                    handle,
                    c"wid".as_ptr(),
                    MPV_FORMAT_INT64,
                    &wid_val as *const i64 as *const c_void,
                )
            };
            if code < 0 {
                return Err(MpvError::Init(format!(
                    "set wid: {}",
                    describe_error(self.api.as_ref(), code)
                )));
            }
            // SAFETY: `guard` holds shared handle lock; `handle` is uninitialized.
            let code = unsafe { self.api.initialize(handle) };
            if code < 0 {
                return Err(MpvError::Init(format!(
                    "mpv_initialize: {}",
                    describe_error(self.api.as_ref(), code)
                )));
            }
        }
        for (prop, format) in [
            ("time-pos", MPV_FORMAT_DOUBLE),
            ("duration", MPV_FORMAT_DOUBLE),
            ("pause", MPV_FORMAT_FLAG),
            ("paused-for-cache", MPV_FORMAT_FLAG),
            ("seeking", MPV_FORMAT_FLAG),
            ("eof-reached", MPV_FORMAT_FLAG),
            ("track-list", MPV_FORMAT_NODE),
        ] {
            self.observe_property(prop, format)
                .map_err(|e| MpvError::Init(e.to_string()))?;
        }
        Ok(())
    }

    fn read_open_slot(&self) -> Result<std::sync::RwLockReadGuard<'_, HandleSlot>, MpvError> {
        if self.shared.closing.load(Ordering::SeqCst) {
            return Err(MpvError::Closed);
        }
        let guard = mypikpak_core::sync::read(&self.slot);
        if guard.life != Life::Open || guard.handle.is_null() {
            return Err(MpvError::Closed);
        }
        Ok(guard)
    }

    fn open_handle(guard: &HandleSlot) -> Result<*mut MpvHandle, MpvError> {
        if guard.life != Life::Open || guard.handle.is_null() {
            return Err(MpvError::Closed);
        }
        Ok(guard.handle)
    }

    fn api_error(&self, verb: &str, code: c_int) -> MpvError {
        MpvError::Api(format!(
            "{verb}: {}",
            describe_error(self.api.as_ref(), code)
        ))
    }

    fn check(&self, verb: &str, code: c_int) -> Result<(), MpvError> {
        if code < 0 {
            return Err(self.api_error(verb, code));
        }
        Ok(())
    }

    pub fn observe_property(&self, name: &str, format: c_int) -> Result<(), MpvError> {
        let n = cstr(name);
        let guard = self.read_open_slot()?;
        let handle = Self::open_handle(&guard)?;
        // SAFETY: `guard` keeps `handle` valid until this FFI call returns.
        let code = unsafe { self.api.observe_property(handle, 0, n.as_ptr(), format) };
        drop(guard);
        self.check(&format!("observe {name}"), code)
    }

    pub fn set_property_string(&self, name: &str, value: &str) -> Result<(), MpvError> {
        let n = cstr(name);
        let v = cstr(value);
        let guard = self.read_open_slot()?;
        let handle = Self::open_handle(&guard)?;
        // SAFETY: `guard` keeps `handle` valid until this FFI call returns.
        let code = unsafe { self.api.set_property_string(handle, n.as_ptr(), v.as_ptr()) };
        drop(guard);
        self.check(&format!("set {name}"), code)
    }

    pub fn command(&self, args: &[&str]) -> Result<(), MpvError> {
        let strings: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = strings.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let guard = self.read_open_slot()?;
        let handle = Self::open_handle(&guard)?;
        // SAFETY: `guard` keeps `handle` valid until this FFI call returns.
        let code = unsafe { self.api.command(handle, ptrs.as_ptr()) };
        drop(guard);
        self.check(args.first().copied().unwrap_or("command"), code)
    }

    fn submit_async(&self, args: &[&str]) -> Result<(u64, mpsc::Receiver<c_int>), MpvError> {
        let userdata = self.shared.next_userdata.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        mypikpak_core::sync::lock(&self.shared.waiters).insert(userdata, tx);
        let (strings, nodes, list, node) = build_async_args(args);
        mypikpak_core::sync::lock(&self.shared.keep).insert(
            userdata,
            ArgKeep {
                _strings: strings,
                _nodes: nodes,
                _list: list,
            },
        );
        let code = {
            let guard = match self.read_open_slot() {
                Ok(g) => g,
                Err(e) => {
                    mypikpak_core::sync::lock(&self.shared.waiters).remove(&userdata);
                    mypikpak_core::sync::lock(&self.shared.keep).remove(&userdata);
                    return Err(e);
                }
            };
            let handle = Self::open_handle(&guard)?;
            // SAFETY: `guard` keeps `handle` valid until `command_node_async` returns.
            unsafe { self.api.command_node_async(handle, userdata, &node) }
        };
        if code < 0 {
            mypikpak_core::sync::lock(&self.shared.waiters).remove(&userdata);
            mypikpak_core::sync::lock(&self.shared.keep).remove(&userdata);
            return Err(self.api_error(args.first().copied().unwrap_or("async_command"), code));
        }
        Ok((userdata, rx))
    }

    pub fn command_async(&self, args: &[&str], timeout: Duration) -> Result<(), MpvError> {
        let verb = args.first().copied().unwrap_or("async_command");
        let (userdata, rx) = self.submit_async(args)?;
        let res = match rx.recv_timeout(timeout) {
            Ok(code) if code >= 0 => Ok(()),
            Ok(code) => self.check(verb, code),
            Err(_) => Err(MpvError::Timeout(verb.to_string())),
        };
        if !matches!(res, Err(MpvError::Timeout(_))) {
            mypikpak_core::sync::lock(&self.shared.keep).remove(&userdata);
        }
        mypikpak_core::sync::lock(&self.shared.waiters).remove(&userdata);
        res
    }

    pub fn register_restart_waiter(&self) -> Result<mpsc::Receiver<()>, MpvError> {
        let _guard = self.read_open_slot()?;
        let (tx, rx) = mpsc::channel();
        mypikpak_core::sync::lock(&self.shared.restart_waiters).push(tx);
        Ok(rx)
    }

    pub fn register_loaded_waiter(&self) -> Result<mpsc::Receiver<Result<(), c_int>>, MpvError> {
        let _guard = self.read_open_slot()?;
        let (tx, rx) = mpsc::channel();
        mypikpak_core::sync::lock(&self.shared.loaded_waiters).push(tx);
        Ok(rx)
    }

    pub fn seek_exact(&self, position_ms: u64, timeout: Duration) -> Result<(), MpvError> {
        let restart_rx = self.register_restart_waiter()?;
        let secs = format!("{:.3}", position_ms as f64 / 1000.0);
        self.command_async(&["seek", &secs, "absolute+exact"], timeout)?;
        restart_rx
            .recv_timeout(timeout)
            .map_err(|_| MpvError::Timeout("playback-restart".into()))
    }

    pub fn terminate_calls(&self) -> u32 {
        self.shared.terminate_calls.load(Ordering::SeqCst)
    }

    pub fn event_thread_joined(&self) -> bool {
        mypikpak_core::sync::lock(&self.event_thread).is_none()
    }

    pub fn is_closed(&self) -> bool {
        mypikpak_core::sync::read(&self.slot).life == Life::Closed
    }

    pub fn in_wait_event(&self) -> bool {
        self.shared.in_wait_event.load(Ordering::SeqCst)
    }

    pub fn async_keep_len(&self) -> usize {
        mypikpak_core::sync::lock(&self.shared.keep).len()
    }

    /// Stops and joins the event thread, waits for all in-flight API callers
    /// via the exclusive `slot` write lock, calls `terminate_destroy` once,
    /// and frees pinned async argument buffers AFTER `terminate_destroy` (M8-R87).
    pub fn close(&self) -> Result<(), MpvError> {
        self.shared.closing.store(true, Ordering::SeqCst);
        for (_, tx) in mypikpak_core::sync::lock(&self.shared.waiters).drain() {
            let _ = tx.send(-1);
        }
        for tx in mypikpak_core::sync::lock(&self.shared.loaded_waiters).drain(..) {
            let _ = tx.send(Err(-1));
        }
        mypikpak_core::sync::lock(&self.shared.restart_waiters).clear();

        self.shared.stopped.store(true, Ordering::SeqCst);
        {
            let mut event_thread = mypikpak_core::sync::lock(&self.event_thread);
            if let Some(done) = event_thread.take() {
                let deadline = crate::platform::clock::monotonic_now() + MPV_CLOSE_JOIN_TIMEOUT;
                let finished = {
                    let (finished_lock, cv) = &*done;
                    let mut finished = mypikpak_core::sync::lock(finished_lock);
                    while !*finished && crate::platform::clock::monotonic_now() < deadline {
                        let Some(remaining) = deadline
                            .checked_duration_since(crate::platform::clock::monotonic_now())
                        else {
                            break;
                        };
                        let (guard, _) = cv
                            .wait_timeout(finished, remaining)
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        finished = guard;
                    }
                    *finished
                };
                if !finished {
                    // Keep the token so a later close (e.g. from `Drop`) waits
                    // again instead of destroying the handle under a live thread.
                    *event_thread = Some(done);
                    return Err(MpvError::Timeout("event thread join".into()));
                }
            }
        }
        {
            let mut slot = mypikpak_core::sync::write(&self.slot);
            if slot.life == Life::Closed {
                return Ok(());
            }
            let handle = slot.handle;
            slot.handle = std::ptr::null_mut();
            slot.life = Life::Closed;
            if !handle.is_null() {
                self.shared.terminate_calls.fetch_add(1, Ordering::SeqCst);
                // SAFETY: exclusive write lock ensures no FFI call is in flight,
                // event thread is joined, and `slot.life` is `Closed`.
                unsafe { self.api.terminate_destroy(handle) };
            }
        }
        // M8-R87: async argument buffers are freed AFTER `terminate_destroy` returns.
        mypikpak_core::sync::lock(&self.shared.keep).clear();
        Ok(())
    }
}

fn string_node(value: &CString) -> MpvNode {
    MpvNode {
        u: MpvNodeUnion {
            string: value.as_ptr() as *mut c_char,
        },
        format: MPV_FORMAT_STRING,
    }
}

// reuse-ignore: builds MpvNode string arrays for async mpv commands; node_to_value is the reverse FFI decoder
fn build_async_args(args: &[&str]) -> (Vec<CString>, Vec<MpvNode>, Box<MpvNodeList>, MpvNode) {
    let strings: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
    let nodes: Vec<MpvNode> = strings.iter().map(string_node).collect();
    let mut list = Box::new(MpvNodeList {
        num: nodes.len() as c_int,
        values: nodes.as_ptr() as *mut MpvNode,
        keys: std::ptr::null_mut(),
    });
    let node = MpvNode {
        u: MpvNodeUnion { list: &mut *list },
        format: MPV_FORMAT_NODE_ARRAY,
    };
    (strings, nodes, list, node)
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[cfg(test)]
mod tests {
    use std::os::raw::{c_char, c_int, c_void};
    use std::sync::atomic::AtomicU32;
    use std::sync::{Condvar, Mutex};
    use std::time::Instant;

    use crate::platform::mpv::ffi::{EXPECTED_CLIENT_API_VERSION, MpvEvent};

    use super::*;

    #[derive(Default)]
    struct Gate {
        entered: Mutex<bool>,
        released: Mutex<bool>,
        cv: Condvar,
    }

    impl Gate {
        fn enter(&self) {
            *self.entered.lock().unwrap() = true;
            self.cv.notify_all();
            let mut released = self.released.lock().unwrap();
            while !*released {
                released = self.cv.wait(released).unwrap();
            }
        }

        fn wait_entered(&self) {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut entered = self.entered.lock().unwrap();
            while !*entered {
                let remaining = deadline.saturating_duration_since(Instant::now());
                assert!(
                    !remaining.is_zero(),
                    "event thread never entered wait_event"
                );
                let (guard, _) = self.cv.wait_timeout(entered, remaining).unwrap();
                entered = guard;
            }
        }

        fn release(&self) {
            *self.released.lock().unwrap() = true;
            self.cv.notify_all();
        }
    }

    struct BlockingApi {
        gate: Arc<Gate>,
        terminate_calls: AtomicU32,
    }

    #[allow(clippy::missing_safety_doc)]
    impl MpvApi for BlockingApi {
        unsafe fn create(&self) -> *mut MpvHandle {
            std::ptr::dangling_mut::<MpvHandle>()
        }
        unsafe fn initialize(&self, _h: *mut MpvHandle) -> c_int {
            0
        }
        unsafe fn terminate_destroy(&self, _h: *mut MpvHandle) {
            self.terminate_calls.fetch_add(1, Ordering::SeqCst);
        }
        unsafe fn set_property_string(
            &self,
            _h: *mut MpvHandle,
            _n: *const c_char,
            _v: *const c_char,
        ) -> c_int {
            0
        }
        unsafe fn set_property(
            &self,
            _h: *mut MpvHandle,
            _n: *const c_char,
            _format: c_int,
            _data: *const c_void,
        ) -> c_int {
            0
        }
        unsafe fn command(&self, _h: *mut MpvHandle, _args: *const *const c_char) -> c_int {
            0
        }
        unsafe fn command_node_async(
            &self,
            _h: *mut MpvHandle,
            _ud: u64,
            _args: *const MpvNode,
        ) -> c_int {
            0
        }
        unsafe fn observe_property(
            &self,
            _h: *mut MpvHandle,
            _ud: u64,
            _n: *const c_char,
            _format: c_int,
        ) -> c_int {
            0
        }
        unsafe fn wait_event(&self, _h: *mut MpvHandle, _timeout: f64) -> *const MpvEvent {
            self.gate.enter();
            std::ptr::null()
        }
        unsafe fn error_string(&self, _error: c_int) -> *const c_char {
            c"blocked".as_ptr()
        }
        unsafe fn free(&self, _ptr: *mut c_void) {}
        unsafe fn free_node_contents(&self, _node: *mut MpvNode) {}
        fn client_api_version(&self) -> u64 {
            EXPECTED_CLIENT_API_VERSION
        }
    }

    #[test]
    fn mpv_close_timeout_then_drop_does_not_terminate_destroy() {
        let gate = Arc::new(Gate::default());
        let api = Arc::new(BlockingApi {
            gate: gate.clone(),
            terminate_calls: AtomicU32::new(0),
        });
        let player =
            Player::new(api.clone(), &[("vo", "gpu-next")], 0x1234, Arc::new(|_| {})).unwrap();
        gate.wait_entered();

        let error = player
            .close()
            .expect_err("blocked event thread must time out the join");
        assert!(matches!(error, MpvError::Timeout(_)), "got {error}");
        assert_eq!(api.terminate_calls.load(Ordering::SeqCst), 0);

        drop(player);
        assert_eq!(
            api.terminate_calls.load(Ordering::SeqCst),
            0,
            "Drop must not terminate_destroy while the event thread is alive"
        );
        gate.release();
    }
    struct FailingAsyncApi;

    #[allow(clippy::missing_safety_doc)]
    impl MpvApi for FailingAsyncApi {
        unsafe fn create(&self) -> *mut MpvHandle {
            std::ptr::dangling_mut::<MpvHandle>()
        }
        unsafe fn initialize(&self, _h: *mut MpvHandle) -> c_int {
            0
        }
        unsafe fn terminate_destroy(&self, _h: *mut MpvHandle) {}
        unsafe fn set_property_string(
            &self,
            _h: *mut MpvHandle,
            _n: *const c_char,
            _v: *const c_char,
        ) -> c_int {
            0
        }
        unsafe fn set_property(
            &self,
            _h: *mut MpvHandle,
            _n: *const c_char,
            _format: c_int,
            _data: *const c_void,
        ) -> c_int {
            0
        }
        unsafe fn command(&self, _h: *mut MpvHandle, _args: *const *const c_char) -> c_int {
            0
        }
        unsafe fn command_node_async(
            &self,
            _h: *mut MpvHandle,
            _ud: u64,
            _args: *const MpvNode,
        ) -> c_int {
            -11
        }
        unsafe fn observe_property(
            &self,
            _h: *mut MpvHandle,
            _ud: u64,
            _n: *const c_char,
            _format: c_int,
        ) -> c_int {
            0
        }
        unsafe fn wait_event(&self, _h: *mut MpvHandle, _timeout: f64) -> *const MpvEvent {
            std::ptr::null()
        }
        unsafe fn error_string(&self, _error: c_int) -> *const c_char {
            c"fail".as_ptr()
        }
        unsafe fn free(&self, _ptr: *mut c_void) {}
        unsafe fn free_node_contents(&self, _node: *mut MpvNode) {}
        fn client_api_version(&self) -> u64 {
            EXPECTED_CLIENT_API_VERSION
        }
    }

    #[test]
    fn async_command_submit_error_maps_api_error_with_verb() {
        let player = Player::new(
            Arc::new(FailingAsyncApi),
            &[("vo", "gpu-next")],
            0x1234,
            Arc::new(|_| {}),
        )
        .unwrap();
        let error = player
            .command_async(&["seek", "1.000"], Duration::from_millis(10))
            .expect_err("negative submit code must map to Api");
        assert_eq!(error, MpvError::Api("seek: fail (-11)".into()));
        assert_eq!(player.async_keep_len(), 0);
        player.close().unwrap();
    }
}
