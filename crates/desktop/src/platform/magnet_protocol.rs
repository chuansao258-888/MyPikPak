//! MAG-1d: `HKCU\Software\Classes\magnet` protocol handler ownership.
//!
//! HKCU needs no elevation, so taking over the browser `magnet:` link is a
//! plain user-profile write. Disabling only removes the subtree while it still
//! points at this executable: another magnet client is never uninstalled by
//! accident.

use std::path::Path;

use mypikpak_core::settings::{MagnetProtocolPort, SettingsFuture};
use mypikpak_domain::settings::{LoginItemOutcome, LoginItemState};

/// The protocol class key, under `HKEY_CURRENT_USER`.
pub const PROTOCOL_SUBKEY: &str = "Software\\Classes\\magnet";

/// MAG-1d: the exact `shell\open\command` value this app writes.
pub fn open_command(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

/// MAG-1d: the `DefaultIcon` value, resolved from the executable's resources.
pub fn default_icon(exe: &Path) -> String {
    format!("\"{}\",0", exe.display())
}

/// MAG-1d: ownership test before any deletion — paths are case-insensitive on
/// Windows, so the comparison must be too.
pub fn is_owned_by(current: &str, expected: &str) -> bool {
    current.trim().eq_ignore_ascii_case(expected.trim())
}

#[cfg(windows)]
pub use windows_magnet_protocol::WindowsMagnetProtocolPort;

#[cfg(not(windows))]
#[derive(Default)]
pub struct WindowsMagnetProtocolPort;

#[cfg(not(windows))]
impl WindowsMagnetProtocolPort {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl MagnetProtocolPort for WindowsMagnetProtocolPort {
    fn status(&self) -> SettingsFuture<'_, LoginItemState> {
        Box::pin(async { Ok(LoginItemState::Unknown) })
    }

    fn set(&self, _enabled: bool) -> SettingsFuture<'_, LoginItemOutcome> {
        Box::pin(async { Ok(LoginItemOutcome::Unknown) })
    }
}

#[cfg(windows)]
mod windows_magnet_protocol {
    use super::*;

    type Hkey = isize;
    const HKEY_CURRENT_USER: Hkey = -0x7FFF_FFFF; // 0x80000001u32 as i32 as isize
    const KEY_READ: u32 = 0x0002_0019;
    const KEY_ALL_ACCESS: u32 = 0x000F_003F;
    const REG_OPTION_NON_VOLATILE: u32 = 0;
    const REG_SZ: u32 = 1;
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_FILE_NOT_FOUND: u32 = 2;
    const ERROR_PATH_NOT_FOUND: u32 = 3;
    const ERROR_ACCESS_DENIED: u32 = 5;

