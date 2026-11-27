use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use super::waiting::{WAIT_POLL, WAIT_TIMEOUT, lock_ok};

use mypikpak_desktop::platform::mpv::ffi::{
    EXPECTED_CLIENT_API_VERSION, MPV_EVENT_COMMAND_REPLY, MPV_EVENT_END_FILE,
    MPV_EVENT_FILE_LOADED, MPV_EVENT_PLAYBACK_RESTART, MPV_EVENT_SHUTDOWN, MPV_FORMAT_DOUBLE,
    MPV_FORMAT_FLAG, MPV_FORMAT_INT64, MPV_FORMAT_NODE_ARRAY, MPV_FORMAT_STRING, MpvApi, MpvEvent,
    MpvEventCommand, MpvEventEndFile, MpvHandle, MpvNode, MpvNodeList, MpvNodeUnion,
};

use super::fake_track_node::{build_track_list_event, none_event, set_prop_event};

#[allow(dead_code)]
pub enum QueuedEvent {
    Shutdown,
    FileLoaded,
    PlaybackRestart,
    EndFile { reason: c_int, error: c_int },
    PropertyDouble { name: CString, val: f64 },
    PropertyFlag { name: CString, val: bool },
    Tracks { items: Vec<FakeTrackSpec> },
    CommandReply { userdata: u64, error: c_int },
}

#[derive(Clone)]
pub struct FakeTrackSpec {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub lang: Option<String>,
    pub selected: bool,
    pub external: bool,
}

#[derive(Default)]
pub struct FakeHandleState {
    pub id: usize,
    pub options_set: Vec<(String, String)>,
    pub wid: Option<i64>,
    pub initialized: bool,
    pub observed: Vec<(String, c_int)>,
    pub commands: Vec<Vec<String>>,
    pub async_commands: Vec<(u64, Vec<String>)>,
    pub terminated: u32,
    pub events: VecDeque<QueuedEvent>,
    pub in_wait: bool,
    pub last_event: Option<Box<MpvEvent>>,
    pub last_payload: Vec<Box<[u8]>>,
    pub last_cstrings: Vec<CString>,
    pub last_nodes: Vec<MpvNode>,
    pub last_node_lists: Vec<MpvNodeList>,
    pub last_ptr_arrays: Vec<Vec<*mut c_char>>,
}

// SAFETY: `FakeHandleState` is only accessed while holding its `Mutex`, and
// raw pointers inside point to allocations owned by the same `FakeHandleState`.
unsafe impl Send for FakeHandleState {}
// SAFETY: same as above.
unsafe impl Sync for FakeHandleState {}

pub struct BlockGate {
    state: Mutex<(bool, bool)>,
    cv: Condvar,
}

