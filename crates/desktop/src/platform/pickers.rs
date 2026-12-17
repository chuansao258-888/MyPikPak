use std::{
    collections::{HashMap, VecDeque, hash_map::RandomState},
    hash::{BuildHasher, Hasher},
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use mypikpak_core::transfers::{
    Destination,
    ports::{Clock, TransferFuture},
};
use mypikpak_domain::{cloud::CloudTaskKind, error::DomainError, transfers::PrivatePath};

/// Grants live only in Rust memory for this long; they never encode a path.
pub const DESTINATION_GRANT_TTL_MS: u64 = 1_800_000;

pub trait DirectoryPicker: Send + Sync {
    /// `None` means the user cancelled the native dialog.
    fn pick<'a>(&'a self) -> TransferFuture<'a, Option<PathBuf>>;
}

#[derive(Clone)]
pub enum FakePick {
    Cancel,
    Path(PathBuf),
    Fail(DomainError),
}

pub struct FakeDirectoryPicker {
    responses: Mutex<VecDeque<FakePick>>,
    fallback: FakePick,
}

impl FakeDirectoryPicker {
    pub fn new(fallback: FakePick) -> Self {
        Self {
            responses: Mutex::new(VecDeque::new()),
            fallback,
        }
    }

    pub fn push(&self, response: FakePick) {
        mypikpak_core::sync::lock(&self.responses).push_back(response);
    }
}

impl DirectoryPicker for FakeDirectoryPicker {
    fn pick<'a>(&'a self) -> TransferFuture<'a, Option<PathBuf>> {
        let response = mypikpak_core::sync::lock(&self.responses)
            .pop_front()
            .unwrap_or_else(|| self.fallback.clone());
        Box::pin(async move {
            match response {
                FakePick::Cancel => Ok(None),
                FakePick::Path(path) => Ok(Some(path)),
                FakePick::Fail(error) => Err(error),
            }
        })
    }
}

struct Grant {
    path: PathBuf,
    label: String,
    key: String,
    window: String,
    session: String,
    expires_at_ms: u64,
}

pub struct DestinationRegistry {
    clock: std::sync::Arc<dyn Clock>,
    grants: Mutex<HashMap<String, Grant>>,
    counter: AtomicU64,
}

impl DestinationRegistry {
    pub fn new(clock: std::sync::Arc<dyn Clock>) -> Self {
        Self {
            clock,
            grants: Mutex::new(HashMap::new()),
            counter: AtomicU64::new(0),
        }
    }

    pub fn issue(&self, window: &str, session: &str, path: PathBuf, label: String) -> String {
        let now = self.clock.now_ms();
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        grants.retain(|_, grant| grant.expires_at_ms > now);
        let seq = self.counter.fetch_add(1, Ordering::Relaxed);
        let token = random_token(&path.to_string_lossy(), session, seq);
        let key = path.to_string_lossy().replace('/', "\\").to_lowercase();
        grants.insert(
            token.clone(),
            Grant {
                path,
                label,
                key,
                window: window.to_owned(),
                session: session.to_owned(),
                expires_at_ms: now + DESTINATION_GRANT_TTL_MS,
            },
        );
        token
    }

    pub fn resolve(
        &self,
        token: &str,
        window: &str,
        session: &str,
    ) -> Result<Destination, DomainError> {
        let now = self.clock.now_ms();
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        let grant = grants
            .get(token)
            .ok_or(DomainError::DestinationUnavailable)?;
        if grant.expires_at_ms <= now {
            grants.remove(token);
            return Err(DomainError::DestinationUnavailable);
        }
        if grant.window != window || grant.session != session {
            return Err(DomainError::DestinationUnavailable);
        }
        Ok(Destination {
            label: grant.label.clone(),
            path: PrivatePath(grant.path.to_string_lossy().into_owned()),
            key: grant.key.clone(),
        })
    }
}

/// One-shot in-memory grants for native torrents and clipboard magnets.
/// Tokens never encode the underlying text; both expire with the window session.
pub const CLOUD_GRANT_TTL_MS: u64 = 1_800_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedCloudGrant {
    Torrent { display_name: String },
    Magnet { text: String },
    Link { kind: CloudTaskKind, text: String },
}

struct CloudGrant {
    value: ResolvedCloudGrant,
    window: String,
    session: String,
    expires_at_ms: u64,
}

pub struct CloudGrants {
    clock: std::sync::Arc<dyn Clock>,
    grants: Mutex<HashMap<String, CloudGrant>>,
    counter: AtomicU64,
}