    const COMMAND_SUBKEY: &str = "Software\\Classes\\magnet\\shell\\open\\command";
    const PROTOCOL_KIND: &str = "URL:Magnet Protocol";
    /// Deletion order matters: `RegDeleteKeyW` removes one key without children.
    const TREE: [(&str, &str); 5] = [
        ("Software\\Classes\\magnet\\shell\\open", "command"),
        ("Software\\Classes\\magnet\\shell", "open"),
        ("Software\\Classes\\magnet", "shell"),
        ("Software\\Classes\\magnet", "DefaultIcon"),
        ("Software\\Classes", "magnet"),
    ];

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOpenKeyExW(
            hkey: Hkey,
            subkey: *const u16,
            options: u32,
            sam_desired: u32,
            result: *mut Hkey,
        ) -> u32;
        fn RegCreateKeyExW(
            hkey: Hkey,
            subkey: *const u16,
            reserved: u32,
            class: *mut u16,
            options: u32,
            sam_desired: u32,
            security_attributes: *const std::ffi::c_void,
            result: *mut Hkey,
            disposition: *mut u32,
        ) -> u32;
        fn RegQueryValueExW(
            hkey: Hkey,
            value_name: *const u16,
            reserved: *mut u32,
            value_type: *mut u32,
            data: *mut u8,
            data_len: *mut u32,
        ) -> u32;
        fn RegSetValueExW(
            hkey: Hkey,
            value_name: *const u16,
            reserved: u32,
            value_type: u32,
            data: *const u8,
            data_len: u32,
        ) -> u32;
        fn RegDeleteKeyW(hkey: Hkey, subkey: *const u16) -> u32;
        fn RegCloseKey(hkey: Hkey) -> u32;
    }

    #[derive(Default)]
    pub struct WindowsMagnetProtocolPort;

    impl WindowsMagnetProtocolPort {
        pub fn new() -> Self {
            Self
        }
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain([0]).collect()
    }

    fn missing(code: u32) -> bool {
        matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
    }

    fn current_exe_command() -> Option<(String, String)> {
        let exe = std::env::current_exe().ok()?;
        Some((open_command(&exe), default_icon(&exe)))
    }

    enum Command {
        Found(String),
        Missing,
        Unreadable,
    }

    fn read_default_value(subkey: &str) -> Command {
        let path = wide(subkey);
        let name = wide("");
        let mut hkey: Hkey = 0;
        let open_code =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut hkey) };
        if missing(open_code) {
            return Command::Missing;
        }
        if open_code != ERROR_SUCCESS {
            return Command::Unreadable;
        }
        let mut reg_type = 0u32;
        let mut byte_len = 0u32;
        let size_code = unsafe {
            RegQueryValueExW(
                hkey,
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut reg_type,
                std::ptr::null_mut(),
                &mut byte_len,
            )
        };
        if missing(size_code) {
            unsafe { RegCloseKey(hkey) };
            return Command::Missing;
        }
        if size_code != ERROR_SUCCESS || reg_type != REG_SZ || byte_len == 0 {
            unsafe { RegCloseKey(hkey) };
            return Command::Unreadable;
        }
        let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
        let read_code = unsafe {
            RegQueryValueExW(
                hkey,
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut reg_type,
                buf.as_mut_ptr().cast(),
                &mut byte_len,
            )
        };
        unsafe { RegCloseKey(hkey) };
        if read_code != ERROR_SUCCESS {
            return Command::Unreadable;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Command::Found(String::from_utf16_lossy(&buf[..end]))
    }

    /// Creates (or opens) `subkey` under HKCU and writes one `REG_SZ` value;
    /// an empty `name` addresses the key's `(Default)` value.
    fn write_value(subkey: &str, name: &str, value: &str) -> LoginItemOutcome {
        let path = wide(subkey);
        let mut hkey: Hkey = 0;
        let create_code = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                std::ptr::null_mut(),
                REG_OPTION_NON_VOLATILE,
                KEY_ALL_ACCESS,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            )
        };
        if create_code == ERROR_ACCESS_DENIED {
            return LoginItemOutcome::Denied;
        }
        if create_code != ERROR_SUCCESS {
            return LoginItemOutcome::Unknown;
        }
        let name_w = wide(name);
        let data = wide(value);
        let byte_len = u32::try_from(data.len() * 2).unwrap_or(u32::MAX);
        let write_code = unsafe {
            RegSetValueExW(
                hkey,
                name_w.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                byte_len,
            )
        };
        unsafe { RegCloseKey(hkey) };
        match write_code {
            ERROR_SUCCESS => LoginItemOutcome::Applied,
            ERROR_ACCESS_DENIED => LoginItemOutcome::Denied,
            _ => LoginItemOutcome::Unknown,
        }
    }

    fn query_status() -> LoginItemState {
        let Some((expected, _)) = current_exe_command() else {
            return LoginItemState::Unknown;
        };
        match read_default_value(COMMAND_SUBKEY) {
            Command::Missing => LoginItemState::Disabled,
            Command::Unreadable => LoginItemState::Unknown,
            Command::Found(current) if is_owned_by(&current, &expected) => LoginItemState::Enabled,
            Command::Found(_) => LoginItemState::Disabled,
        }
    }

    fn apply_enabled(enabled: bool) -> LoginItemOutcome {
        let Some((command, icon)) = current_exe_command() else {
            return LoginItemOutcome::Unknown;
        };
        if enabled {
            // `(Default)`, the `URL Protocol` marker, the icon and the launch
            // command — the same four values the NSIS hook writes (MAG-1f).
            for (subkey, name, value) in [
                (PROTOCOL_SUBKEY, "", PROTOCOL_KIND),
                (PROTOCOL_SUBKEY, "URL Protocol", ""),
                ("Software\\Classes\\magnet\\DefaultIcon", "", icon.as_str()),
                (COMMAND_SUBKEY, "", command.as_str()),
            ] {
                let outcome = write_value(subkey, name, value);
                if outcome != LoginItemOutcome::Applied {
                    return outcome;
                }
            }
            LoginItemOutcome::Applied
        } else {
            match read_default_value(COMMAND_SUBKEY) {
                Command::Missing => LoginItemOutcome::Applied,
                Command::Found(current) if is_owned_by(&current, &command) => delete_tree(),
                // Another client owns the handler: leaving it untouched counts
                // as applied — this app never deletes someone else's keys.
                Command::Found(_) => LoginItemOutcome::Applied,
                Command::Unreadable => LoginItemOutcome::Unknown,
            }
        }
    }

    fn delete_tree() -> LoginItemOutcome {
        let mut denied = false;
        for (parent, name) in TREE {
            let parent_path = wide(parent);
            let child = wide(name);
            let mut hkey: Hkey = 0;
            let open_code = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    parent_path.as_ptr(),
                    0,
                    KEY_READ,
                    &mut hkey,
                )
            };
            if missing(open_code) {
                continue;
            }
            if open_code == ERROR_ACCESS_DENIED {
                denied = true;
                continue;
            }
            if open_code != ERROR_SUCCESS {
                return LoginItemOutcome::Unknown;
            }
            let delete_code = unsafe { RegDeleteKeyW(hkey, child.as_ptr()) };
            unsafe { RegCloseKey(hkey) };
            if delete_code == ERROR_ACCESS_DENIED {
                denied = true;
            } else if !missing(delete_code) && delete_code != ERROR_SUCCESS {
                return LoginItemOutcome::Unknown;
            }
        }
        if denied {
            LoginItemOutcome::Denied
        } else {
            LoginItemOutcome::Applied
        }
    }

    impl MagnetProtocolPort for WindowsMagnetProtocolPort {
        fn status(&self) -> SettingsFuture<'_, LoginItemState> {
            Box::pin(async move {
                Ok(tokio::task::spawn_blocking(query_status)
                    .await
                    .unwrap_or(LoginItemState::Unknown))
            })
        }

        fn set(&self, enabled: bool) -> SettingsFuture<'_, LoginItemOutcome> {
            Box::pin(async move {
                Ok(tokio::task::spawn_blocking(move || apply_enabled(enabled))
                    .await
                    .unwrap_or(LoginItemOutcome::Unknown))
            })
        }
    }
}
