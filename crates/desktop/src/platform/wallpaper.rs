use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use mypikpak_core::settings::{PickedWallpaper, SettingsFuture, WallpaperStore};
use mypikpak_domain::error::DomainError;

pub const MAX_WALLPAPER_BYTES: u64 = 20 * 1024 * 1024;
const ALLOWED_EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
const WALLPAPERS_DIR: &str = "wallpapers";

pub type WallpaperPicker = Arc<dyn Fn() -> SettingsFuture<'static, Option<PathBuf>> + Send + Sync>;

pub struct WindowsWallpaperStore {
    root_dir: PathBuf,
    picker: WallpaperPicker,
    uncommitted: Mutex<Option<String>>,
    committed: Mutex<HashSet<String>>,
}

impl WindowsWallpaperStore {
    pub fn new(data_dir: PathBuf, picker: WallpaperPicker) -> Self {
        Self {
            root_dir: data_dir.join(WALLPAPERS_DIR),
            picker,
            uncommitted: Mutex::new(None),
            committed: Mutex::new(HashSet::new()),
        }
    }

    pub fn with_disabled_picker(data_dir: PathBuf) -> Self {
        Self::new(data_dir, Arc::new(|| Box::pin(async { Ok(None) })))
    }

    pub fn mark_committed(&self, token: &str) {
        mypikpak_core::sync::lock(&self.committed).insert(token.to_owned());
        let mut pending = mypikpak_core::sync::lock(&self.uncommitted);
        if pending.as_deref() == Some(token) {
            *pending = None;
        }
    }

    pub fn import_from_path(&self, source: &Path) -> Result<PickedWallpaper, DomainError> {
        import_from_path_sync(&self.root_dir, source)
    }

    pub fn read_by_token(
        &self,
        token: &str,
    ) -> Result<Option<(Vec<u8>, &'static str)>, DomainError> {
        read_by_token_sync(&self.root_dir, token)
    }

    pub async fn read_by_token_async(
        &self,
        token: &str,
    ) -> Result<Option<(Vec<u8>, &'static str)>, DomainError> {
        let root_dir = self.root_dir.clone();
        let token = token.to_owned();
        tokio::task::spawn_blocking(move || read_by_token_sync(&root_dir, &token))
            .await
            .map_err(|_| DomainError::StorageFailed)?
    }

