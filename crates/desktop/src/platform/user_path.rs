//! CLI-R2: the install folder in `Path` of the user (HKCU). Every other entry
//! stays byte for byte, the type of the value too.

use mypikpak_domain::error::DomainError;

/// Default HKCU subkey for user environment variables.
pub const ENVIRONMENT_SUBKEY: &str = "Environment";
/// Default value name for the user search path.
pub const PATH_VALUE_NAME: &str = "Path";
/// Windows `REG_SZ`.
pub const REG_SZ_TYPE: u32 = 1;
/// Windows `REG_EXPAND_SZ`.
pub const REG_EXPAND_SZ_TYPE: u32 = 2;

const SEMI: u16 = b';' as u16;

/// Raw registry string value: type tag plus UTF-16 code units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawPathValue {
    pub reg_type: u32,
    pub data: Vec<u16>,
}

impl RawPathValue {
    /// Decodes raw little-endian registry bytes into UTF-16 code units.
    /// Rejects non-string types and odd byte lengths.
    pub fn decode_raw_bytes(reg_type: u32, bytes: &[u8]) -> Result<Self, DomainError> {
        if reg_type != REG_SZ_TYPE && reg_type != REG_EXPAND_SZ_TYPE {
            return Err(DomainError::InvalidInput);
        }
        if !bytes.len().is_multiple_of(2) {
            return Err(DomainError::InvalidInput);
        }
        let data = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        Ok(Self { reg_type, data })
    }

    /// Encodes the UTF-16 code units as little-endian registry bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.data.len() * 2);
        for unit in &self.data {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out
    }
}

fn validate_value(value: &RawPathValue) -> Result<(u32, &[u16]), DomainError> {
    if value.reg_type != REG_SZ_TYPE && value.reg_type != REG_EXPAND_SZ_TYPE {
        return Err(DomainError::InvalidInput);
    }
    let body = value.data.strip_suffix(&[0]).unwrap_or(&value.data);
    if body.contains(&0) {
        return Err(DomainError::InvalidInput);
    }
    if String::from_utf16(body).is_err() {
        return Err(DomainError::InvalidInput);
    }
    Ok((value.reg_type, body))
}

fn clean_folder(folder: &str) -> Result<String, DomainError> {
    let unquoted = folder
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(folder);
    let trimmed = unquoted.trim_end_matches('\\');
    if trimmed.is_empty() {
        return Err(DomainError::InvalidInput);
    }
    Ok(trimmed.to_owned())
}

fn normalize_for_compare(text: &str) -> String {
    let unquoted = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(text);
    unquoted.trim_end_matches('\\').to_lowercase()
}

fn segment_matches(segment: &[u16], normalized_folder: &str) -> bool {
    String::from_utf16(segment).is_ok_and(|text| normalize_for_compare(&text) == normalized_folder)
}

/// CLI-R2: appends `folder` to `value` once at the end. Returns `Ok(None)`
/// when the entry is already present so nothing is written. Keeps other
/// entries, empty value, trailing `;`, `%VAR%` and the registry type intact.
pub fn with_entry(
    value: Option<&RawPathValue>,
    folder: &str,
) -> Result<Option<RawPathValue>, DomainError> {
    let clean = clean_folder(folder)?;
    let norm = clean.to_lowercase();
    let entry_units: Vec<u16> = clean.encode_utf16().collect();

    let Some(raw) = value else {
        let mut data = entry_units;
        data.push(0);
        return Ok(Some(RawPathValue {
            reg_type: REG_EXPAND_SZ_TYPE,
            data,
        }));
    };

    let (reg_type, body) = validate_value(raw)?;
    if body
        .split(|&unit| unit == SEMI)
        .any(|seg| segment_matches(seg, &norm))
    {
        return Ok(None);
    }

    let mut data = Vec::with_capacity(body.len() + 2 + entry_units.len());
    data.extend_from_slice(body);
    if !body.is_empty() && body.last() != Some(&SEMI) {
        data.push(SEMI);
    }
    data.extend_from_slice(&entry_units);
    data.push(0);
    Ok(Some(RawPathValue { reg_type, data }))
}

