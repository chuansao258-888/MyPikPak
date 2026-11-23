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
use mypikpak_domain::{error::DomainError, transfers::PrivatePath};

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
        self.responses.lock().unwrap().push_back(response);
    }
}

impl DirectoryPicker for FakeDirectoryPicker {
    fn pick<'a>(&'a self) -> TransferFuture<'a, Option<PathBuf>> {
        let response = self
            .responses
            .lock()
            .unwrap()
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
        let mut grants = self.grants.lock().unwrap();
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
        let mut grants = self.grants.lock().unwrap();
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

    fn browse(owner: HWND) -> Option<PathBuf> {
        let initialized =
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        let title = wide("选择下载目标文件夹");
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
                        let _ = tx.send(browse(owner as HWND));
                    })
                    .map_err(|_| DomainError::FileFailed)?;
                rx.await.map_err(|_| DomainError::FileFailed)
            })
        }
    }
}
