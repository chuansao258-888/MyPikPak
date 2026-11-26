//! Fake FFI table and shared helpers for the probe logic tests (MPV-05:
//! the single test target split by topic; `#[path]` submodules keep it one
//! compiled binary).

use std::os::raw::{c_char, c_int, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::ffi::{self, MpvApi, MpvHandle};
use crate::player::Player;

// ---------------------------------------------------------------------------
// Fake FFI table (records call order; no DLL needed)
// ---------------------------------------------------------------------------

pub struct FakeHandleState {
    destroyed: AtomicBool,
}

pub struct FakeMpv {
    pub calls: Mutex<Vec<String>>,
    pub fail_property: Option<String>,
}

impl FakeMpv {
    pub fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            fail_property: None,
        }
    }
    pub fn with_fail(property: &str) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            fail_property: Some(property.to_string()),
        }
    }
    fn record(&self, call: &str) {
        self.calls.lock().unwrap().push(call.to_string());
    }
    fn state_of(ctx: *mut MpvHandle) -> &'static FakeHandleState {
        // SAFETY: every handle this fake returns was created via
        // Box::into_raw below, so the pointer is valid for the test process.
        unsafe { &*(ctx as *const FakeHandleState) }
    }
    fn name_str(name: *const c_char) -> String {
        if name.is_null() {
            return "<null>".into();
        }
        // SAFETY: callers pass NUL-terminated C strings.
        unsafe { std::ffi::CStr::from_ptr(name) }
            .to_string_lossy()
            .into_owned()
    }
}

// SAFETY: all interior mutability is behind Mutex/atomics; test use only.
unsafe impl Send for FakeMpv {}
// SAFETY: as above.
unsafe impl Sync for FakeMpv {}

impl MpvApi for FakeMpv {
    unsafe fn create(&self) -> *mut MpvHandle {
        self.record("create");
        let boxed = Box::new(FakeHandleState {
            destroyed: AtomicBool::new(false),
        });
        // Intentional leak: test process lifetime, avoids use-after-free in
        // races between the event thread and terminate_destroy.
        Box::into_raw(boxed) as *mut MpvHandle
    }
    unsafe fn initialize(&self, ctx: *mut MpvHandle) -> c_int {
        self.record("initialize");
        if Self::state_of(ctx).destroyed.load(Ordering::SeqCst) {
            return -1;
        }
        0
    }
    unsafe fn terminate_destroy(&self, ctx: *mut MpvHandle) {
        self.record("terminate_destroy");
        Self::state_of(ctx).destroyed.store(true, Ordering::SeqCst);
    }
    unsafe fn set_property_string(
        &self,
        ctx: *mut MpvHandle,
        name: *const c_char,
        value: *const c_char,
    ) -> c_int {
        let _ = ctx;
        self.record(&format!(
            "set_string {}={}",
            Self::name_str(name),
            Self::name_str(value)
        ));
        if self.fail_property.as_deref() == Some(Self::name_str(name).as_str()) {
            return -4001;
        }
        0
    }
    unsafe fn set_property(
        &self,
        ctx: *mut MpvHandle,
        name: *const c_char,
        format: c_int,
        data: *const c_void,
    ) -> c_int {
        let _ = ctx;
        let n = Self::name_str(name);
        if n == "wid" && !data.is_null() {
            // SAFETY: the wrapper passes an i64 for MPV_FORMAT_INT64.
            let v = unsafe { *(data as *const i64) };
            self.record(&format!("set_wid {v}"));
        } else {
            self.record(&format!("set {n} fmt{format}"));
        }
        if self.fail_property.as_deref() == Some("wid") {
            return -4002;
        }
        0
    }
    unsafe fn get_property_string(&self, _ctx: *mut MpvHandle, name: *const c_char) -> *mut c_char {
        self.record(&format!("get_string {}", Self::name_str(name)));
        std::ptr::null_mut()
    }
    unsafe fn get_property(
        &self,
        _ctx: *mut MpvHandle,
        name: *const c_char,
        _format: c_int,
        _data: *mut c_void,
    ) -> c_int {
        self.record(&format!("get {}", Self::name_str(name)));
        -5
    }
    unsafe fn command(&self, ctx: *mut MpvHandle, args: *const *const c_char) -> c_int {
        if Self::state_of(ctx).destroyed.load(Ordering::SeqCst) {
            return -3;
        }
        // SAFETY: the wrapper passes a NULL-terminated C string array.
        let first = unsafe { *args };
        self.record(&format!("command {}", Self::name_str(first)));
        0
    }
    unsafe fn command_node_async(
        &self,
        ctx: *mut MpvHandle,
        reply: u64,
        _args: *const ffi::MpvNode,
    ) -> c_int {
        if Self::state_of(ctx).destroyed.load(Ordering::SeqCst) {
            return -3;
        }
        self.record(&format!("command_node_async {reply}"));
        0
    }
    unsafe fn observe_property(
        &self,
        _ctx: *mut MpvHandle,
        reply: u64,
        name: *const c_char,
        _format: c_int,
    ) -> c_int {
        self.record(&format!("observe {} {reply}", Self::name_str(name)));
        0
    }
    unsafe fn wait_event(&self, ctx: *mut MpvHandle, timeout: f64) -> *const ffi::MpvEvent {
        if Self::state_of(ctx).destroyed.load(Ordering::SeqCst) {
            let ev = Box::leak(Box::new(ffi::MpvEvent {
                event_id: ffi::MPV_EVENT_SHUTDOWN,
                error: 0,
                reply_userdata: 0,
                data: std::ptr::null_mut(),
            }));
            return ev as *const ffi::MpvEvent;
        }
        std::thread::sleep(std::time::Duration::from_millis(
            (timeout * 1000.0).min(20.0) as u64,
        ));
        let ev = Box::leak(Box::new(ffi::MpvEvent {
            event_id: ffi::MPV_EVENT_NONE,
            error: 0,
            reply_userdata: 0,
            data: std::ptr::null_mut(),
        }));
        ev as *const ffi::MpvEvent
    }
    unsafe fn request_log_messages(&self, _ctx: *mut MpvHandle, level: *const c_char) -> c_int {
        self.record(&format!("request_log {}", Self::name_str(level)));
        0
    }
    unsafe fn error_string(&self, _error: c_int) -> *const c_char {
        c"fake error".as_ptr()
    }
    unsafe fn free(&self, _ptr: *mut c_void) {}
    unsafe fn free_node_contents(&self, node: *mut ffi::MpvNode) {
        if !node.is_null() {
            // SAFETY: only called with wrapper-owned nodes.
            unsafe { (*node).format = ffi::MPV_FORMAT_NONE };
        }
    }
    fn client_api_version(&self) -> u64 {
        (2 << 16) | 7
    }
}

impl Default for FakeMpv {
    fn default() -> Self {
        Self::new()
    }
}

pub fn new_player(fake: std::sync::Arc<FakeMpv>, wid: u64) -> Player {
    let (player, _inbox) = Player::new(fake, &[], wid).expect("fake player");
    player
}
