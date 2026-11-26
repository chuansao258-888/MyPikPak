//! Hand-written minimal libmpv FFI plus a gated loader (M8-R45).
//!
//! The loader refuses relative paths and any DLL whose SHA-256 differs from
//! the value registered in M8-R44 before calling `LoadLibraryExW`. No import
//! library and no PATH search are used. Hash primitives live in `digest.rs`;
//! payload decoding lives in `barcode.rs`.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;
use std::sync::Arc;

/// SHA-256 of `libmpv-2.dll` registered by M8-R44 (zhongfly build
/// 2026-11-24-35efcf53d5); verified against the release page digest.
pub const REGISTERED_DLL_SHA256: &str =
    "13dec6e0f24db50e513301db4e681f59960634078d2cacf3f38355991f070d85";

pub const MPV_FORMAT_NONE: c_int = 0;
pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;
pub const MPV_FORMAT_NODE: c_int = 6;
pub const MPV_FORMAT_NODE_ARRAY: c_int = 7;
pub const MPV_FORMAT_NODE_MAP: c_int = 8;
pub const MPV_FORMAT_BYTE_ARRAY: c_int = 9;

pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_LOG_MESSAGE: c_int = 2;
pub const MPV_EVENT_COMMAND_REPLY: c_int = 5;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

/// The expected `mpv_client_api_version()` return: MPV_MAKE_VERSION(2, 7).
pub const EXPECTED_CLIENT_API_VERSION: u64 = (2 << 16) | 7;