    pub fn prune_unreferenced(&self, keep_tokens: &[String]) {
        let mut keep: HashSet<String> = keep_tokens.iter().cloned().collect();
        if let Some(pending) = mypikpak_core::sync::lock(&self.uncommitted).clone() {
            keep.insert(pending);
        }
        for token in keep_tokens {
            mypikpak_core::sync::lock(&self.committed).insert(token.clone());
        }
        let Ok(entries) = fs::read_dir(&self.root_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if file_name.starts_with(".tmp-") {
                let _ = fs::remove_file(&path);
                continue;
            }
            let Some(ext) = path
                .extension()
                .and_then(|s| s.to_str())
                .map(str::to_ascii_lowercase)
            else {
                continue;
            };
            if !ALLOWED_EXTENSIONS.contains(&ext.as_str()) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if is_generated_token(stem) && !keep.contains(stem) {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

impl WallpaperStore for WindowsWallpaperStore {
    fn import_picked(&self) -> SettingsFuture<'_, Option<PickedWallpaper>> {
        Box::pin(async move {
            let Some(source) = (self.picker)().await? else {
                return Ok(None);
            };
            let root_dir = self.root_dir.clone();
            let picked =
                tokio::task::spawn_blocking(move || import_from_path_sync(&root_dir, &source))
                    .await
                    .map_err(|_| DomainError::StorageFailed)??;

            let previous = {
                let mut pending = mypikpak_core::sync::lock(&self.uncommitted);
                let prev = pending.take();
                *pending = Some(picked.token.clone());
                prev
            };
            if let Some(old_token) = previous
                && !mypikpak_core::sync::lock(&self.committed).contains(&old_token)
            {
                let root_dir = self.root_dir.clone();
                let _ =
                    tokio::task::spawn_blocking(move || discard_sync(&root_dir, &old_token)).await;
            }
            Ok(Some(picked))
        })
    }

    fn resolve<'a>(&'a self, token: &'a str) -> SettingsFuture<'a, Option<String>> {
        Box::pin(async move {
            Ok(self
                .read_by_token_async(token)
                .await?
                .map(|(_, mime)| mime.to_owned()))
        })
    }

    fn discard<'a>(&'a self, token: &'a str) -> SettingsFuture<'a, ()> {
        Box::pin(async move {
            mypikpak_core::sync::lock(&self.committed).remove(token);
            let root_dir = self.root_dir.clone();
            let token = token.to_owned();
            let _ = tokio::task::spawn_blocking(move || discard_sync(&root_dir, &token)).await;
            Ok(())
        })
    }
}

fn import_from_path_sync(root_dir: &Path, source: &Path) -> Result<PickedWallpaper, DomainError> {
    if !source.is_file() {
        return Err(DomainError::InvalidInput);
    }
    let ext = validated_extension(source)?;
    let metadata = fs::metadata(source).map_err(|_| DomainError::InvalidInput)?;
    if metadata.len() == 0 || metadata.len() > MAX_WALLPAPER_BYTES {
        return Err(DomainError::InvalidInput);
    }

    let mut file = fs::File::open(source).map_err(|_| DomainError::InvalidInput)?;
    let mut header = [0u8; 16];
    let read_n = file
        .read(&mut header)
        .map_err(|_| DomainError::InvalidInput)?;
    if mime_for_magic(&header[..read_n], &ext).is_none() {
        return Err(DomainError::InvalidInput);
    }

    fs::create_dir_all(root_dir).map_err(|_| DomainError::StorageFailed)?;
    let token = generate_token()?;
    let temp_path = root_dir.join(format!(".tmp-{token}.{ext}"));
    let final_path = root_dir.join(format!("{token}.{ext}"));

    let copy_result = (|| -> Result<(), DomainError> {
        let mut src = fs::File::open(source).map_err(|_| DomainError::InvalidInput)?;
        let mut dst = fs::File::create(&temp_path).map_err(|_| DomainError::StorageFailed)?;
        let mut total = 0u64;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = src.read(&mut buf).map_err(|_| DomainError::InvalidInput)?;
            if n == 0 {
                break;
            }
            total = total.saturating_add(n as u64);
            if total > MAX_WALLPAPER_BYTES {
                return Err(DomainError::InvalidInput);
            }
            dst.write_all(&buf[..n])
                .map_err(|_| DomainError::StorageFailed)?;
        }
        dst.sync_all().map_err(|_| DomainError::StorageFailed)?;
        drop(dst);
        fs::rename(&temp_path, &final_path).map_err(|_| DomainError::StorageFailed)?;
        Ok(())
    })();

    if let Err(error) = copy_result {
        let _ = fs::remove_file(&temp_path);
        let _ = fs::remove_file(&final_path);
        return Err(error);
    }

    let display_name = source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| format!("wallpaper.{ext}"));
    Ok(PickedWallpaper {
        token,
        display_name,
    })
}

fn read_by_token_sync(
    root_dir: &Path,
    token: &str,
) -> Result<Option<(Vec<u8>, &'static str)>, DomainError> {
    let Some((path, ext)) = find_token_path(root_dir, token) else {
        return Ok(None);
    };
    let metadata = match fs::metadata(&path) {
        Ok(meta) => meta,
        Err(_) => return Ok(None),
    };
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_WALLPAPER_BYTES {
        return Ok(None);
    }
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(_) => return Ok(None),
    };
    let Some(mime) = mime_for_magic(&bytes, ext) else {
        return Ok(None);
    };
    Ok(Some((bytes, mime)))
}

fn discard_sync(root_dir: &Path, token: &str) {
    if let Some((path, _)) = find_token_path(root_dir, token) {
        let _ = fs::remove_file(path);
    }
}

