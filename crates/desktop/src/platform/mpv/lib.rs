//! Gated libmpv-2.dll loader (M8-R45, M8-R80).
//!
//! Loads only from the executable directory using an absolute path, verifies the
//! SHA-256 against the registered digest BEFORE calling `LoadLibraryExW`, and
//! uses `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32`.

use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::ffi::{EXPECTED_CLIENT_API_VERSION, MpvApi, MpvEvent, MpvHandle, MpvNode};

pub const DLL_FILENAME: &str = "libmpv-2.dll";

/// Registered SHA-256 of `libmpv-2.dll` (zhongfly build 2026-11-24-35efcf53d5, M8-R44).
pub const REGISTERED_DLL_SHA256: &str =
    "13dec6e0f24db50e513301db4e681f59960634078d2cacf3f38355991f070d85";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MpvLoadError(pub String);

impl std::fmt::Display for MpvLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MpvLoadError {}

/// Resolves `<exe_dir>/libmpv-2.dll` strictly from the executable's directory
/// (M8-R80: no environment variables, settings, or PATH fallback).
pub fn resolve_exe_dir_dll_path(exe_path: &Path) -> Option<PathBuf> {
    if !exe_path.is_absolute() {
        return None;
    }
    exe_path.parent().map(|dir| dir.join(DLL_FILENAME))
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
    command: unsafe extern "C" fn(*mut MpvHandle, *const *const c_char) -> c_int,
    command_node_async: unsafe extern "C" fn(*mut MpvHandle, u64, *const MpvNode) -> c_int,
    observe_property: unsafe extern "C" fn(*mut MpvHandle, u64, *const c_char, c_int) -> c_int,
    wait_event: unsafe extern "C" fn(*mut MpvHandle, f64) -> *const MpvEvent,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    free: unsafe extern "C" fn(*mut c_void),
    free_node_contents: unsafe extern "C" fn(*mut MpvNode),
    client_api_version: unsafe extern "C" fn() -> u32,
}

// SAFETY: libmpv client handles are thread-safe and the module is only invoked
// through those handles after hash and API-version verification.
unsafe impl Send for MpvLib {}
// SAFETY: same as above; no mutable global state is exposed.
unsafe impl Sync for MpvLib {}

impl std::fmt::Debug for MpvLib {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MpvLib")
            .field("sha256", &self.sha256)
            .finish()
    }
}

impl MpvLib {
    pub fn load_from_current_exe() -> Result<Arc<MpvLib>, MpvLoadError> {
        let exe = std::env::current_exe()
            .map_err(|e| MpvLoadError(format!("current_exe failed: {e}")))?;
        let dll = resolve_exe_dir_dll_path(&exe)
            .ok_or_else(|| MpvLoadError("executable has no parent directory".into()))?;
        Self::load(&dll, REGISTERED_DLL_SHA256)
    }

    pub fn load(path: &Path, expected_sha256: &str) -> Result<Arc<MpvLib>, MpvLoadError> {
        if !path.is_absolute() {
            return Err(MpvLoadError(
                "dll path must be absolute (M8-R80)".to_string(),
            ));
        }
        let actual = sha256_hex_of_file(path)?;
        if !actual.eq_ignore_ascii_case(expected_sha256) {
            return Err(MpvLoadError(format!(
                "dll sha256 mismatch: got {actual}, expected {expected_sha256}"
            )));
        }
        #[cfg(windows)]
        {
            Self::load_windows(path, actual)
        }
        #[cfg(not(windows))]
        {
            let _ = actual;
            Err(MpvLoadError("libmpv loader is Windows-only".to_string()))
        }
    }

    #[cfg(windows)]
    fn load_windows(path: &Path, actual_sha256: String) -> Result<Arc<MpvLib>, MpvLoadError> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{FARPROC, FreeLibrary, GetLastError, HMODULE};
        use windows_sys::Win32::System::LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
            LoadLibraryExW,
        };

        struct ModuleGuard(HMODULE);

        impl Drop for ModuleGuard {
            fn drop(&mut self) {
                // SAFETY: the handle came from `LoadLibraryExW`; `disarm`
                // forgets the guard once ownership moves into `MpvLib`.
                unsafe { FreeLibrary(self.0) };
            }
        }

        impl ModuleGuard {
            fn disarm(self) {
                std::mem::forget(self);
            }
        }

        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        // SAFETY: `wide` is a NUL-terminated UTF-16 path verified by SHA-256 above.
        let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), flags) };
        if module.is_null() {
            // SAFETY: GetLastError is always safe to call on the current thread.
            let code = unsafe { GetLastError() };
            return Err(MpvLoadError(format!(
                "LoadLibraryExW failed with GetLastError={code}"
            )));
        }
        let guard = ModuleGuard(module);

        let proc = |name: &str| -> *const c_void {
            let mut bytes = name.as_bytes().to_vec();
            bytes.push(0);
            // SAFETY: `module` is a loaded library and `bytes` is NUL-terminated.
            unsafe {
                std::mem::transmute::<FARPROC, *const c_void>(GetProcAddress(
                    module,
                    bytes.as_ptr(),
                ))
            }
        };

        let lib = MpvLib {
            sha256: actual_sha256,
            create: ptr_to_fn(proc("mpv_create"), "mpv_create")?,
            initialize: ptr_to_fn(proc("mpv_initialize"), "mpv_initialize")?,
            terminate_destroy: ptr_to_fn(proc("mpv_terminate_destroy"), "mpv_terminate_destroy")?,
            set_property: ptr_to_fn(proc("mpv_set_property"), "mpv_set_property")?,
            set_property_string: ptr_to_fn(
                proc("mpv_set_property_string"),
                "mpv_set_property_string",
            )?,
            command: ptr_to_fn(proc("mpv_command"), "mpv_command")?,
            command_node_async: ptr_to_fn(
                proc("mpv_command_node_async"),
                "mpv_command_node_async",
            )?,
            observe_property: ptr_to_fn(proc("mpv_observe_property"), "mpv_observe_property")?,
            wait_event: ptr_to_fn(proc("mpv_wait_event"), "mpv_wait_event")?,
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
        let version = lib.client_api_version();
        if version != EXPECTED_CLIENT_API_VERSION {
            return Err(MpvLoadError(format!(
                "client api version {version} != expected {EXPECTED_CLIENT_API_VERSION}"
            )));
        }
        guard.disarm();
        Ok(Arc::new(lib))
    }
}