#[repr(C)]
pub struct MpvHandle {
    _opaque: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union MpvNodeUnion {
    pub string: *mut c_char,
    pub flag: c_int,
    pub int64: i64,
    pub double_: f64,
    pub list: *mut MpvNodeList,
    pub byte_array: *mut MpvByteArray,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MpvNode {
    pub u: MpvNodeUnion,
    pub format: c_int,
}

#[repr(C)]
pub struct MpvNodeList {
    pub num: c_int,
    pub values: *mut MpvNode,
    pub keys: *mut *mut c_char,
}

#[repr(C)]
pub struct MpvByteArray {
    pub data: *mut c_void,
    pub size: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventLogMessage {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
    pub log_level: c_int,
}

#[repr(C)]
pub struct MpvEventCommand {
    pub result: MpvNode,
}

/// Stable outcome categories for the probe (ERR-01, OBS-01).
#[derive(Debug)]
pub enum ProbeError {
    Usage(String),
    Loader(String),
    Mpv(String),
    Win32(String),
    Aborted,
    StepTimeout(String),
    Closed,
    NotMeasured(String),
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProbeError::Usage(m) => write!(f, "usage: {m}"),
            ProbeError::Loader(m) => write!(f, "loader: {m}"),
            ProbeError::Mpv(m) => write!(f, "mpv: {m}"),
            ProbeError::Win32(m) => write!(f, "win32: {m}"),
            ProbeError::Aborted => write!(f, "aborted by silent-probe guard or watchdog"),
            ProbeError::StepTimeout(m) => write!(f, "timeout: {m}"),
            ProbeError::Closed => write!(f, "player is closed"),
            ProbeError::NotMeasured(m) => write!(f, "not measured: {m}"),
        }
    }
}

pub type ProbeResult<T> = Result<T, ProbeError>;

/// The subset of the client API the probe uses. Tests inject a fake table so
/// the wrapper logic is verifiable without the DLL (TEST-01).
///
/// # Safety
/// Implementations must obey the lifetimes documented in mpv `client.h`:
/// handles come from the same table's `create`, string/node pointers follow
/// mpv ownership rules, `wait_event` returns a pointer valid until the next
/// call on the same handle, and every handle is terminated exactly once.
#[allow(clippy::missing_safety_doc)]
pub trait MpvApi: Send + Sync {
    unsafe fn create(&self) -> *mut MpvHandle;
    unsafe fn initialize(&self, h: *mut MpvHandle) -> c_int;
    unsafe fn terminate_destroy(&self, h: *mut MpvHandle);
    unsafe fn set_property_string(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        v: *const c_char,
    ) -> c_int;
    unsafe fn set_property(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        format: c_int,
        data: *const c_void,
    ) -> c_int;
    /// The returned pointer must be released with [`MpvApi::free`].
    unsafe fn get_property_string(&self, h: *mut MpvHandle, n: *const c_char) -> *mut c_char;
    unsafe fn get_property(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int;
    unsafe fn command(&self, h: *mut MpvHandle, args: *const *const c_char) -> c_int;
    unsafe fn command_node_async(&self, h: *mut MpvHandle, ud: u64, args: *const MpvNode) -> c_int;
    unsafe fn observe_property(
        &self,
        h: *mut MpvHandle,
        ud: u64,
        n: *const c_char,
        format: c_int,
    ) -> c_int;
    unsafe fn wait_event(&self, h: *mut MpvHandle, timeout: f64) -> *const MpvEvent;
    unsafe fn request_log_messages(&self, h: *mut MpvHandle, level: *const c_char) -> c_int;
    unsafe fn error_string(&self, error: c_int) -> *const c_char;
    /// `ptr` must originate from this API (`get_property_string`).
    unsafe fn free(&self, ptr: *mut c_void);
    /// `node` must be an mpv-owned node not yet released.
    unsafe fn free_node_contents(&self, node: *mut MpvNode);
    fn client_api_version(&self) -> u64;
}

pub fn cstr(text: &str) -> CString {
    CString::new(text).unwrap_or_else(|_| CString::new("").expect("empty literal"))
}

pub fn cstr_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: mpv event payloads carry valid NUL-terminated strings.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

pub fn describe_error(api: &Arc<dyn MpvApi>, code: c_int) -> String {
    // SAFETY: mpv_error_string returns a static NUL-terminated string.
    let ptr = unsafe { api.error_string(code) };
    if ptr.is_null() {
        return format!("error {code}");
    }
    // SAFETY: valid C string owned by mpv.
    format!(
        "{} ({code})",
        unsafe { CStr::from_ptr(ptr) }.to_string_lossy()
    )
}

fn utf16z(text: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn ptr_to_fn<T: Copy>(ptr: *const c_void, symbol: &str) -> ProbeResult<T> {
    if ptr.is_null() {
        return Err(ProbeError::Loader(format!(
            "symbol {symbol} missing from libmpv"
        )));
    }
    // SAFETY: T is an `extern "C"` function-pointer type of pointer width and
    // `ptr` is the address of a function of exactly that signature, resolved
    // from the hash-verified module by GetProcAddress.
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

pub struct MpvLib {
    pub sha256: String,
    create: unsafe extern "C" fn() -> *mut MpvHandle,
    initialize: unsafe extern "C" fn(*mut MpvHandle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(*mut MpvHandle),
    set_property:
        unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *const c_void) -> c_int,
    set_property_string:
        unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int,
    get_property: unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int,
    get_property_string: unsafe extern "C" fn(*mut MpvHandle, *const c_char) -> *mut c_char,
    command: unsafe extern "C" fn(*mut MpvHandle, *const *const c_char) -> c_int,
    command_node_async: unsafe extern "C" fn(*mut MpvHandle, u64, *const MpvNode) -> c_int,
    observe_property: unsafe extern "C" fn(*mut MpvHandle, u64, *const c_char, c_int) -> c_int,
    wait_event: unsafe extern "C" fn(*mut MpvHandle, f64) -> *const MpvEvent,
    request_log_messages: unsafe extern "C" fn(*mut MpvHandle, *const c_char) -> c_int,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    free: unsafe extern "C" fn(*mut c_void),
    free_node_contents: unsafe extern "C" fn(*mut MpvNode),
    // C `unsigned long` is 4 bytes on the Win64 ABI.
    client_api_version: unsafe extern "C" fn() -> u32,
}

// SAFETY: mpv client handles are documented as thread-safe and the module is
// only used through those handles.
unsafe impl Send for MpvLib {}
// SAFETY: same as above; no mutable global state lives in the module handle.
unsafe impl Sync for MpvLib {}

impl std::fmt::Debug for MpvLib {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MpvLib")
            .field("sha256", &self.sha256)
            .finish()
    }
}

impl MpvLib {
    /// Absolute path + registered SHA-256 are checked before loading, so a
    /// tampered DLL is never mapped (M8-R45).
    pub fn load(path: &Path, expected_sha256: &str) -> ProbeResult<Arc<MpvLib>> {
        if !path.is_absolute() {
            return Err(ProbeError::Loader(format!(
                "dll path must be absolute, got {}",
                path.display()
            )));
        }
        let actual = crate::digest::sha256_hex_of_file(path)?;
        if !actual.eq_ignore_ascii_case(expected_sha256) {
            return Err(ProbeError::Loader(format!(
                "dll sha256 {actual} does not match registered {expected_sha256}; refusing to load"
            )));
        }
        let wide = utf16z(&path.to_string_lossy());
        // LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR keeps sibling dependencies next to
        // the approved DLL; SYSTEM32 covers OS DLLs. No PATH search (M8-R45).
        let flags = windows_sys::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
            | windows_sys::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32;
        // SAFETY: `wide` is a NUL-terminated UTF-16 buffer that outlives the
        // call; the file was verified by hash immediately above.
        let module = unsafe {
            windows_sys::Win32::System::LibraryLoader::LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                flags,
            )
        };
        if module.is_null() {
            // SAFETY: GetLastError is always callable on this thread.
            let code = unsafe { windows_sys::Win32::Foundation::GetLastError() };
            return Err(ProbeError::Loader(format!(
                "LoadLibraryExW({}) failed with GetLastError={code}",
                path.display()
            )));
        }
        let proc = |name: &str| -> *const c_void {
            let mut bytes = name.as_bytes().to_vec();
            bytes.push(0);
            // SAFETY: module is a loaded, verified library; `bytes` is a
            // NUL-terminated ANSI symbol name valid for GetProcAddress.
            unsafe {
                std::mem::transmute::<windows_sys::Win32::Foundation::FARPROC, *const c_void>(
                    windows_sys::Win32::System::LibraryLoader::GetProcAddress(
                        module,
                        bytes.as_ptr(),
                    ),
                )
            }
        };
        let lib = MpvLib {
            sha256: actual,
            create: ptr_to_fn(proc("mpv_create"), "mpv_create")?,
            initialize: ptr_to_fn(proc("mpv_initialize"), "mpv_initialize")?,
            terminate_destroy: ptr_to_fn(proc("mpv_terminate_destroy"), "mpv_terminate_destroy")?,
            set_property: ptr_to_fn(proc("mpv_set_property"), "mpv_set_property")?,
            set_property_string: ptr_to_fn(
                proc("mpv_set_property_string"),
                "mpv_set_property_string",
            )?,
            get_property: ptr_to_fn(proc("mpv_get_property"), "mpv_get_property")?,
            get_property_string: ptr_to_fn(
                proc("mpv_get_property_string"),
                "mpv_get_property_string",
            )?,
            command: ptr_to_fn(proc("mpv_command"), "mpv_command")?,
            command_node_async: ptr_to_fn(
                proc("mpv_command_node_async"),
                "mpv_command_node_async",
            )?,
            observe_property: ptr_to_fn(proc("mpv_observe_property"), "mpv_observe_property")?,
            wait_event: ptr_to_fn(proc("mpv_wait_event"), "mpv_wait_event")?,
            request_log_messages: ptr_to_fn(
                proc("mpv_request_log_messages"),
                "mpv_request_log_messages",
            )?,
            error_string: ptr_to_fn(proc("mpv_error_string"), "mpv_error_string")?,
            free: ptr_to_fn(proc("mpv_free"), "mpv_free")?,
            free_node_contents: ptr_to_fn(
                proc("mpv_free_node_contents"),
                "mpv_free_node_contents",
            )?,
            client_api_version: ptr_to_fn(
                proc("mpv_client_api_version"),
                "mpv_client_api_version",
            )?,
        };
        let version = lib.client_api_version() as u64;
        if version != EXPECTED_CLIENT_API_VERSION {
            return Err(ProbeError::Loader(format!(
                "client api version {version} != expected {EXPECTED_CLIENT_API_VERSION} (2.7)"
            )));
        }
        Ok(Arc::new(lib))
    }
}

/// Each method forwards to a fn pointer resolved from the hash-verified
/// module; the trait-level `# Safety` contract on [`MpvApi`] governs every
/// `unsafe` call below.
#[allow(clippy::missing_safety_doc)]
impl MpvApi for MpvLib {
    unsafe fn create(&self) -> *mut MpvHandle {
        unsafe { (self.create)() }
    }
    unsafe fn initialize(&self, h: *mut MpvHandle) -> c_int {
        unsafe { (self.initialize)(h) }
    }
    unsafe fn terminate_destroy(&self, h: *mut MpvHandle) {
        unsafe { (self.terminate_destroy)(h) }
    }
    unsafe fn set_property_string(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        v: *const c_char,
    ) -> c_int {
        unsafe { (self.set_property_string)(h, n, v) }
    }
    unsafe fn set_property(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        format: c_int,
        data: *const c_void,
    ) -> c_int {
        unsafe { (self.set_property)(h, n, format, data) }
    }
    unsafe fn get_property_string(&self, h: *mut MpvHandle, n: *const c_char) -> *mut c_char {
        unsafe { (self.get_property_string)(h, n) }
    }
    unsafe fn get_property(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int {
        unsafe { (self.get_property)(h, n, format, data) }
    }
    unsafe fn command(&self, h: *mut MpvHandle, args: *const *const c_char) -> c_int {
        unsafe { (self.command)(h, args) }
    }
    unsafe fn command_node_async(&self, h: *mut MpvHandle, ud: u64, args: *const MpvNode) -> c_int {
        unsafe { (self.command_node_async)(h, ud, args) }
    }
    unsafe fn observe_property(
        &self,
        h: *mut MpvHandle,
        ud: u64,
        n: *const c_char,
        format: c_int,
    ) -> c_int {
        unsafe { (self.observe_property)(h, ud, n, format) }
    }
    unsafe fn wait_event(&self, h: *mut MpvHandle, timeout: f64) -> *const MpvEvent {
        unsafe { (self.wait_event)(h, timeout) }
    }
    unsafe fn request_log_messages(&self, h: *mut MpvHandle, level: *const c_char) -> c_int {
        unsafe { (self.request_log_messages)(h, level) }
    }
    unsafe fn error_string(&self, error: c_int) -> *const c_char {
        unsafe { (self.error_string)(error) }
    }
    unsafe fn free(&self, ptr: *mut c_void) {
        unsafe { (self.free)(ptr) }
    }
    unsafe fn free_node_contents(&self, node: *mut MpvNode) {
        unsafe { (self.free_node_contents)(node) }
    }
    fn client_api_version(&self) -> u64 {
        // SAFETY: pure query exported by the verified module.
        unsafe { (self.client_api_version)() as u64 }
    }
}
