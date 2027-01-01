//! CLI-R2: the HKCU value the command-line client reads. User hive only; no
//! elevation. The key and the value name live in `mypikpak_domain::control`.

use mypikpak_core::settings::{CliSwitch, SettingsFuture};
use mypikpak_domain::{
    control::{CONTROL_SWITCH_VALUE, control_switch_key},
    error::DomainError,
};

#[cfg(windows)]
pub use windows_cli_switch::WindowsCliSwitchPort;

#[cfg(not(windows))]
#[derive(Default)]
pub struct WindowsCliSwitchPort;

#[cfg(not(windows))]
impl WindowsCliSwitchPort {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl CliSwitch for WindowsCliSwitchPort {
    fn set(&self, _enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async { Err(DomainError::PermissionDenied) })
    }
}

/// Returns the folder holding this executable.
pub fn install_folder() -> Result<String, DomainError> {
    let exe = std::env::current_exe().map_err(|_| DomainError::PermissionDenied)?;
    let dir = exe.parent().ok_or(DomainError::PermissionDenied)?;
    dir.to_str()
        .map(str::to_owned)
        .ok_or(DomainError::InvalidInput)
}

/// Writes `value_name` under `HKCU\<subkey>`: 1 is on, 0 is off.
pub fn write_switch_at(subkey: &str, value_name: &str, enabled: bool) -> Result<(), DomainError> {
    #[cfg(windows)]
    {
        windows_cli_switch::write_switch_at(subkey, value_name, enabled)
    }
    #[cfg(not(windows))]
    {
        let _ = (subkey, value_name, enabled);
        Err(DomainError::PermissionDenied)
    }
}

/// Reads a DWORD under `HKCU\<subkey>\<value_name>`: 1 is on, anything else or
/// missing is off.
pub fn read_switch_at(subkey: &str, value_name: &str) -> bool {
    #[cfg(windows)]
    {
        windows_cli_switch::read_switch_at(subkey, value_name)
    }
    #[cfg(not(windows))]
    {
        let _ = (subkey, value_name);
        false
    }
}

/// Deletes `value_name` under `HKCU\<subkey>`. A missing key or value is `Ok(())`.
pub fn delete_switch_at(subkey: &str, value_name: &str) -> Result<(), DomainError> {
    #[cfg(windows)]
    {
        windows_cli_switch::delete_switch_at(subkey, value_name)
    }
    #[cfg(not(windows))]
    {
        let _ = (subkey, value_name);
        Err(DomainError::PermissionDenied)
    }
}

/// Writes [`CONTROL_SWITCH_VALUE`] under [`control_switch_key`]: 1 is on, 0 is off.
pub fn write_switch(enabled: bool) -> Result<(), DomainError> {
    write_switch_at(&control_switch_key(), CONTROL_SWITCH_VALUE, enabled)
}

/// Reads the same HKCU DWORD the command-line client reads: 1 is on, anything
/// else and a missing value are off.
pub fn read_switch() -> bool {
    read_switch_at(&control_switch_key(), CONTROL_SWITCH_VALUE)
}

/// Removes [`CONTROL_SWITCH_VALUE`] under [`control_switch_key`].
pub fn delete_switch() -> Result<(), DomainError> {
    delete_switch_at(&control_switch_key(), CONTROL_SWITCH_VALUE)
}

/// CLI-R2: applies the switch state in order:
/// - on: write HKCU value, then add install folder to user `Path`.
/// - off: remove install folder from user `Path`, then write HKCU value.
pub fn apply(enabled: bool) -> Result<(), DomainError> {
    let folder = install_folder()?;
    if enabled {
        write_switch(true)?;
        crate::platform::user_path::add_to_user_path(&folder)?;
    } else {
        crate::platform::user_path::remove_from_user_path(&folder)?;
        write_switch(false)?;
    }
    Ok(())
}

/// CLI-R2 (F17): puts both the HKCU switch value and user `Path` right at start.
pub fn repair(enabled: bool) -> Result<(), DomainError> {
    apply(enabled)
}

/// CLI-R2 (F7): uninstall helper (`--remove-cli-path`). Removes the install
/// folder from user `Path` and deletes the HKCU switch value.
pub fn remove_all() -> Result<(), DomainError> {
    let path_result = install_folder()
        .and_then(|folder| crate::platform::user_path::remove_from_user_path(&folder));
    let switch_result = delete_switch();
    path_result.map(|_| ()).and(switch_result)
}

#[cfg(windows)]
mod windows_cli_switch {
    use super::*;
    use std::ptr::null_mut;

    use crate::platform::user_path::{wide_nul, write_hkcu_raw_value};
    use windows_sys::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, RRF_RT_REG_DWORD, RegCloseKey,
            RegDeleteValueW, RegGetValueW, RegOpenKeyExW,
        },
    };

    #[derive(Default)]
    pub struct WindowsCliSwitchPort;

    impl WindowsCliSwitchPort {
        pub fn new() -> Self {
            Self
        }
    }

    impl CliSwitch for WindowsCliSwitchPort {
        fn set(&self, enabled: bool) -> SettingsFuture<'_, ()> {
            Box::pin(async move {
                crate::platform::blocking_future(
                    move || apply(enabled),
                    Err(DomainError::PermissionDenied),
                )
                .await
            })
        }
    }

    pub(super) fn write_switch_at(
        subkey: &str,
        value_name: &str,
        enabled: bool,
    ) -> Result<(), DomainError> {
        let value: u32 = u32::from(enabled);
        write_hkcu_raw_value(subkey, value_name, REG_DWORD, &value.to_le_bytes())
    }

    // reuse-ignore: reads a REG_DWORD switch via RegGetValueW; distinct from raw UTF-16 Path read
    pub(super) fn read_switch_at(subkey: &str, value_name: &str) -> bool {
        let (mut value, mut length) = (0_u32, size_of::<u32>() as u32);
        let path = wide_nul(subkey);
        let name = wide_nul(value_name);
        // SAFETY: both strings end with 0; `value` takes `length` bytes.
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&raw mut value).cast(),
                &mut length,
            )
        };
        read == ERROR_SUCCESS && value == 1
    }

    // reuse-ignore: deletes an HKCU value via RegDeleteValueW; distinct from raw value read/write
    pub(super) fn delete_switch_at(subkey: &str, value_name: &str) -> Result<(), DomainError> {
        let path = wide_nul(subkey);
        let name = wide_nul(value_name);
        let mut hkey: HKEY = null_mut();
        // SAFETY: HKCU, a 0-terminated subkey, and an out pointer for the key.
        let open_code = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if open_code == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_code != ERROR_SUCCESS {
            return Err(DomainError::PermissionDenied);
        }
        // SAFETY: `hkey` is open, `name` is 0-terminated.
        let del_code = unsafe { RegDeleteValueW(hkey, name.as_ptr()) };
        // SAFETY: `hkey` was opened above and is not used after this.
        unsafe { RegCloseKey(hkey) };
        match del_code {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            _ => Err(DomainError::PermissionDenied),
        }
    }
}
