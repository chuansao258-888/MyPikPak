use mypikpak_core::settings::{LoginItemPort, SettingsFuture};
use mypikpak_domain::settings::{LoginItemOutcome, LoginItemState};

// DSK-REL-2: release builds register their own Run value name, mirroring the
// credential slot and `wiring::setup::APP_IDENTIFIER`.
pub const DEV_VALUE_NAME: &str = "MyPikPak.Rust.v1";
pub const RELEASE_VALUE_NAME: &str = "MyPikPak.Rust.Release.v1";
#[cfg(debug_assertions)]
pub const VALUE_NAME: &str = DEV_VALUE_NAME;
#[cfg(not(debug_assertions))]
pub const VALUE_NAME: &str = RELEASE_VALUE_NAME;

#[cfg(windows)]
pub use windows_login_item::WindowsLoginItemPort;

#[cfg(not(windows))]
#[derive(Default)]
pub struct WindowsLoginItemPort;

#[cfg(not(windows))]
impl WindowsLoginItemPort {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl LoginItemPort for WindowsLoginItemPort {
    fn status(&self) -> SettingsFuture<'_, LoginItemState> {
        Box::pin(async { Ok(LoginItemState::Unknown) })
    }

    fn set(&self, _enabled: bool) -> SettingsFuture<'_, LoginItemOutcome> {
        Box::pin(async { Ok(LoginItemOutcome::Unknown) })
    }
}

#[cfg(windows)]
mod windows_login_item {
    use super::*;

    type Hkey = isize;
    const HKEY_CURRENT_USER: Hkey = -0x7FFF_FFFF; // 0x80000001u32 as i32 as isize
    const KEY_READ: u32 = 0x0002_0019;
    const KEY_SET_VALUE: u32 = 0x0000_0002;
    const REG_OPTION_NON_VOLATILE: u32 = 0;
    const REG_SZ: u32 = 1;
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_FILE_NOT_FOUND: u32 = 2;
    const ERROR_ACCESS_DENIED: u32 = 5;

    const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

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
        fn RegDeleteValueW(hkey: Hkey, value_name: *const u16) -> u32;
        fn RegCloseKey(hkey: Hkey) -> u32;
    }

    #[derive(Default)]
    pub struct WindowsLoginItemPort;

    impl WindowsLoginItemPort {
        pub fn new() -> Self {
            Self
        }
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain([0]).collect()
    }

    fn quoted_exe() -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        Some(format!("\"{}\"", exe.display()))
    }

    fn query_status() -> LoginItemState {
        let Some(expected) = quoted_exe() else {
            return LoginItemState::Unknown;
        };
        let subkey = wide(RUN_SUBKEY);
        let name = wide(VALUE_NAME);
        let mut hkey: Hkey = 0;
        let open_code =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
        if open_code == ERROR_FILE_NOT_FOUND {
            return LoginItemState::Disabled;
        }
        if open_code != ERROR_SUCCESS {
            return LoginItemState::Unknown;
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
        if size_code == ERROR_FILE_NOT_FOUND {
            unsafe { RegCloseKey(hkey) };
            return LoginItemState::Disabled;
        }
        if size_code != ERROR_SUCCESS || reg_type != REG_SZ || byte_len == 0 {
            unsafe { RegCloseKey(hkey) };
            return LoginItemState::Unknown;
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
            return LoginItemState::Unknown;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let actual = String::from_utf16_lossy(&buf[..end]);
        if actual.eq_ignore_ascii_case(&expected) {
            LoginItemState::Enabled
        } else {
            LoginItemState::Disabled
        }
    }

    fn apply_enabled(enabled: bool) -> LoginItemOutcome {
        let subkey = wide(RUN_SUBKEY);
        let name = wide(VALUE_NAME);
        if enabled {
            let Some(command) = quoted_exe() else {
                return LoginItemOutcome::Unknown;
            };
            let mut hkey: Hkey = 0;
            let create_code = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    0,
                    std::ptr::null_mut(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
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
            let data = wide(&command);
            let byte_len = u32::try_from(data.len() * 2).unwrap_or(u32::MAX);
            let write_code = unsafe {
                RegSetValueExW(
                    hkey,
                    name.as_ptr(),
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
        } else {
            let mut hkey: Hkey = 0;
            let open_code = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    0,
                    KEY_SET_VALUE,
                    &mut hkey,
                )
            };
            if open_code == ERROR_FILE_NOT_FOUND {
                return LoginItemOutcome::Applied;
            }
            if open_code == ERROR_ACCESS_DENIED {
                return LoginItemOutcome::Denied;
            }
            if open_code != ERROR_SUCCESS {
                return LoginItemOutcome::Unknown;
            }
            let del_code = unsafe { RegDeleteValueW(hkey, name.as_ptr()) };
            unsafe { RegCloseKey(hkey) };
            match del_code {
                ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => LoginItemOutcome::Applied,
                ERROR_ACCESS_DENIED => LoginItemOutcome::Denied,
                _ => LoginItemOutcome::Unknown,
            }
        }
    }

    impl LoginItemPort for WindowsLoginItemPort {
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
