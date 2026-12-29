use std::{
    collections::{HashMap, VecDeque},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use mypikpak_core::cloud::torrent::{TORRENT_MAX_BYTES, TorrentParseError, torrent_to_magnet};
use mypikpak_core::transfers::{
    Destination,
    ports::{Clock, TransferFuture},
};
use mypikpak_domain::{cloud::CloudTaskKind, error::DomainError, transfers::PrivatePath};

/// Grants live only in Rust memory for this long; they never encode a path.
pub use crate::limits::DESTINATION_GRANT_TTL_MS;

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
pub use crate::limits::CLOUD_GRANT_TTL_MS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedCloudGrant {
    Torrent {
        display_name: String,
        magnet: String,
    },
    Magnet {
        text: String,
    },
    Link {
        kind: CloudTaskKind,
        text: String,
    },
}

struct ScopedGrant<T> {
    value: T,
    window: String,
    session: String,
    expires_at_ms: u64,
}

/// Memory-only grant store bound to a window label, session and TTL.
/// Shared by `CloudGrants` and `ClipShareGrants` so grant enforcement stays
/// in one place.
pub(crate) struct ScopedGrantStore<T> {
    prefix: &'static str,
    diag_scope: &'static str,
    diag_op: &'static str,
    grants: Mutex<HashMap<String, ScopedGrant<T>>>,
    counter: AtomicU64,
}

impl<T> ScopedGrantStore<T> {
    pub(crate) fn new(
        prefix: &'static str,
        diag_scope: &'static str,
        diag_op: &'static str,
    ) -> Self {
        Self {
            prefix,
            diag_scope,
            diag_op,
            grants: Mutex::new(HashMap::new()),
            counter: AtomicU64::new(0),
        }
    }

    pub(crate) fn issue(&self, window: &str, session: &str, value: T, now_ms: u64) -> String {
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        grants.retain(|_, grant| grant.expires_at_ms > now_ms);
        let seq = self.counter.fetch_add(1, Ordering::Relaxed);
        let token = random_token(self.prefix, session, seq);
        grants.insert(
            token.clone(),
            ScopedGrant {
                value,
                window: window.to_owned(),
                session: session.to_owned(),
                expires_at_ms: now_ms.saturating_add(CLOUD_GRANT_TTL_MS),
            },
        );
        token
    }

    pub(crate) fn resolve(
        &self,
        token: &str,
        window: &str,
        session: &str,
        now_ms: u64,
    ) -> Result<T, DomainError>
    where
        T: Clone,
    {
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        let reject = |reason: &str| {
            crate::platform::diag::log_event(
                crate::platform::diag::LogLevel::Warn,
                self.diag_scope,
                &crate::platform::diag::DiagEvent {
                    op: self.diag_op,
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
        if grant.expires_at_ms <= now_ms {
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

    pub(crate) fn update(
        &self,
        token: &str,
        window: &str,
        session: &str,
        now_ms: u64,
        update: impl FnOnce(&mut T),
    ) {
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        if let Some(grant) = grants.get_mut(token)
            && grant.expires_at_ms > now_ms
            && grant.window == window
            && grant.session == session
        {
            update(&mut grant.value);
        }
    }
}

pub struct CloudGrants {
    clock: std::sync::Arc<dyn Clock>,
    store: ScopedGrantStore<ResolvedCloudGrant>,
}

impl CloudGrants {
    pub fn new(clock: std::sync::Arc<dyn Clock>) -> Self {
        Self {
            clock,
            store: ScopedGrantStore::new("cloud-grant", "cloud", "cloud.grant"),
        }
    }

    fn issue(&self, window: &str, session: &str, value: ResolvedCloudGrant) -> String {
        self.store
            .issue(window, session, value, self.clock.now_ms())
    }

    pub fn issue_torrent(
        &self,
        window: &str,
        session: &str,
        display_name: String,
        magnet: String,
    ) -> String {
        self.issue(
            window,
            session,
            ResolvedCloudGrant::Torrent {
                display_name,
                magnet,
            },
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
        self.store
            .resolve(token, window, session, self.clock.now_ms())
    }
}

fn random_token(path: &str, session: &str, seq: u64) -> String {
    let mut token = String::with_capacity(32);
    let seq = seq.to_le_bytes();
    for salt in [0x1f_u8, 0x7a] {
        token.push_str(&crate::platform::clock::random_hash_tag(
            &[path.as_bytes(), session.as_bytes(), &seq],
            salt,
        ));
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

    pub(crate) async fn pick_upload_paths<R: tauri::Runtime>(
        window: &tauri::WebviewWindow<R>,
        folder: bool,
    ) -> Result<Vec<PathBuf>, DomainError> {
        let error_class = crate::platform::file_dialog::DialogErrorClass::Upload;
        if folder {
            let picked = crate::platform::file_dialog::show(window, error_class, |owner| {
                browse(owner, "选择上传文件夹")
            })
            .await?;
            return Ok(picked.into_iter().collect());
        }
        crate::platform::file_dialog::open_files(
            window,
            crate::platform::file_dialog::OpenFileDialog {
                title: "选择上传文件",
                filter: &[],
                allow_multiple: true,
                error_class,
            },
        )
        .await
    }

    pub(crate) async fn pick_torrent<R: tauri::Runtime>(
        window: &tauri::WebviewWindow<R>,
    ) -> Result<Option<PathBuf>, DomainError> {
        let mut paths = crate::platform::file_dialog::open_files(
            window,
            crate::platform::file_dialog::OpenFileDialog {
                title: "选择 Torrent 文件",
                filter: &[
                    ("Torrent 文件 (*.torrent)", "*.torrent"),
                    ("所有文件 (*.*)", "*.*"),
                ],
                allow_multiple: false,
                error_class: crate::platform::file_dialog::DialogErrorClass::Torrent,
            },
        )
        .await?;
        Ok(paths.pop())
    }
}

#[cfg(not(windows))]
pub(crate) async fn pick_torrent<R: tauri::Runtime>(
    _: &tauri::WebviewWindow<R>,
) -> Result<Option<PathBuf>, DomainError> {
    Err(DomainError::UnsupportedCapability)
}

/// LC-36 (b): reads a picked `.torrent` file (<= 10 MiB) and extracts its v1
/// `info` hash magnet without returning any filesystem path to IPC callers.
pub fn load_torrent_grant_from_path(path: &Path) -> Result<(String, String), DomainError> {
    let display_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .ok_or(DomainError::TorrentInvalid)?;
    let file = std::fs::File::open(path).map_err(|_| DomainError::TorrentInvalid)?;
    let meta = file.metadata().map_err(|_| DomainError::TorrentInvalid)?;
    if meta.len() > TORRENT_MAX_BYTES as u64 {
        return Err(DomainError::TorrentTooLarge);
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    file.take((TORRENT_MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| DomainError::TorrentInvalid)?;
    if bytes.len() > TORRENT_MAX_BYTES {
        return Err(DomainError::TorrentTooLarge);
    }
    let magnet = torrent_to_magnet(&bytes, super::upload_fs::sha1_block)
        .map_err(TorrentParseError::into_domain_error)?;
    Ok((display_name, magnet))
}
