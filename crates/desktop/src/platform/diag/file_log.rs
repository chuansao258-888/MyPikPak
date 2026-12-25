use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Mutex, Once, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::UNIX_EPOCH,
};

use mypikpak_domain::error::DomainError;

const LOG_FILE_NAME: &str = "mypikpak.log";
pub(super) const UPLOAD_LOG_FILE_NAME: &str = "uploads.log";
const DEBUG_MARKER_FILE: &str = ".debug_enabled";
const DEBUG_CHOICE_MARKER_FILE: &str = ".debug_choice";
use crate::limits::{
    DIAG_MAX_BACKUP_FILES, DIAG_MAX_LOG_BYTES, DIAG_MAX_MESSAGE_BYTES, UPLOAD_LOG_MAX_BACKUP_FILES,
    UPLOAD_LOG_MAX_BYTES,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    fn tag(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

struct RollingFile {
    dir: PathBuf,
    file_name: &'static str,
    max_bytes: u64,
    max_backups: usize,
    file: Option<File>,
    current_size: u64,
}

impl RollingFile {
    fn open(dir: PathBuf, file_name: &'static str, max_bytes: u64, max_backups: usize) -> Self {
        let _ = fs::create_dir_all(&dir);
        let path = dir.join(file_name);
        let current_size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        Self {
            dir,
            file_name,
            max_bytes,
            max_backups,
            file,
            current_size,
        }
    }

    /// Opens lazily on the first written line so `uploads.log` stays untouched
    /// while no upload runs (LUP-B01 / LUP-B06).
    fn lazy(dir: PathBuf, file_name: &'static str, max_bytes: u64, max_backups: usize) -> Self {
        let path = dir.join(file_name);
        let current_size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self {
            dir,
            file_name,
            max_bytes,
            max_backups,
            file: None,
            current_size,
        }
    }

    fn write_line(&mut self, line: &str) {
        let bytes = line.as_bytes();
        if self.current_size.saturating_add(bytes.len() as u64) > self.max_bytes {
            self.rotate();
        }
        if self.file.is_none() {
            let _ = fs::create_dir_all(&self.dir);
            let path = self.dir.join(self.file_name);
            self.file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .ok();
            self.current_size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        }
        if let Some(file) = self.file.as_mut()
            && file.write_all(bytes).is_ok()
        {
            let _ = file.flush();
            self.current_size = self.current_size.saturating_add(bytes.len() as u64);
        }
    }

    fn rotate(&mut self) {
        self.file = None;
        let name = self.file_name;
        if self.max_backups == 0 {
            let _ = fs::remove_file(self.dir.join(name));
        } else {
            let oldest = self.dir.join(format!("{name}.{}", self.max_backups));
            let _ = fs::remove_file(&oldest);
            for index in (1..self.max_backups).rev() {
                let from = self.dir.join(format!("{name}.{index}"));
                let to = self.dir.join(format!("{name}.{}", index + 1));
                if from.exists() {
                    let _ = fs::rename(&from, &to);
                }
            }
            let current = self.dir.join(name);
            if current.exists() {
                let _ = fs::rename(&current, self.dir.join(format!("{name}.1")));
            }
        }
        let path = self.dir.join(name);
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        self.current_size = self
            .file
            .as_ref()
            .and_then(|file| file.metadata().ok())
            .map(|meta| meta.len())
            .or_else(|| fs::metadata(&path).ok().map(|meta| meta.len()))
            .unwrap_or(0);
    }
}

static LOGGER: OnceLock<Mutex<RollingFile>> = OnceLock::new();
static UPLOAD_LOGGER: OnceLock<Mutex<RollingFile>> = OnceLock::new();
static LOGS_DIR: OnceLock<PathBuf> = OnceLock::new();
static DEBUG_ENABLED: AtomicBool = AtomicBool::new(false);
static PANIC_HOOK_ONCE: Once = Once::new();

pub fn init_file_logger(data_dir: &Path) {
    let dir = data_dir.join("logs");
    let _ = fs::create_dir_all(&dir);
    let debug_on = resolve_debug_enabled(&dir, env!("CARGO_PKG_VERSION"));
    DEBUG_ENABLED.store(debug_on, Ordering::Relaxed);
    let _ = LOGS_DIR.set(dir.clone());
    let _ = LOGGER.set(Mutex::new(RollingFile::open(
        dir.clone(),
        LOG_FILE_NAME,
        DIAG_MAX_LOG_BYTES,
        DIAG_MAX_BACKUP_FILES,
    )));
    let _ = UPLOAD_LOGGER.set(Mutex::new(RollingFile::lazy(
        dir,
        UPLOAD_LOG_FILE_NAME,
        UPLOAD_LOG_MAX_BYTES,
        UPLOAD_LOG_MAX_BACKUP_FILES,
    )));
    install_panic_hook();
}

fn install_panic_hook() {
    PANIC_HOOK_ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let location = info
                .location()
                .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
                .unwrap_or_else(|| "unknown".to_owned());
            let payload = if let Some(text) = info.payload().downcast_ref::<&str>() {
                *text
            } else if let Some(text) = info.payload().downcast_ref::<String>() {
                text.as_str()
            } else {
                "non-string panic payload"
            };
            log_line(
                LogLevel::Error,
                "panic",
                &format!("location={location} payload={payload}"),
            );
            previous(info);
        }));
    });
}

