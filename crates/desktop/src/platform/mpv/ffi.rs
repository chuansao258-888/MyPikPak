//! Minimal hand-written libmpv C-ABI subset (M8-R45, M8-R79).

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};

pub const MPV_FORMAT_NONE: c_int = 0;
pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;
pub const MPV_FORMAT_NODE: c_int = 6;
pub const MPV_FORMAT_NODE_ARRAY: c_int = 7;
pub const MPV_FORMAT_NODE_MAP: c_int = 8;

pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_COMMAND_REPLY: c_int = 5;
pub const MPV_EVENT_START_FILE: c_int = 6;
pub const MPV_EVENT_END_FILE: c_int = 7;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

pub const MPV_END_FILE_REASON_EOF: c_int = 0;
pub const MPV_END_FILE_REASON_STOP: c_int = 2;
pub const MPV_END_FILE_REASON_QUIT: c_int = 3;
pub const MPV_END_FILE_REASON_ERROR: c_int = 4;
pub const MPV_END_FILE_REASON_REDIRECT: c_int = 5;

pub const MPV_ERROR_LOADING_FAILED: c_int = -13;
pub const MPV_ERROR_NOTHING_TO_PLAY: c_int = -16;
pub const MPV_ERROR_UNKNOWN_FORMAT: c_int = -17;
pub const MPV_ERROR_UNSUPPORTED: c_int = -18;

/// Expected `mpv_client_api_version()` return: `MPV_MAKE_VERSION(2, 7)`.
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
    pub raw: *mut c_void,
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
pub struct MpvEventEndFile {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

#[repr(C)]
pub struct MpvEventCommand {
    pub result: MpvNode,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MpvValue {
    None,
    Flag(bool),
    Int(i64),
    Double(f64),
    String(String),
    Array(Vec<MpvValue>),
    Map(Vec<(String, MpvValue)>),
}

/// Subset of the libmpv client API; tests inject a fake implementation.
///
/// # Safety
/// Implementations must uphold libmpv `client.h` handle and pointer lifetimes:
/// handles come from `create`, `wait_event` pointers remain valid until the
/// next `wait_event` on the same handle, and `terminate_destroy` is called
/// at most once per handle after the event thread has stopped.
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
    unsafe fn error_string(&self, error: c_int) -> *const c_char;
    unsafe fn free(&self, ptr: *mut c_void);
    unsafe fn free_node_contents(&self, node: *mut MpvNode);
    fn client_api_version(&self) -> u64;
}

pub fn cstr(text: &str) -> CString {
    CString::new(text).unwrap_or_else(|_| c"".to_owned())
}

/// # Safety
/// `ptr` must be null or point to a valid NUL-terminated C string.
pub(crate) unsafe fn cstr_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: caller guarantees `ptr` is a valid NUL-terminated C string.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

pub fn describe_error(api: &dyn MpvApi, code: c_int) -> String {
    // SAFETY: mpv_error_string returns a static NUL-terminated string.
    let ptr = unsafe { api.error_string(code) };
    if ptr.is_null() {
        return format!("error {code}");
    }
    // SAFETY: pointer is a valid static C string from libmpv.
    let msg = unsafe { CStr::from_ptr(ptr) }.to_string_lossy();
    format!("{msg} ({code})")
}

/// Copies an `MpvNode` into an owned `MpvValue` while the borrowed node is valid.
pub fn node_to_value(node: &MpvNode) -> MpvValue {
    match node.format {
        MPV_FORMAT_NONE => MpvValue::None,
        // SAFETY: union field `flag` is active when `format == MPV_FORMAT_FLAG`.
        MPV_FORMAT_FLAG => MpvValue::Flag(unsafe { node.u.flag } != 0),
        // SAFETY: union field `int64` is active when `format == MPV_FORMAT_INT64`.
        MPV_FORMAT_INT64 => MpvValue::Int(unsafe { node.u.int64 }),
        // SAFETY: union field `double_` is active when `format == MPV_FORMAT_DOUBLE`.
        MPV_FORMAT_DOUBLE => MpvValue::Double(unsafe { node.u.double_ }),
        // SAFETY: union field `string` is active when `format == MPV_FORMAT_STRING`.
        MPV_FORMAT_STRING => MpvValue::String(unsafe { cstr_to_string(node.u.string) }),
        MPV_FORMAT_NODE_ARRAY => {
            // SAFETY: union field `list` is active for `MPV_FORMAT_NODE_ARRAY`.
            let list_ptr = unsafe { node.u.list };
            if list_ptr.is_null() {
                return MpvValue::Array(Vec::new());
            }
            // SAFETY: `list_ptr` points to a valid `MpvNodeList` of `num` elements.
            let list = unsafe { &*list_ptr };
            let count = list.num.max(0) as usize;
            if count == 0 || list.values.is_null() {
                return MpvValue::Array(Vec::new());
            }
            // SAFETY: `values` points to `count` contiguous `MpvNode`s.
            let items = unsafe { std::slice::from_raw_parts(list.values, count) };
            MpvValue::Array(items.iter().map(node_to_value).collect())
        }
        MPV_FORMAT_NODE_MAP => {
            // SAFETY: union field `list` is active for `MPV_FORMAT_NODE_MAP`.
            let list_ptr = unsafe { node.u.list };
            if list_ptr.is_null() {
                return MpvValue::Map(Vec::new());
            }
            // SAFETY: `list_ptr` points to a valid `MpvNodeList` with keys and values.
            let list = unsafe { &*list_ptr };
            let count = list.num.max(0) as usize;
            if count == 0 || list.values.is_null() || list.keys.is_null() {
                return MpvValue::Map(Vec::new());
            }
            // SAFETY: `keys` and `values` each point to `count` contiguous elements.
            let keys = unsafe { std::slice::from_raw_parts(list.keys, count) };
            // SAFETY: `values` points to `count` contiguous `MpvNode`s.
            let vals = unsafe { std::slice::from_raw_parts(list.values, count) };
            let pairs = keys
                .iter()
                .zip(vals.iter())
                // SAFETY: `keys` entries in `MpvNodeList` are NUL-terminated C strings.
                .map(|(k, v)| (unsafe { cstr_to_string(*k) }, node_to_value(v)))
                .collect();
            MpvValue::Map(pairs)
        }
        _ => MpvValue::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cstr_replaces_interior_nul_with_empty_literal() {
        assert_eq!(cstr("mpv").to_bytes(), b"mpv");
        assert_eq!(cstr("a\0b").to_bytes(), b"");
    }
}