fn find_token_path(root_dir: &Path, token: &str) -> Option<(PathBuf, &'static str)> {
    if !is_valid_token(token) {
        return None;
    }
    let canonical_root = fs::canonicalize(root_dir).ok()?;
    for ext in ALLOWED_EXTENSIONS {
        let candidate = root_dir.join(format!("{token}.{ext}"));
        if let Ok(canonical_file) = fs::canonicalize(&candidate)
            && canonical_file.parent() == Some(canonical_root.as_path())
            && canonical_file.is_file()
        {
            return Some((canonical_file, ext));
        }
    }
    None
}

pub fn is_valid_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 128
        && !token.contains("..")
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn is_generated_token(stem: &str) -> bool {
    stem.len() == 64 && stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn validated_extension(path: &Path) -> Result<String, DomainError> {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .ok_or(DomainError::InvalidInput)?;
    if ALLOWED_EXTENSIONS.contains(&ext.as_str()) {
        Ok(ext)
    } else {
        Err(DomainError::InvalidInput)
    }
}

fn mime_for_magic(bytes: &[u8], ext: &str) -> Option<&'static str> {
    match ext {
        "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Some("image/png"),
        "jpg" | "jpeg" if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) => Some("image/jpeg"),
        "webp" if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" => {
            Some("image/webp")
        }
        _ => None,
    }
}

fn generate_token() -> Result<String, DomainError> {
    if let Some(token) = crate::platform::token::confirmation_token() {
        return Ok(token);
    }
    #[cfg(not(windows))]
    {
        use std::{
            collections::hash_map::RandomState,
            hash::{BuildHasher, Hasher},
        };
        let mut token = String::with_capacity(64);
        for salt in 0..4u8 {
            let mut hasher = RandomState::new().build_hasher();
            hasher.write_u8(salt);
            token.push_str(&format!("{:016x}", hasher.finish()));
        }
        Ok(token)
    }
    #[cfg(windows)]
    {
        Err(DomainError::StorageFailed)
    }
}

#[cfg(windows)]
pub fn make_windows_wallpaper_picker<R: tauri::Runtime>(
    handle: tauri::AppHandle<R>,
) -> WallpaperPicker {
    use tauri::Manager;
    use windows_sys::Win32::Foundation::HWND;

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

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn browse_image(owner: HWND) -> Result<Option<PathBuf>, DomainError> {
        const EXPLORER: u32 = 0x0008_0000;
        const FILE_MUST_EXIST: u32 = 0x0000_1000;
        const NO_DEREFERENCE_LINKS: u32 = 0x0010_0000;
        const NO_CHANGE_DIR: u32 = 0x0000_0008;
        const DONT_ADD_TO_RECENT: u32 = 0x0200_0000;
        let mut buffer = vec![0_u16; 32_768];
        let title = wide("选择壁纸图片");
        let mut filter: Vec<u16> = Vec::new();
        for part in [
            "图片文件 (*.png;*.jpg;*.jpeg;*.webp)",
            "*.png;*.jpg;*.jpeg;*.webp",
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
        Ok(Some(PathBuf::from(String::from_utf16_lossy(
            &buffer[..len],
        ))))
    }

    Arc::new(move || {
        let handle = handle.clone();
        Box::pin(async move {
            let window = handle
                .get_webview_window("workspace")
                .ok_or(DomainError::SourceUnreadable)?;
            let owner = window.hwnd().map_err(|_| DomainError::SourceUnreadable)?.0 as usize;
            let (tx, rx) = tokio::sync::oneshot::channel();
            window
                .run_on_main_thread(move || {
                    let _ = tx.send(browse_image(owner as HWND));
                })
                .map_err(|_| DomainError::SourceUnreadable)?;
            rx.await.map_err(|_| DomainError::SourceUnreadable)?
        })
    })
}

#[cfg(not(windows))]
pub fn make_windows_wallpaper_picker<R: tauri::Runtime>(
    _handle: tauri::AppHandle<R>,
) -> WallpaperPicker {
    Arc::new(|| Box::pin(async { Err(DomainError::UnsupportedCapability) }))
}