impl CloudGrants {
    pub fn new(clock: std::sync::Arc<dyn Clock>) -> Self {
        Self {
            clock,
            grants: Mutex::new(HashMap::new()),
            counter: AtomicU64::new(0),
        }
    }

    fn issue(&self, window: &str, session: &str, value: ResolvedCloudGrant) -> String {
        let now = self.clock.now_ms();
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        grants.retain(|_, grant| grant.expires_at_ms > now);
        let seq = self.counter.fetch_add(1, Ordering::Relaxed);
        let token = random_token("cloud-grant", session, seq);
        grants.insert(
            token.clone(),
            CloudGrant {
                value,
                window: window.to_owned(),
                session: session.to_owned(),
                expires_at_ms: now + CLOUD_GRANT_TTL_MS,
            },
        );
        token
    }

    pub fn issue_torrent(&self, window: &str, session: &str, display_name: String) -> String {
        self.issue(
            window,
            session,
            ResolvedCloudGrant::Torrent { display_name },
        )
    }

    pub fn issue_magnet(&self, window: &str, session: &str, text: String) -> String {
        self.issue(window, session, ResolvedCloudGrant::Magnet { text })
    }

    pub fn issue_link(
        &self,
        window: &str,
        session: &str,
        kind: CloudTaskKind,
        text: String,
    ) -> String {
        self.issue(window, session, ResolvedCloudGrant::Link { kind, text })
    }

    pub fn resolve(
        &self,
        token: &str,
        window: &str,
        session: &str,
    ) -> Result<ResolvedCloudGrant, DomainError> {
        let now = self.clock.now_ms();
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        let reject = |reason: &str| {
            crate::platform::diag::log_event(
                crate::platform::diag::LogLevel::Warn,
                "cloud",
                &crate::platform::diag::DiagEvent {
                    op: "cloud.grant",
                    code: "rejected",
                    elapsed_ms: None,
                    fields: &[("reason", reason)],
                },
            );
            DomainError::InvalidInput
        };
        let Some(grant) = grants.get(token) else {
            return Err(reject("unknown"));
        };
        if grant.expires_at_ms <= now {
            grants.remove(token);
            return Err(reject("expired"));
        }
        if grant.window != window || grant.session != session {
            return Err(reject(if grant.window != window {
                "window"
            } else {
                "session"
            }));
        }
        Ok(grant.value.clone())
    }
}

fn random_token(path: &str, session: &str, seq: u64) -> String {
    let mut token = String::new();
    for salt in [0x1f_u8, 0x7a] {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write(path.as_bytes());
        hasher.write(session.as_bytes());
        hasher.write_u64(seq);
        hasher.write_u8(salt);
        token.push_str(&format!("{:016x}", hasher.finish()));
    }
    token
}

/// Windows "Downloads" known folder with a safe display label (no full path).
#[cfg(windows)]
pub fn default_download_directory() -> Result<(PathBuf, String), DomainError> {
    use windows_sys::Win32::{
        Foundation::S_OK,
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath},
    };
    let mut raw = std::ptr::null_mut::<u16>();
    let status =
        unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, 0, std::ptr::null_mut(), &mut raw) };
    if status != S_OK || raw.is_null() {
        return Err(DomainError::DestinationUnavailable);
    }
    let mut len = 0usize;
    while unsafe { *raw.add(len) } != 0 {
        len += 1;
    }
    let path = PathBuf::from(String::from_utf16_lossy(unsafe {
        std::slice::from_raw_parts(raw, len)
    }));
    unsafe { CoTaskMemFree(raw.cast()) };
    Ok((path, "下载".into()))
}

#[cfg(not(windows))]
pub fn default_download_directory() -> Result<(PathBuf, String), DomainError> {
    Err(DomainError::DestinationUnavailable)
}

#[cfg(windows)]
pub use windows_picker::WindowsDirectoryPicker;

#[cfg(windows)]
pub(crate) use windows_picker::{pick_torrent, pick_upload_paths};

#[cfg(windows)]
mod windows_picker {
    use super::*;
    use tauri::Manager;
    use windows_sys::Win32::{
        Foundation::HWND,
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::Shell::{
            BIF_EDITBOX, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, ILFree,
            SHBrowseForFolderW, SHGetPathFromIDListW,
        },
    };

    /// Opens the native folder browse dialog on the host main thread.
    /// windows-sys 0.61 exposes no COM interface methods, so the plan's
    /// IFileOpenDialog is realized with SHBrowseForFolderW (verified pre-implementation).
    pub struct WindowsDirectoryPicker<R: tauri::Runtime = tauri::Wry> {
        handle: tauri::AppHandle<R>,
    }