/// CLI-R2: removes every entry matching `folder` from `value`. Returns
/// `Ok(None)` when absent so nothing is written. Keeps other entries byte for
/// byte, trailing `;` when other entries remain, `%VAR%` and the registry type.
pub fn without_entry(
    value: Option<&RawPathValue>,
    folder: &str,
) -> Result<Option<RawPathValue>, DomainError> {
    let norm = clean_folder(folder)?.to_lowercase();
    let Some(raw) = value else {
        return Ok(None);
    };

    let (reg_type, body) = validate_value(raw)?;
    let parts: Vec<&[u16]> = body.split(|&unit| unit == SEMI).collect();
    if !parts.iter().any(|seg| segment_matches(seg, &norm)) {
        return Ok(None);
    }

    let kept: Vec<&[u16]> = parts
        .into_iter()
        .filter(|seg| !segment_matches(seg, &norm))
        .collect();

    let mut data = Vec::new();
    for (index, part) in kept.iter().enumerate() {
        if index > 0 {
            data.push(SEMI);
        }
        data.extend_from_slice(part);
    }
    data.push(0);
    Ok(Some(RawPathValue { reg_type, data }))
}

/// Reads the raw registry value under `HKCU\<subkey>\<value_name>`.
/// Returns `Ok(None)` when the key or value does not exist.
pub fn read_path_value_at(
    subkey: &str,
    value_name: &str,
) -> Result<Option<RawPathValue>, DomainError> {
    #[cfg(windows)]
    {
        windows_user_path::read_path_value_at(subkey, value_name)
    }
    #[cfg(not(windows))]
    {
        let _ = (subkey, value_name);
        Err(DomainError::PermissionDenied)
    }
}

/// Writes `value` in one `RegSetValueExW` call under `HKCU\<subkey>\<value_name>`.
pub fn write_path_value_at(
    subkey: &str,
    value_name: &str,
    value: &RawPathValue,
) -> Result<(), DomainError> {
    #[cfg(windows)]
    {
        windows_user_path::write_path_value_at(subkey, value_name, value)
    }
    #[cfg(not(windows))]
    {
        let _ = (subkey, value_name, value);
        Err(DomainError::PermissionDenied)
    }
}

/// Reads `HKCU\<subkey>\<value_name>`, applies `with_entry`/`without_entry`,
/// writes only when something changed, and broadcasts `WM_SETTINGCHANGE` when
/// `broadcast` is true. Returns `Ok(true)` if written, `Ok(false)` if unchanged.
pub fn set_entry_at(
    subkey: &str,
    value_name: &str,
    folder: &str,
    present: bool,
    broadcast: bool,
) -> Result<bool, DomainError> {
    let current = read_path_value_at(subkey, value_name)?;
    let next = if present {
        with_entry(current.as_ref(), folder)?
    } else {
        without_entry(current.as_ref(), folder)?
    };
    let Some(value) = next else {
        return Ok(false);
    };
    write_path_value_at(subkey, value_name, &value)?;
    if broadcast {
        broadcast_environment_change();
    }
    Ok(true)
}

/// Adds `folder` to the user's `Path` under `HKCU\Environment` if absent.
pub fn add_to_user_path(folder: &str) -> Result<bool, DomainError> {
    set_entry_at(ENVIRONMENT_SUBKEY, PATH_VALUE_NAME, folder, true, true)
}

/// Removes `folder` from the user's `Path` under `HKCU\Environment` if present.
pub fn remove_from_user_path(folder: &str) -> Result<bool, DomainError> {
    set_entry_at(ENVIRONMENT_SUBKEY, PATH_VALUE_NAME, folder, false, true)
}

/// Runs [`add_to_user_path`] on the blocking pool.
pub async fn add_to_user_path_blocking(folder: String) -> Result<bool, DomainError> {
    crate::platform::blocking_future(
        move || add_to_user_path(&folder),
        Err(DomainError::PermissionDenied),
    )
    .await
}

/// Runs [`remove_from_user_path`] on the blocking pool.
pub async fn remove_from_user_path_blocking(folder: String) -> Result<bool, DomainError> {
    crate::platform::blocking_future(
        move || remove_from_user_path(&folder),
        Err(DomainError::PermissionDenied),
    )
    .await
}

/// Notifies running processes that the user environment changed, with a short timeout.
pub fn broadcast_environment_change() {
    #[cfg(windows)]
    windows_user_path::broadcast_environment_change();
}