impl BlockGate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((false, false)),
            cv: Condvar::new(),
        })
    }

    pub fn enter_and_wait(&self) {
        let mut g = lock_ok(&self.state);
        g.0 = true;
        self.cv.notify_all();
        while !g.1 {
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }

    pub fn wait_entered(&self) {
        let mut g = lock_ok(&self.state);
        while !g.0 {
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }

    pub fn release(&self) {
        let mut g = lock_ok(&self.state);
        g.1 = true;
        self.cv.notify_all();
    }
}

pub struct FakeMpvApi {
    pub next_id: AtomicUsize,
    pub handles: Mutex<Vec<Arc<Mutex<FakeHandleState>>>>,
    pub terminate_calls: AtomicU32,
    pub terminate_while_waiting: AtomicBool,
    pub fail_initialize_on_call: AtomicUsize,
    pub init_calls: AtomicUsize,
    pub auto_reply_async: AtomicBool,
    pub auto_loaded_on_loadfile: AtomicBool,
    pub auto_restart_on_seek: AtomicBool,
    pub emit_pause_on_set: AtomicBool,
    pub fail_load_on_handle_id: AtomicUsize,
    pub captured_async_args: Mutex<Vec<Vec<String>>>,
    pub mute_pause_log: Mutex<Vec<(usize, String, String)>>,
    pub block_set_prop_name: Mutex<Option<(String, Arc<BlockGate>)>>,
    pub sleep_on_init_ms: AtomicU64,
    pub terminate_hook: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    pub event_log: Mutex<Vec<String>>,
}

impl Default for FakeMpvApi {
    fn default() -> Self {
        Self {
            next_id: AtomicUsize::new(1),
            handles: Mutex::new(Vec::new()),
            terminate_calls: AtomicU32::new(0),
            terminate_while_waiting: AtomicBool::new(false),
            fail_initialize_on_call: AtomicUsize::new(0),
            init_calls: AtomicUsize::new(0),
            auto_reply_async: AtomicBool::new(true),
            auto_loaded_on_loadfile: AtomicBool::new(true),
            auto_restart_on_seek: AtomicBool::new(true),
            emit_pause_on_set: AtomicBool::new(false),
            fail_load_on_handle_id: AtomicUsize::new(0),
            captured_async_args: Mutex::new(Vec::new()),
            mute_pause_log: Mutex::new(Vec::new()),
            block_set_prop_name: Mutex::new(None),
            sleep_on_init_ms: AtomicU64::new(0),
            terminate_hook: Mutex::new(None),
            event_log: Mutex::new(Vec::new()),
        }
    }
}

impl FakeMpvApi {
    /// Waits (bounded) until the handle exists instead of indexing: the test
    /// thread and the mpv-side threads race on creation order.
    pub fn handle(&self, idx: usize) -> Arc<Mutex<FakeHandleState>> {
        let deadline = Instant::now() + WAIT_TIMEOUT;
        loop {
            let found = lock_ok(&self.handles).get(idx).cloned();
            if let Some(handle) = found {
                return handle;
            }
            assert!(
                Instant::now() < deadline,
                "fake handle {idx} was never created"
            );
            std::thread::sleep(WAIT_POLL);
        }
    }

    pub fn push_event(&self, idx: usize, ev: QueuedEvent) {
        lock_ok(&self.handle(idx)).events.push_back(ev);
    }

    fn find_handle(&self, h: *mut MpvHandle) -> Arc<Mutex<FakeHandleState>> {
        let id = h as usize;
        // Never panic while a fake lock is held: a poisoned fake must turn a
        // failing test into a normal failure, not a process abort.
        let found = {
            let handles = lock_ok(&self.handles);
            handles.iter().find(|s| lock_ok(s).id == id).cloned()
        };
        found.expect("valid fake handle")
    }
}

fn read_cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: test-only helper reading NUL-terminated C strings from `Player`.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

fn read_node_strings(node: &MpvNode) -> Vec<String> {
    if node.format != MPV_FORMAT_NODE_ARRAY {
        return Vec::new();
    }
    // SAFETY: `Player::submit_async` passes a valid `MpvNodeList` of strings.
    let list = unsafe { &*node.u.list };
    let count = list.num.max(0) as usize;
    // SAFETY: `values` has `count` elements.
    let vals = unsafe { std::slice::from_raw_parts(list.values, count) };
    vals.iter()
        .filter(|v| v.format == MPV_FORMAT_STRING)
        // SAFETY: `v.u.string` is a valid C string when format is `MPV_FORMAT_STRING`.
        .map(|v| read_cstr(unsafe { v.u.string }))
        .collect()
}

pub fn keep_box<T>(g: &mut FakeHandleState, value: T) -> *mut c_void {
    let boxed = Box::into_raw(Box::new(value));
    let ptr = boxed as *mut c_void;
    let raw = boxed as *mut u8;
    // SAFETY: `raw` came from `Box::into_raw(Box::new(value))`.
    let slice = unsafe { std::slice::from_raw_parts_mut(raw, std::mem::size_of::<T>()) };
    // SAFETY: `slice` is a valid boxed byte slice of `value`.
    g.last_payload.push(unsafe { Box::from_raw(slice) });
    ptr
}

#[allow(clippy::missing_safety_doc)]
impl MpvApi for FakeMpvApi {
    unsafe fn create(&self) -> *mut MpvHandle {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let st = Arc::new(Mutex::new(FakeHandleState {
            id,
            ..Default::default()
        }));
        lock_ok(&self.handles).push(st);
        id as *mut MpvHandle
    }

    unsafe fn initialize(&self, h: *mut MpvHandle) -> c_int {
        let ms = self.sleep_on_init_ms.load(Ordering::SeqCst);
        if ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }
        let n = self.init_calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_initialize_on_call.load(Ordering::SeqCst) == n {
            return -13;
        }
        lock_ok(&self.find_handle(h)).initialized = true;
        0
    }

    unsafe fn terminate_destroy(&self, h: *mut MpvHandle) {
        if let Some(ref hook) = *lock_ok(&self.terminate_hook) {
            hook();
        }
        let st = self.find_handle(h);
        let mut g = lock_ok(&st);
        if g.in_wait {
            self.terminate_while_waiting.store(true, Ordering::SeqCst);
        }
        g.terminated += 1;
        lock_ok(&self.event_log).push(format!("terminate:{}", g.id));
        self.terminate_calls.fetch_add(1, Ordering::SeqCst);
    }

    unsafe fn set_property_string(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        v: *const c_char,
    ) -> c_int {
        let name = read_cstr(n);
        let val = read_cstr(v);
        if name == "demuxer-lavf-o" && has_unquoted_keyval_comma(&val) {
            return -11;
        }
        let gate = lock_ok(&self.block_set_prop_name)
            .as_ref()
            .and_then(|(target, g)| (target == &name).then(|| g.clone()));
        if let Some(gate) = gate {
            gate.enter_and_wait();
        }
        let st = self.find_handle(h);
        let id = {
            let mut g = lock_ok(&st);
            g.options_set.push((name.clone(), val.clone()));
            if name == "pause" && g.initialized && self.emit_pause_on_set.load(Ordering::SeqCst) {
                g.events.push_back(QueuedEvent::PropertyFlag {
                    name: CString::new("pause").unwrap(),
                    val: val == "yes",
                });
            }
            g.id
        };
        lock_ok(&self.event_log).push(format!("set:{id}:{name}={val}"));
        if name == "mute" || name == "pause" {
            lock_ok(&self.mute_pause_log).push((id, name, val));
        }
        0
    }

    unsafe fn set_property(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        format: c_int,
        data: *const c_void,
    ) -> c_int {
        if read_cstr(n) == "wid" && format == MPV_FORMAT_INT64 && !data.is_null() {
            // SAFETY: caller passes `&i64` for `MPV_FORMAT_INT64`.
            lock_ok(&self.find_handle(h)).wid = Some(unsafe { *(data as *const i64) });
        }
        0
    }

    unsafe fn command(&self, h: *mut MpvHandle, args: *const *const c_char) -> c_int {
        let mut out = Vec::new();
        let mut cur = args;
        // SAFETY: `args` is NULL-terminated per `Player::command`.
        while !cur.is_null() && !unsafe { *cur }.is_null() {
            // SAFETY: `*cur` is a valid C string pointer.
            out.push(read_cstr(unsafe { *cur }));
            // SAFETY: advancing to next pointer in NULL-terminated array.
            cur = unsafe { cur.add(1) };
        }
        let st = self.find_handle(h);
        let mut g = lock_ok(&st);
        let is_loadfile = out.first().map(String::as_str) == Some("loadfile");
        let handle_id = g.id;
        g.commands.push(out);
        if is_loadfile && self.auto_loaded_on_loadfile.load(Ordering::SeqCst) {
            if self.fail_load_on_handle_id.load(Ordering::SeqCst) == handle_id {
                g.events.push_back(QueuedEvent::EndFile {
                    reason: 4,
                    error: -13,
                });
            } else {
                g.events.push_back(QueuedEvent::FileLoaded);
            }
        }
        0
    }

    unsafe fn command_node_async(&self, h: *mut MpvHandle, ud: u64, args: *const MpvNode) -> c_int {
        // SAFETY: `args` is a valid `MpvNode` for this call.
        let strs = read_node_strings(unsafe { &*args });
        lock_ok(&self.captured_async_args).push(strs.clone());
        let st = self.find_handle(h);
        let mut g = lock_ok(&st);
        let is_seek = strs.first().map(String::as_str) == Some("seek");
        g.async_commands.push((ud, strs));
        if self.auto_reply_async.load(Ordering::SeqCst) {
            g.events.push_back(QueuedEvent::CommandReply {
                userdata: ud,
                error: 0,
            });
            if is_seek && self.auto_restart_on_seek.load(Ordering::SeqCst) {
                g.events.push_back(QueuedEvent::PlaybackRestart);
            }
        }
        0
    }

    unsafe fn observe_property(
        &self,
        h: *mut MpvHandle,
        _ud: u64,
        n: *const c_char,
        format: c_int,
    ) -> c_int {
        lock_ok(&self.find_handle(h))
            .observed
            .push((read_cstr(n), format));
        0
    }

    unsafe fn wait_event(&self, h: *mut MpvHandle, _timeout: f64) -> *const MpvEvent {
        let st = self.find_handle(h);
        {
            let mut g = lock_ok(&st);
            g.in_wait = true;
            // Faithful to libmpv: MPV_EVENT_SHUTDOWN is only emitted once the
            // core is terminated, never while the player is live.
            let deliverable = match g.events.front() {
                Some(QueuedEvent::Shutdown) => g.terminated > 0,
                Some(_) => true,
                None => false,
            };
            if deliverable && let Some(ev) = g.events.pop_front() {
                g.last_payload.clear();
                g.last_cstrings.clear();
                g.last_nodes.clear();
                g.last_node_lists.clear();
                g.last_ptr_arrays.clear();
                let mut out = Box::new(none_event());
                match ev {
                    QueuedEvent::Shutdown => out.event_id = MPV_EVENT_SHUTDOWN,
                    QueuedEvent::FileLoaded => out.event_id = MPV_EVENT_FILE_LOADED,
                    QueuedEvent::PlaybackRestart => out.event_id = MPV_EVENT_PLAYBACK_RESTART,
                    QueuedEvent::EndFile { reason, error } => {
                        out.event_id = MPV_EVENT_END_FILE;
                        out.data = keep_box(
                            &mut g,
                            MpvEventEndFile {
                                reason,
                                error,
                                playlist_entry_id: 1,
                                playlist_insert_id: 0,
                                playlist_insert_num_entries: 0,
                            },
                        );
                    }
                    QueuedEvent::CommandReply { userdata, error } => {
                        out.event_id = MPV_EVENT_COMMAND_REPLY;
                        out.reply_userdata = userdata;
                        out.error = error;
                        let null = std::ptr::null_mut();
                        out.data = keep_box(
                            &mut g,
                            MpvEventCommand {
                                result: MpvNode {
                                    u: MpvNodeUnion { string: null },
                                    format: 0,
                                },
                            },
                        );
                    }
                    QueuedEvent::PropertyDouble { name, val } => {
                        let v_ptr = keep_box(&mut g, val);
                        set_prop_event(&mut g, &mut out, name, MPV_FORMAT_DOUBLE, v_ptr);
                    }
                    QueuedEvent::PropertyFlag { name, val } => {
                        let v_ptr = keep_box(&mut g, if val { 1 as c_int } else { 0 as c_int });
                        set_prop_event(&mut g, &mut out, name, MPV_FORMAT_FLAG, v_ptr);
                    }
                    QueuedEvent::Tracks { items } => {
                        build_track_list_event(&mut g, &mut out, &items)
                    }
                }
                g.in_wait = false;
                g.last_event = Some(out);
                return g.last_event.as_deref().unwrap() as *const MpvEvent;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        let mut g = lock_ok(&st);
        g.in_wait = false;
        g.last_event = Some(Box::new(none_event()));
        g.last_event.as_deref().unwrap() as *const MpvEvent
    }

    unsafe fn error_string(&self, _error: c_int) -> *const c_char {
        c"fake error".as_ptr()
    }
    unsafe fn free(&self, _ptr: *mut c_void) {}
    unsafe fn free_node_contents(&self, _node: *mut MpvNode) {}
    fn client_api_version(&self) -> u64 {
        EXPECTED_CLIENT_API_VERSION
    }
}

fn has_unquoted_keyval_comma(val: &str) -> bool {
    let mut in_quotes = false;
    for part in val.split(',') {
        let quote_count = part.bytes().filter(|&b| b == b'"').count();
        if !in_quotes && !part.contains('=') {
            return true;
        }
        if quote_count % 2 == 1 {
            in_quotes = !in_quotes;
        }
    }
    false
}