    impl<R: tauri::Runtime> WindowsDirectoryPicker<R> {
        pub fn new(handle: tauri::AppHandle<R>) -> Self {
            Self { handle }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn browse(owner: HWND, prompt: &str) -> Option<PathBuf> {
        let initialized =
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        let title = wide(prompt);
        let info = BROWSEINFOW {
            hwndOwner: owner,
            lpszTitle: title.as_ptr(),
            ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
            ..Default::default()
        };
        let pidl = unsafe { SHBrowseForFolderW(&info) };
        let result = if pidl.is_null() {
            None
        } else {
            let mut buffer = [0u16; 32_768];
            let ok = unsafe { SHGetPathFromIDListW(pidl, buffer.as_mut_ptr()) };
            let path = if ok != 0 {
                let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
                Some(PathBuf::from(String::from_utf16_lossy(&buffer[..len])))
            } else {
                None
            };
            unsafe { ILFree(pidl) };
            path
        };
        // S_OK/S_FALSE both require a balancing CoUninitialize; RPC_E_CHANGED_MODE does not.
        if initialized >= 0 {
            unsafe { CoUninitialize() };
        }
        result
    }

    impl<R: tauri::Runtime> DirectoryPicker for WindowsDirectoryPicker<R> {
        fn pick<'a>(&'a self) -> TransferFuture<'a, Option<PathBuf>> {
            Box::pin(async move {
                let window = self
                    .handle
                    .get_webview_window("workspace")
                    .ok_or(DomainError::FileFailed)?;
                // HWND is a raw pointer (!Send); cross the thread boundary as usize.
                let owner = window.hwnd().map_err(|_| DomainError::FileFailed)?.0 as usize;
                let (tx, rx) = tokio::sync::oneshot::channel();
                window
                    .run_on_main_thread(move || {
                        let _ = tx.send(browse(owner as HWND, "选择下载目标文件夹"));
                    })
                    .map_err(|_| DomainError::FileFailed)?;
                rx.await.map_err(|_| DomainError::FileFailed)
            })
        }
    }