/// Encodes a Rust string as a NUL-terminated UTF-16 buffer for Win32 calls.
#[cfg(windows)]
pub(crate) fn wide_nul(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

/// Writes raw bytes of `reg_type` to `HKCU\<subkey>\<value_name>` in one call.
#[cfg(windows)]
pub(crate) fn write_hkcu_raw_value(
    subkey: &str,
    value_name: &str,
    reg_type: u32,
    bytes: &[u8],
) -> Result<(), DomainError> {
    windows_user_path::write_hkcu_raw_value(subkey, value_name, reg_type, bytes)
}

#[cfg(windows)]
mod windows_user_path {
    use super::*;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
            RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
        },
        UI::WindowsAndMessaging::{
            HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
        },
    };

    // reuse-ignore: reads raw REG_SZ/REG_EXPAND_SZ UTF-16 bytes via RegQueryValueExW; distinct from DWORD read/delete
    pub(super) fn read_path_value_at(
        subkey: &str,
        value_name: &str,
    ) -> Result<Option<RawPathValue>, DomainError> {
        let path = wide_nul(subkey);
        let name = wide_nul(value_name);
        let mut hkey: HKEY = null_mut();
        // SAFETY: HKCU, 0-terminated subkey, out handle pointer.
        let open_code = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut hkey,
            )
        };
        if open_code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if open_code != ERROR_SUCCESS {
            return Err(DomainError::PermissionDenied);
        }

        let mut reg_type = 0_u32;
        let mut byte_len = 0_u32;
        // SAFETY: `hkey` is open, `name` is 0-terminated, querying size only.
        let size_code = unsafe {
            RegQueryValueExW(
                hkey,
                name.as_ptr(),
                null_mut(),
                &mut reg_type,
                null_mut(),
                &mut byte_len,
            )
        };
        if size_code == ERROR_FILE_NOT_FOUND {
            // SAFETY: `hkey` was opened above.
            unsafe { RegCloseKey(hkey) };
            return Ok(None);
        }
        if size_code != ERROR_SUCCESS {
            // SAFETY: `hkey` was opened above.
            unsafe { RegCloseKey(hkey) };
            return Err(DomainError::PermissionDenied);
        }
        if reg_type != REG_SZ_TYPE && reg_type != REG_EXPAND_SZ_TYPE {
            // SAFETY: `hkey` was opened above.
            unsafe { RegCloseKey(hkey) };
            return Err(DomainError::InvalidInput);
        }

        let mut buf = vec![0_u8; byte_len as usize];
        let mut read_len = byte_len;
        // SAFETY: `hkey` is open, `buf` holds `read_len` writable bytes.
        let read_code = unsafe {
            RegQueryValueExW(
                hkey,
                name.as_ptr(),
                null_mut(),
                &mut reg_type,
                buf.as_mut_ptr(),
                &mut read_len,
            )
        };
        // SAFETY: `hkey` was opened above and is not used after this.
        unsafe { RegCloseKey(hkey) };
        if read_code != ERROR_SUCCESS {
            return Err(DomainError::InvalidInput);
        }
        buf.truncate(read_len as usize);
        RawPathValue::decode_raw_bytes(reg_type, &buf).map(Some)
    }

    // reuse-ignore: shared HKCU RegSetValueExW writer reused by both user_path and cli_switch
    pub(super) fn write_hkcu_raw_value(
        subkey: &str,
        value_name: &str,
        reg_type: u32,
        bytes: &[u8],
    ) -> Result<(), DomainError> {
        let path = wide_nul(subkey);
        let name = wide_nul(value_name);
        let byte_len = u32::try_from(bytes.len()).map_err(|_| DomainError::InvalidInput)?;
        let mut hkey: HKEY = null_mut();
        // SAFETY: HKCU, 0-terminated subkey, out handle pointer.
        let create_code = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                null(),
                &mut hkey,
                null_mut(),
            )
        };
        if create_code != ERROR_SUCCESS {
            return Err(DomainError::PermissionDenied);
        }
        // SAFETY: `hkey` is open, `name` is 0-terminated, `bytes` has `byte_len` bytes.
        let write_code =
            unsafe { RegSetValueExW(hkey, name.as_ptr(), 0, reg_type, bytes.as_ptr(), byte_len) };
        // SAFETY: `hkey` was opened above and is not used after this.
        unsafe { RegCloseKey(hkey) };
        if write_code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(DomainError::PermissionDenied)
        }
    }

    pub(super) fn write_path_value_at(
        subkey: &str,
        value_name: &str,
        value: &RawPathValue,
    ) -> Result<(), DomainError> {
        write_hkcu_raw_value(subkey, value_name, value.reg_type, &value.to_bytes())
    }

    pub(super) fn broadcast_environment_change() {
        let environment = wide_nul(ENVIRONMENT_SUBKEY);
        let mut result: usize = 0;
        // SAFETY: `environment` is 0-terminated UTF-16 and lives for the whole call.
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                environment.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                crate::limits::USER_PATH_BROADCAST_TIMEOUT_MS,
                &mut result,
            );
        }
    }
}