/// DIAG-X3: a beta build defaults detailed debug logging on until the user
/// makes an explicit choice (`.debug_choice`); the choice itself lives in
/// `.debug_enabled`. Stable builds keep the off-by-default marker rule.
pub fn resolve_debug_enabled(log_dir: &Path, version: &str) -> bool {
    let marker_on = log_dir.join(DEBUG_MARKER_FILE).exists();
    if log_dir.join(DEBUG_CHOICE_MARKER_FILE).exists() {
        marker_on
    } else if is_beta_prerelease(version) {
        true
    } else {
        marker_on
    }
}

fn is_beta_prerelease(version: &str) -> bool {
    let Some((_, prerelease)) = version.split_once('-') else {
        return false;
    };
    let mut parts = prerelease.split('.');
    parts.next() == Some("beta")
        && parts.next().is_some_and(|number| {
            !number.is_empty() && number.chars().all(|ch| ch.is_ascii_digit())
        })
}

pub fn is_debug_enabled() -> bool {
    DEBUG_ENABLED.load(Ordering::Relaxed)
}

pub fn set_debug_enabled(enabled: bool) -> bool {
    DEBUG_ENABLED.store(enabled, Ordering::Relaxed);
    if let Some(dir) = LOGS_DIR.get() {
        let marker = dir.join(DEBUG_MARKER_FILE);
        let _ = fs::create_dir_all(dir);
        let _ = fs::write(dir.join(DEBUG_CHOICE_MARKER_FILE), b"1\n");
        if enabled {
            let _ = fs::write(&marker, b"1\n");
        } else {
            let _ = fs::remove_file(&marker);
        }
    }
    log_line(
        LogLevel::Info,
        "diag",
        &format!("debug_logging enabled={enabled}"),
    );
    enabled
}

pub fn logs_dir() -> Option<PathBuf> {
    LOGS_DIR.get().cloned()
}

pub fn log_line(level: LogLevel, target: &str, message: &str) {
    if level == LogLevel::Debug && !is_debug_enabled() {
        return;
    }
    let clean_message = sanitize_log_text(message);
    write_line(level, target, &clean_message);
}

/// Target rolling file for structured diagnostic events (BE-R6 / LUP-B06).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LogSink {
    Main,
    Upload,
}

/// BE-R6: writes a line that [`log_event`](super::log_event) or
/// [`log_upload_event`](super::log_upload_event) already redacted through
/// [`sanitize_log_text`]; never sanitizes a second time.
pub(crate) fn write_event_line(sink: LogSink, level: LogLevel, target: &str, clean_message: &str) {
    if level == LogLevel::Debug && !is_debug_enabled() {
        return;
    }
    let target_logger = match sink {
        LogSink::Main => &LOGGER,
        LogSink::Upload => &UPLOAD_LOGGER,
    };
    write_line_to(target_logger, level, target, clean_message);
}

fn write_line(level: LogLevel, target: &str, clean_message: &str) {
    write_line_to(&LOGGER, level, target, clean_message);
}

fn write_line_to(
    sink: &OnceLock<Mutex<RollingFile>>,
    level: LogLevel,
    target: &str,
    clean_message: &str,
) {
    let Some(logger) = sink.get() else {
        return;
    };
    let timestamp = utc_timestamp_now();
    let clean_target = sanitize_target(target);
    let line = format!(
        "{timestamp} [{}] [{clean_target}] {clean_message}\n",
        level.tag()
    );
    mypikpak_core::sync::lock(logger).write_line(&line);
}

pub fn open_logs_dir() -> Result<(), DomainError> {
    let dir = logs_dir().ok_or(DomainError::FileFailed)?;
    fs::create_dir_all(&dir).map_err(|_| DomainError::FileFailed)?;
    open_folder_in_os(&dir)
}