    // OPENFILENAMEW layout with reserved fields for the current desktop ABI.
    #[repr(C)]
    struct OpenFileName {
        size: u32,
        owner: HWND,
        instance: *mut std::ffi::c_void,
        filter: *const u16,
        custom_filter: *mut u16,
        max_custom_filter: u32,
        filter_index: u32,
        file: *mut u16,
        max_file: u32,
        file_title: *mut u16,
        max_file_title: u32,
        initial_directory: *const u16,
        title: *const u16,
        flags: u32,
        file_offset: u16,
        extension_offset: u16,
        default_extension: *const u16,
        custom_data: isize,
        hook: Option<unsafe extern "system" fn(HWND, u32, usize, isize) -> usize>,
        template: *const u16,
        reserved: *mut std::ffi::c_void,
        reserved_flags: u32,
        extended_flags: u32,
    }

    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn GetOpenFileNameW(parameters: *mut OpenFileName) -> i32;
        fn CommDlgExtendedError() -> u32;
    }

    fn browse_files(owner: HWND) -> Result<Vec<PathBuf>, DomainError> {
        use std::os::windows::ffi::OsStringExt;

        const EXPLORER: u32 = 0x0008_0000;
        const ALLOW_MULTISELECT: u32 = 0x0000_0200;
        const FILE_MUST_EXIST: u32 = 0x0000_1000;
        const NO_DEREFERENCE_LINKS: u32 = 0x0010_0000;
        const NO_CHANGE_DIR: u32 = 0x0000_0008;
        const DONT_ADD_TO_RECENT: u32 = 0x0200_0000;
        const BUFFER_TOO_SMALL: u32 = 0x3003;
        let mut buffer = vec![0_u16; 1 << 20];
        let title = wide("选择上传文件");
        let mut options: OpenFileName = unsafe { std::mem::zeroed() };
        options.size = std::mem::size_of::<OpenFileName>() as u32;
        options.owner = owner;
        options.title = title.as_ptr();
        options.file = buffer.as_mut_ptr();
        options.max_file = buffer.len() as u32;
        options.flags = EXPLORER
            | ALLOW_MULTISELECT
            | FILE_MUST_EXIST
            | NO_DEREFERENCE_LINKS
            | NO_CHANGE_DIR
            | DONT_ADD_TO_RECENT;
        // The dialog fills the caller-owned UTF-16 buffer before returning.
        if unsafe { GetOpenFileNameW(&mut options) } == 0 {
            return match unsafe { CommDlgExtendedError() } {
                0 => Ok(Vec::new()),
                BUFFER_TOO_SMALL => Err(DomainError::UploadLimitExceeded),
                _ => Err(DomainError::SourceUnreadable),
            };
        }
        let mut parts = buffer
            .split(|unit| *unit == 0)
            .take_while(|part| !part.is_empty());
        let first = parts.next().ok_or(DomainError::SourceUnreadable)?;
        let root = PathBuf::from(std::ffi::OsString::from_wide(first));
        let files: Vec<_> = parts
            .map(|part| root.join(std::ffi::OsString::from_wide(part)))
            .collect();
        Ok(if files.is_empty() { vec![root] } else { files })
    }

    pub(crate) async fn pick_upload_paths<R: tauri::Runtime>(
        window: &tauri::WebviewWindow<R>,
        folder: bool,
    ) -> Result<Vec<PathBuf>, DomainError> {
        let owner = window.hwnd().map_err(|_| DomainError::SourceUnreadable)?.0 as usize;
        let (tx, rx) = tokio::sync::oneshot::channel();
        window
            .run_on_main_thread(move || {
                let paths = if folder {
                    Ok(browse(owner as HWND, "选择上传文件夹")
                        .into_iter()
                        .collect())
                } else {
                    browse_files(owner as HWND)
                };
                let _ = tx.send(paths);
            })
            .map_err(|_| DomainError::SourceUnreadable)?;
        rx.await.map_err(|_| DomainError::SourceUnreadable)?
    }

    fn browse_torrent(owner: HWND) -> Result<Option<PathBuf>, DomainError> {
        const EXPLORER: u32 = 0x0008_0000;
        const FILE_MUST_EXIST: u32 = 0x0000_1000;
        const NO_DEREFERENCE_LINKS: u32 = 0x0010_0000;
        const NO_CHANGE_DIR: u32 = 0x0000_0008;
        const DONT_ADD_TO_RECENT: u32 = 0x0200_0000;
        let mut buffer = vec![0_u16; 32_768];
        let title = wide("选择 Torrent 文件");
        let mut filter: Vec<u16> = Vec::new();
        for part in [
            "Torrent 文件 (*.torrent)",
            "*.torrent",
            "所有文件 (*.*)",
            "*.*",
        ] {
            filter.extend(wide(part));
        }
        filter.push(0);
        let mut options: OpenFileName = unsafe { std::mem::zeroed() };
        options.size = std::mem::size_of::<OpenFileName>() as u32;
        options.owner = owner;
        options.filter = filter.as_ptr();
        options.filter_index = 1;
        options.title = title.as_ptr();
        options.file = buffer.as_mut_ptr();
        options.max_file = buffer.len() as u32;
        options.flags =
            EXPLORER | FILE_MUST_EXIST | NO_DEREFERENCE_LINKS | NO_CHANGE_DIR | DONT_ADD_TO_RECENT;
        if unsafe { GetOpenFileNameW(&mut options) } == 0 {
            return match unsafe { CommDlgExtendedError() } {
                0 => Ok(None),
                _ => Err(DomainError::SourceUnreadable),
            };
        }
        let len = buffer.iter().position(|&unit| unit == 0).unwrap_or(0);
        if len == 0 {
            return Err(DomainError::SourceUnreadable);
        }
        let path = PathBuf::from(String::from_utf16_lossy(&buffer[..len]));
        if !path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("torrent"))
        {
            return Err(DomainError::InvalidInput);
        }
        Ok(Some(path))
    }

    pub(crate) async fn pick_torrent<R: tauri::Runtime>(
        window: &tauri::WebviewWindow<R>,
    ) -> Result<Option<PathBuf>, DomainError> {
        let owner = window.hwnd().map_err(|_| DomainError::SourceUnreadable)?.0 as usize;
        let (tx, rx) = tokio::sync::oneshot::channel();
        window
            .run_on_main_thread(move || {
                let _ = tx.send(browse_torrent(owner as HWND));
            })
            .map_err(|_| DomainError::SourceUnreadable)?;
        rx.await.map_err(|_| DomainError::SourceUnreadable)?
    }
}

#[cfg(not(windows))]
pub(crate) async fn pick_torrent<R: tauri::Runtime>(
    _: &tauri::WebviewWindow<R>,
) -> Result<Option<PathBuf>, DomainError> {
    Err(DomainError::UnsupportedCapability)
}
