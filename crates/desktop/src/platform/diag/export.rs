use std::{
    fs::{self, File},
    io::{BufRead, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
};

use mypikpak_domain::error::DomainError;

use super::file_log::{is_debug_enabled, logs_dir, open_folder_in_os, sanitize_log_text, utc_now_stamp_and_iso};

const BUNDLE_PREFIX: &str = "MyPikPak-诊断-";
const ABOUT_FILE: &str = "about.txt";
const LOG_PREFIX: &str = "mypikpak.log";

#[derive(Clone, Debug)]
pub struct ExportMeta {
    pub app_version: String,
    pub build_channel: String,
    pub os_version: String,
    pub debug_enabled: bool,
    pub export_time_utc: String,
    pub log_dir_label: String,
}

/// DIAG-X1: builds the diagnostics folder and reveals it in Explorer.
/// Returns the folder name only (never a full machine path).
pub fn export_bundle() -> Result<String, DomainError> {
    let logs = logs_dir().ok_or(DomainError::FileFailed)?;
    fs::create_dir_all(&logs).map_err(|_| DomainError::FileFailed)?;
    let parent = export_parent(&logs)?;
    let (stamp, export_time_utc) = utc_now_stamp_and_iso();
    let meta = ExportMeta {
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        build_channel: if cfg!(debug_assertions) {
            "dev".to_owned()
        } else {
            "release".to_owned()
        },
        os_version: os_version_string(),
        debug_enabled: is_debug_enabled(),
        export_time_utc,
        log_dir_label: logs.to_string_lossy().into_owned(),
    };
    let folder = write_export_bundle(&logs, &parent, &stamp, &meta)?;
    open_folder_in_os(&folder)?;
    folder
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or(DomainError::FileFailed)
}

/// Testable core of DIAG-X1: copies every `mypikpak.log*` (redacted per line)
/// plus `about.txt` into a fresh `MyPikPak-诊断-<stamp>` folder under `parent`.
pub fn write_export_bundle(
    logs: &Path,
    parent: &Path,
    stamp: &str,
    meta: &ExportMeta,
) -> Result<PathBuf, DomainError> {
    let folder = create_bundle_dir(parent, stamp)?;
    copy_redacted_logs(logs, &folder)?;
    write_about(&folder, meta)?;
    Ok(folder)
}

fn create_bundle_dir(parent: &Path, stamp: &str) -> Result<PathBuf, DomainError> {
    fs::create_dir_all(parent).map_err(|_| DomainError::FileFailed)?;
    let base = format!("{BUNDLE_PREFIX}{stamp}");
    for attempt in 0..100 {
        let name = if attempt == 0 {
            base.clone()
        } else {
            format!("{base}-{attempt}")
        };
        let path = parent.join(name);
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(DomainError::FileFailed),
        }
    }
    Err(DomainError::FileFailed)
}

/// DIAG-X2: each exported line goes through the live logger's redactor by name.
fn copy_redacted_logs(logs: &Path, destination: &Path) -> Result<(), DomainError> {
    let entries = fs::read_dir(logs).map_err(|_| DomainError::FileFailed)?;
    for entry in entries {
        let entry = entry.map_err(|_| DomainError::FileFailed)?;
        let name = entry.file_name();
        let Some(name_text) = name.to_str() else {
            continue;
        };
        if !name_text.starts_with(LOG_PREFIX) {
            continue;
        }
        let source = entry.path();
        if !source.is_file() {
            continue;
        }
        copy_redacted_file(&source, &destination.join(&name))?;
    }
    Ok(())
}

fn copy_redacted_file(source: &Path, destination: &Path) -> Result<(), DomainError> {
    let input = File::open(source).map_err(|_| DomainError::FileFailed)?;
    let output = File::create(destination).map_err(|_| DomainError::FileFailed)?;
    let mut reader = BufReader::new(input);
    let mut writer = BufWriter::new(output);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let read = reader
            .read_until(b'\n', &mut buffer)
            .map_err(|_| DomainError::FileFailed)?;
        if read == 0 {
            break;
        }
        while matches!(buffer.last(), Some(b'\n' | b'\r')) {
            buffer.pop();
        }
        let line = String::from_utf8_lossy(&buffer);
        let redacted = sanitize_log_text(&line);
        writer
            .write_all(redacted.as_bytes())
            .map_err(|_| DomainError::FileFailed)?;
        writer
            .write_all(b"\n")
            .map_err(|_| DomainError::FileFailed)?;
    }
    writer.flush().map_err(|_| DomainError::FileFailed)
}

fn write_about(destination: &Path, meta: &ExportMeta) -> Result<(), DomainError> {
    let content = format!(
        "app_version={}\nbuild_channel={}\nos_version={}\ndebug_enabled={}\nexport_time_utc={}\nlog_dir={}\n",
        meta.app_version,
        meta.build_channel,
        meta.os_version,
        meta.debug_enabled,
        meta.export_time_utc,
        meta.log_dir_label
    );
    fs::write(destination.join(ABOUT_FILE), content).map_err(|_| DomainError::FileFailed)
}

fn export_parent(logs: &Path) -> Result<PathBuf, DomainError> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Downloads};
        if let Some(desktop) = shell_folder(&FOLDERID_Desktop)
            && desktop.is_dir()
        {
            return Ok(desktop);
        }
        if let Some(downloads) = shell_folder(&FOLDERID_Downloads)
            && downloads.is_dir()
        {
            return Ok(downloads);
        }
    }
    logs.parent()
        .map(Path::to_path_buf)
        .ok_or(DomainError::FileFailed)
}

#[cfg(windows)]
fn shell_folder(guid: &windows_sys::core::GUID) -> Option<PathBuf> {
    use windows_sys::Win32::{
        Foundation::S_OK,
        System::Com::CoTaskMemFree,
        UI::Shell::SHGetKnownFolderPath,
    };
    let mut raw = std::ptr::null_mut::<u16>();
    let status = unsafe { SHGetKnownFolderPath(guid, 0, std::ptr::null_mut(), &mut raw) };
    if status != S_OK || raw.is_null() {
        return None;
    }
    let mut len = 0usize;
    while unsafe { *raw.add(len) } != 0 {
        len += 1;
    }
    let path = PathBuf::from(String::from_utf16_lossy(unsafe {
        std::slice::from_raw_parts(raw, len)
    }));
    unsafe { CoTaskMemFree(raw.cast()) };
    Some(path)
}

#[cfg(windows)]
fn os_version_string() -> String {
    use windows_sys::Win32::System::SystemInformation::{GetVersionExW, OSVERSIONINFOW};
    let mut info: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    info.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    let ok = unsafe { GetVersionExW(&mut info) };
    if ok != 0 {
        format!(
            "Windows {}.{}.{}",
            info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber
        )
    } else {
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
    }
}

#[cfg(not(windows))]
fn os_version_string() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}