#[cfg(windows)]
fn ptr_to_fn<T: Copy>(ptr: *const c_void, symbol: &str) -> Result<T, MpvLoadError> {
    if ptr.is_null() {
        return Err(MpvLoadError(format!("missing symbol {symbol}")));
    }
    // SAFETY: `ptr` is a non-null `GetProcAddress` result matching `T`.
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

#[allow(clippy::missing_safety_doc)]
impl MpvApi for MpvLib {
    unsafe fn create(&self) -> *mut MpvHandle {
        // SAFETY: forwarded to verified `mpv_create` symbol.
        unsafe { (self.create)() }
    }
    unsafe fn initialize(&self, h: *mut MpvHandle) -> c_int {
        // SAFETY: forwarded to verified `mpv_initialize` symbol.
        unsafe { (self.initialize)(h) }
    }
    unsafe fn terminate_destroy(&self, h: *mut MpvHandle) {
        // SAFETY: forwarded to verified `mpv_terminate_destroy` symbol.
        unsafe { (self.terminate_destroy)(h) }
    }
    unsafe fn set_property_string(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        v: *const c_char,
    ) -> c_int {
        // SAFETY: forwarded to verified `mpv_set_property_string` symbol.
        unsafe { (self.set_property_string)(h, n, v) }
    }
    unsafe fn set_property(
        &self,
        h: *mut MpvHandle,
        n: *const c_char,
        format: c_int,
        data: *const c_void,
    ) -> c_int {
        // SAFETY: forwarded to verified `mpv_set_property` symbol.
        unsafe { (self.set_property)(h, n, format, data) }
    }
    unsafe fn command(&self, h: *mut MpvHandle, args: *const *const c_char) -> c_int {
        // SAFETY: forwarded to verified `mpv_command` symbol.
        unsafe { (self.command)(h, args) }
    }
    unsafe fn command_node_async(&self, h: *mut MpvHandle, ud: u64, args: *const MpvNode) -> c_int {
        // SAFETY: forwarded to verified `mpv_command_node_async` symbol.
        unsafe { (self.command_node_async)(h, ud, args) }
    }
    unsafe fn observe_property(
        &self,
        h: *mut MpvHandle,
        ud: u64,
        n: *const c_char,
        format: c_int,
    ) -> c_int {
        // SAFETY: forwarded to verified `mpv_observe_property` symbol.
        unsafe { (self.observe_property)(h, ud, n, format) }
    }
    unsafe fn wait_event(&self, h: *mut MpvHandle, timeout: f64) -> *const MpvEvent {
        // SAFETY: forwarded to verified `mpv_wait_event` symbol.
        unsafe { (self.wait_event)(h, timeout) }
    }
    unsafe fn error_string(&self, error: c_int) -> *const c_char {
        // SAFETY: forwarded to verified `mpv_error_string` symbol.
        unsafe { (self.error_string)(error) }
    }
    unsafe fn free(&self, ptr: *mut c_void) {
        // SAFETY: forwarded to verified `mpv_free` symbol.
        unsafe { (self.free)(ptr) }
    }
    unsafe fn free_node_contents(&self, node: *mut MpvNode) {
        // SAFETY: forwarded to verified `mpv_free_node_contents` symbol.
        unsafe { (self.free_node_contents)(node) }
    }
    fn client_api_version(&self) -> u64 {
        // SAFETY: pure query exported by the verified module.
        unsafe { (self.client_api_version)() as u64 }
    }
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffered: usize,
    total_len: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buffer: [0u8; 64],
            buffered: 0,
            total_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len += data.len() as u64;
        if self.buffered > 0 {
            let take = std::cmp::min(64 - self.buffered, data.len());
            self.buffer[self.buffered..self.buffered + take].copy_from_slice(&data[..take]);
            self.buffered += take;
            data = &data[take..];
            if self.buffered == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffered = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffered = data.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let tmp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            (h, g, f, e) = (g, f, e, d.wrapping_add(tmp1));
            (d, c, b) = (c, b, a);
            a = tmp1.wrapping_add(s0.wrapping_add(maj));
        }
        for (state, v) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *state = state.wrapping_add(v);
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len * 8;
        let zeros = if self.buffered < 56 {
            55 - self.buffered
        } else {
            119 - self.buffered
        };
        let saved = self.total_len;
        self.update(&[0x80]);
        self.update(&vec![0u8; zeros]);
        self.update(&bit_len.to_be_bytes());
        self.total_len = saved;
        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

pub fn sha256_hex_of_file(path: &Path) -> Result<String, MpvLoadError> {
    use std::io::Read;
    let mut file =
        std::fs::File::open(path).map_err(|e| MpvLoadError(format!("cannot open dll: {e}")))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| MpvLoadError(format!("cannot read dll: {e}")))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    Ok(out)
}