#[cfg(windows)]
pub(super) fn open_folder_in_os(dir: &Path) -> Result<(), DomainError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };

    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let path: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let initialized = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            path.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if initialized >= 0 {
        unsafe { CoUninitialize() };
    }
    if (result as isize) > 32 {
        Ok(())
    } else {
        Err(DomainError::FileFailed)
    }
}

#[cfg(not(windows))]
pub(super) fn open_folder_in_os(_dir: &Path) -> Result<(), DomainError> {
    Err(DomainError::UnsupportedCapability)
}

fn sanitize_target(target: &str) -> String {
    let mut out = String::with_capacity(target.len().min(32));
    for ch in target.chars() {
        if out.len() >= 32 {
            break;
        }
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "app".to_owned()
    } else {
        out
    }
}

#[cfg(test)]
thread_local! {
    static SANITIZE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn sanitize_calls() -> usize {
    SANITIZE_CALLS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn reset_sanitize_calls() {
    SANITIZE_CALLS.with(|count| count.set(0));
}

/// Redacts user-profile paths, query strings, emails, bearer tokens, colon
/// secret headers, and common secret key/value pairs, collapses control
/// characters to spaces, and caps length to `DIAG_MAX_MESSAGE_BYTES`.
pub fn sanitize_log_text(raw: &str) -> String {
    #[cfg(test)]
    SANITIZE_CALLS.with(|count| count.set(count.get() + 1));
    let collapsed: String = raw
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let mut redacted = redact_user_profile_paths(&collapsed);
    redacted = redact_query_strings(&redacted);
    redacted = redact_emails(&redacted);
    redacted = redact_sensitive_tokens(&redacted);
    truncate_utf8(&redacted, DIAG_MAX_MESSAGE_BYTES)
}

fn redact_user_profile_paths(input: &str) -> String {
    let bytes = input.as_bytes();
    let lower = input.to_ascii_lowercase().into_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if let Some((end, had_separator)) = match_user_profile_path(&lower, i) {
            out.push_str("%USERPROFILE%");
            if had_separator {
                out.push('\\');
            }
            i = end;
        } else {
            let Some(ch) = input[i..].chars().next() else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Matches `X:\Users\<name>` (either separator, case-insensitive) and returns
/// the index after the span plus whether a trailing separator was consumed.
fn match_user_profile_path(bytes: &[u8], start: usize) -> Option<(usize, bool)> {
    if start + 9 > bytes.len() {
        return None;
    }
    if !bytes[start].is_ascii_alphabetic()
        || bytes[start + 1] != b':'
        || !matches!(bytes[start + 2], b'\\' | b'/')
        || &bytes[start + 3..start + 8] != b"users"
        || !matches!(bytes[start + 8], b'\\' | b'/')
    {
        return None;
    }
    let mut end = start + 9;
    while end < bytes.len()
        && !matches!(
            bytes[end],
            b'\\' | b'/' | b' ' | b'\t' | b'"' | b'\'' | b')' | b']' | b'<' | b'>' | b',' | b';'
        )
    {
        end += 1;
    }
    if end == start + 9 {
        return None;
    }
    let had_separator = end < bytes.len() && matches!(bytes[end], b'\\' | b'/');
    Some((if had_separator { end + 1 } else { end }, had_separator))
}

fn redact_emails(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            let mut start = i;
            while start > 0 && is_email_local_byte(bytes[start - 1]) {
                start -= 1;
            }
            let mut end = i + 1;
            while end < bytes.len() && is_email_domain_byte(bytes[end]) {
                end += 1;
            }
            if start < i && input[i + 1..end].contains('.') {
                let local_len = i - start;
                if out.len() >= local_len {
                    out.truncate(out.len() - local_len);
                }
                out.push_str("[REDACTED]");
                i = end;
                continue;
            }
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_email_local_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-')
}

fn redact_query_strings(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(scheme_pos) = find_url_scheme(rest) {
        out.push_str(&rest[..scheme_pos]);
        let after_scheme = &rest[scheme_pos..];
        let end = after_scheme
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']'))
            .unwrap_or(after_scheme.len());
        let url = &after_scheme[..end];
        if let Some(q) = url.find('?') {
            out.push_str(&url[..q]);
            out.push_str("?[REDACTED]");
        } else {
            out.push_str(url);
        }
        rest = &after_scheme[end..];
    }
    out.push_str(rest);
    out
}

fn find_url_scheme(s: &str) -> Option<usize> {
    const SCHEMES: [&str; 4] = [
        "https://",
        "http://",
        "mypikpak-thumb://",
        "mypikpak-media://",
    ];
    SCHEMES.iter().filter_map(|scheme| s.find(scheme)).min()
}

fn redact_sensitive_tokens(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let lower = input.to_ascii_lowercase();
    let mut i = 0;
    const PREFIXES: [&str; 15] = [
        "bearer ",
        "access_token=",
        "refresh_token=",
        "captcha_token=",
        "token=",
        "password=",
        "passwd=",
        "cookie=",
        "authorization=",
        "account=",
        "account_id=",
        "user_id=",
        "email=",
        "phone=",
        "user=",
    ];
    const COLON_HEADERS: [&str; 4] = ["set-cookie:", "authorization:", "cookie:", "token:"];
    while i < bytes.len() {
        if let Some(matched) = COLON_HEADERS
            .iter()
            .find(|prefix| lower[i..].starts_with(*prefix))
        {
            out.push_str(&input[i..i + matched.len()]);
            i += matched.len();
            if i < bytes.len() && bytes[i] == b' ' {
                out.push(' ');
            }
            out.push_str("[REDACTED]");
            break;
        }
        if let Some(matched) = PREFIXES
            .iter()
            .find(|prefix| lower[i..].starts_with(*prefix))
        {
            out.push_str(&input[i..i + matched.len()]);
            out.push_str("[REDACTED]");
            i += matched.len();
            while i < bytes.len()
                && !matches!(
                    bytes[i],
                    b' ' | b'&' | b';' | b',' | b'"' | b'\'' | b')' | b']'
                )
            {
                i += 1;
            }
        } else {
            let Some(ch) = input[i..].chars().next() else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn truncate_utf8(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_owned();
    }
    let mut end = max_bytes.saturating_sub(3);
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &input[..end])
}

fn utc_timestamp_now() -> String {
    let dur = crate::platform::clock::now_utc()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format_utc_millis(dur.as_secs(), dur.subsec_millis())
}

/// LC-39: the folder stamp follows local time; `about.txt` keeps the UTC ISO
/// timestamp.
pub(super) fn utc_now_stamp_and_iso() -> (String, String) {
    let dur = crate::platform::clock::now_utc()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let epoch_ms = i64::try_from(dur.as_millis()).unwrap_or(0);
    let date =
        mypikpak_domain::time::CalendarDate::from_epoch_days((epoch_ms / 1_000).div_euclid(86_400));
    let offset = crate::platform::clock::SystemLocalOffset.offset_secs(date);
    let local = mypikpak_domain::time::format_rfc3339_ms_with_offset(epoch_ms, offset);
    // `YYYY-MM-DDTHH:MM:SS.mmm±HH:MM` -> `YYYYMMDD-HHMMSS`
    let stamp = format!(
        "{}{}{}-{}{}{}",
        &local[0..4],
        &local[5..7],
        &local[8..10],
        &local[11..13],
        &local[14..16],
        &local[17..19]
    );
    (stamp, format_utc_millis(dur.as_secs(), dur.subsec_millis()))
}

fn format_utc_millis(total_secs: u64, millis: u32) -> String {
    let days = (total_secs / 86_400) as i64;
    let rem = total_secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Howard Hinnant's civil-from-days algorithm (UTC proleptic Gregorian calendar).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_file_rotates_and_caps_backups() {
        let temp = tempfile::tempdir().unwrap();
        let mut rolling = RollingFile::open(temp.path().to_path_buf(), LOG_FILE_NAME, 64, 2);
        for index in 0..10 {
            rolling.write_line(&format!("line-{index:02}-padding-for-rotation-test\n"));
        }
        assert!(temp.path().join(LOG_FILE_NAME).exists());
        assert!(temp.path().join(format!("{LOG_FILE_NAME}.1")).exists());
        assert!(temp.path().join(format!("{LOG_FILE_NAME}.2")).exists());
        assert!(!temp.path().join(format!("{LOG_FILE_NAME}.3")).exists());
    }

    #[test]
    fn lup_b06_uploads_rolling_file_is_lazy_and_rotates_with_two_backups() {
        assert_eq!(UPLOAD_LOG_MAX_BYTES, 2 * 1024 * 1024);
        assert_eq!(UPLOAD_LOG_MAX_BACKUP_FILES, 2);
        let temp = tempfile::tempdir().unwrap();
        let mut rolling = RollingFile::lazy(
            temp.path().to_path_buf(),
            UPLOAD_LOG_FILE_NAME,
            64,
            UPLOAD_LOG_MAX_BACKUP_FILES,
        );
        assert!(
            !temp.path().join(UPLOAD_LOG_FILE_NAME).exists(),
            "uploads.log must not be created while no upload writes"
        );
        for index in 0..10 {
            rolling.write_line(&format!(
                "2026-12-26T00:00:00.000Z [INFO] [upload] line-{index:02}-padding\n"
            ));
        }
        assert!(temp.path().join("uploads.log").exists());
        assert!(temp.path().join("uploads.log.1").exists());
        assert!(temp.path().join("uploads.log.2").exists());
        assert!(!temp.path().join("uploads.log.3").exists());
    }

    #[test]
    fn rolling_file_keeps_real_size_when_rename_fails_and_retries_next_write() {
        let temp = tempfile::tempdir().unwrap();
        let active_path = temp.path().join(UPLOAD_LOG_FILE_NAME);
        let backup_path = temp.path().join(format!("{UPLOAD_LOG_FILE_NAME}.1"));
        let mut rolling = RollingFile::open(temp.path().to_path_buf(), UPLOAD_LOG_FILE_NAME, 40, 1);

        let first = "12345678901234567890123456789\n"; // 30 bytes
        assert_eq!(first.len(), 30);
        rolling.write_line(first);
        assert_eq!(rolling.current_size, 30);

        // Block rotation target with a non-empty directory so fs::rename fails.
        fs::create_dir_all(backup_path.join("blocker")).unwrap();

        let second = "abcdefghijklmnopqrs\n"; // 20 bytes -> 30 + 20 > 40 triggers rotate
        assert_eq!(second.len(), 20);
        rolling.write_line(second);
        let real_size_after_failed_rotate = fs::metadata(&active_path).unwrap().len();
        assert_eq!(real_size_after_failed_rotate, 50);
        assert_eq!(
            rolling.current_size, real_size_after_failed_rotate,
            "counter must reflect the real file size after a failed rename"
        );

        // Unblock the backup path; a short next write (10 B) still triggers rotation
        // because current_size stayed at 50 (> 40), not 20.
        fs::remove_dir_all(&backup_path).unwrap();
        let third = "123456789\n"; // 10 bytes
        assert_eq!(third.len(), 10);
        rolling.write_line(third);

        assert!(backup_path.is_file(), "next write must retry rotation");
        assert_eq!(fs::metadata(&backup_path).unwrap().len(), 50);
        assert_eq!(fs::metadata(&active_path).unwrap().len(), 10);
        assert_eq!(rolling.current_size, 10);
    }

    #[test]
    fn sanitize_redacts_query_strings_tokens_and_newlines() {
        let raw = "fetch https://cdn.example.com/thumb.jpg?sig=secret123&exp=999\nBearer abc.def.ghi token=xyz123 password=hunter2";
        let clean = sanitize_log_text(raw);
        assert!(!clean.contains("secret123"));
        assert!(!clean.contains("abc.def.ghi"));
        assert!(!clean.contains("xyz123"));
        assert!(!clean.contains("hunter2"));
        assert!(!clean.contains('\n'));
        assert!(clean.contains("https://cdn.example.com/thumb.jpg?[REDACTED]"));
        assert!(clean.contains("Bearer [REDACTED]"));
    }

    #[test]
    fn format_utc_millis_matches_known_epoch_dates() {
        assert_eq!(format_utc_millis(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            format_utc_millis(1_733_659_200, 42),
            "2024-12-08T12:00:00.042Z"
        );
    }

    fn local_stamp_for_test(local_secs: i64) -> String {
        let days = local_secs.div_euclid(86_400);
        let rem = local_secs.rem_euclid(86_400);
        let date = mypikpak_domain::time::CalendarDate::from_epoch_days(days);
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            date.year,
            date.month,
            date.day,
            rem / 3_600,
            (rem % 3_600) / 60,
            rem % 60
        )
    }

    #[test]
    fn diag_bundle_stamp_uses_local_time() {
        let (stamp, iso) = utc_now_stamp_and_iso();
        let now_after = crate::platform::clock::now_utc();
        let utc_secs = now_after
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let date =
            mypikpak_domain::time::CalendarDate::from_epoch_days(utc_secs.div_euclid(86_400));
        let offset = i64::from(crate::platform::clock::SystemLocalOffset.offset_secs(date));
        let expected: Vec<String> = ((utc_secs - 3)..=(utc_secs + 3))
            .map(|secs| local_stamp_for_test(secs + offset))
            .collect();
        assert!(
            expected.contains(&stamp),
            "stamp {stamp} is not local time (expected one of {expected:?}); iso {iso}"
        );
        assert!(iso.ends_with('Z'), "about.txt keeps a UTC ISO timestamp");
    }
}
