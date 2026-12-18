use std::{collections::HashMap, sync::Mutex};

use mypikpak_core::settings::{SecretStore, SettingsFuture};
use mypikpak_domain::{error::DomainError, settings::SecretText};

// DSK-REL-2: release builds keep a separate secret-store prefix, mirroring the
// credential slot and `wiring::setup::APP_IDENTIFIER`.
pub const DEV_TARGET_PREFIX: &str = "MyPikPak.Rust.v1.secret.";
pub const RELEASE_TARGET_PREFIX: &str = "MyPikPak.Rust.Release.v1.secret.";
#[cfg(debug_assertions)]
pub const TARGET_PREFIX: &str = DEV_TARGET_PREFIX;
#[cfg(not(debug_assertions))]
pub const TARGET_PREFIX: &str = RELEASE_TARGET_PREFIX;

#[derive(Default)]
pub struct InMemorySecretStore {
    slots: Mutex<HashMap<String, SecretText>>,
}

impl InMemorySecretStore {
    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<String, SecretText>> {
        mypikpak_core::sync::lock(&self.slots)
    }

    fn with_slots<'a, T: Send + 'a>(
        &'a self,
        op: impl FnOnce(&mut HashMap<String, SecretText>) -> T + Send + 'a,
    ) -> SettingsFuture<'a, T> {
        Box::pin(async move {
            let mut slots = self.slots();
            Ok(op(&mut slots))
        })
    }

    pub fn peek(&self, slot: &str) -> Option<String> {
        self.slots()
            .get(slot)
            .map(|secret| secret.expose().to_owned())
    }
}

impl SecretStore for InMemorySecretStore {
    fn set<'a>(&'a self, slot: &'a str, secret: &'a SecretText) -> SettingsFuture<'a, ()> {
        self.with_slots(|slots| {
            slots.insert(slot.to_owned(), secret.clone());
        })
    }

    fn get<'a>(&'a self, slot: &'a str) -> SettingsFuture<'a, Option<SecretText>> {
        self.with_slots(|slots| slots.get(slot).cloned())
    }

    fn clear<'a>(&'a self, slot: &'a str) -> SettingsFuture<'a, ()> {
        self.with_slots(|slots| {
            slots.remove(slot);
        })
    }
}

#[cfg(windows)]
pub use windows_secrets::WindowsSecretStore;

#[cfg(windows)]
mod windows_secrets {
    use windows_sys::Win32::{
        Foundation::{ERROR_NOT_FOUND, GetLastError},
        Security::Credentials::{
            CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
            CredReadW, CredWriteW,
        },
    };

    use super::*;

    #[derive(Default)]
    pub struct WindowsSecretStore;

    impl WindowsSecretStore {
        pub fn new() -> Self {
            Self
        }

        pub fn get_blocking(&self, slot: &str) -> Result<Option<SecretText>, DomainError> {
            read_slot(slot)
        }
    }

    fn target_for(slot: &str) -> Result<Vec<u16>, DomainError> {
        if slot.trim().is_empty() || slot.contains('\0') {
            return Err(DomainError::InvalidInput);
        }
        Ok(format!("{TARGET_PREFIX}{slot}")
            .encode_utf16()
            .chain([0])
            .collect())
    }

    fn secret_io<T: Send + 'static>(
        operation: impl FnOnce() -> Result<T, DomainError> + Send + 'static,
    ) -> SettingsFuture<'static, T> {
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(operation)
                .await
                .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn read_slot(slot: &str) -> Result<Option<SecretText>, DomainError> {
        let target = target_for(slot)?;
        let mut credential = std::ptr::null_mut();
        // Credential Manager owns the returned allocation until CredFree.
        unsafe {
            if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) == 0 {
                return if GetLastError() == ERROR_NOT_FOUND {
                    Ok(None)
                } else {
                    Err(DomainError::StorageFailed)
                };
            }
            let item = &*credential;
            let result = if item.CredentialBlob.is_null() || item.CredentialBlobSize == 0 {
                Ok(None)
            } else {
                let bytes = std::slice::from_raw_parts(
                    item.CredentialBlob,
                    item.CredentialBlobSize as usize,
                );
                String::from_utf8(bytes.to_vec())
                    .map(|text| Some(SecretText::new(text)))
                    .map_err(|_| DomainError::StorageFailed)
            };
            CredFree(credential.cast());
            result
        }
    }

    fn write_slot(slot: &str, secret: &SecretText) -> Result<(), DomainError> {
        let mut target = target_for(slot)?;
        let mut bytes = secret.expose().as_bytes().to_vec();
        let entry = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            CredentialBlob: bytes.as_mut_ptr(),
            CredentialBlobSize: u32::try_from(bytes.len())
                .map_err(|_| DomainError::InvalidInput)?,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        let ok = unsafe { CredWriteW(&entry, 0) };
        if ok == 0 {
            Err(DomainError::StorageFailed)
        } else {
            Ok(())
        }
    }

    fn delete_slot(slot: &str) -> Result<(), DomainError> {
        let target = target_for(slot)?;
        unsafe {
            if CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) != 0
                || GetLastError() == ERROR_NOT_FOUND
            {
                Ok(())
            } else {
                Err(DomainError::StorageFailed)
            }
        }
    }

    impl SecretStore for WindowsSecretStore {
        fn set<'a>(&'a self, slot: &'a str, secret: &'a SecretText) -> SettingsFuture<'a, ()> {
            let slot = slot.to_owned();
            let secret = secret.clone();
            secret_io(move || write_slot(&slot, &secret))
        }

        fn get<'a>(&'a self, slot: &'a str) -> SettingsFuture<'a, Option<SecretText>> {
            let slot = slot.to_owned();
            secret_io(move || read_slot(&slot))
        }

        fn clear<'a>(&'a self, slot: &'a str) -> SettingsFuture<'a, ()> {
            let slot = slot.to_owned();
            secret_io(move || delete_slot(&slot))
        }
    }
}
