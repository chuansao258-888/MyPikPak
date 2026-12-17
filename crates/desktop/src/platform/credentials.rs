use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use mypikpak_core::session::{CredentialStore, PortResult, StoredCredential};
use mypikpak_domain::{error::DomainError, session::AccountScope};
use tokio::sync::oneshot;

// DSK-REL-2: release builds keep a separate Windows credential target so dev and
// release logins stay independent, mirroring `wiring::setup::APP_IDENTIFIER`.
pub const DEV_SLOT: &str = "MyPikPak.Rust.v1";
pub const RELEASE_SLOT: &str = "MyPikPak.Rust.Release.v1";
#[cfg(debug_assertions)]
pub const SLOT: &str = DEV_SLOT;
#[cfg(not(debug_assertions))]
pub const SLOT: &str = RELEASE_SLOT;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum StoreStep {
    Load,
    Save,
    Clear,
    ReadRevocation,
    WriteRevocation,
    RemoveRevocation,
}

pub struct Pause {
    pub entered: oneshot::Receiver<()>,
    pub release: oneshot::Sender<()>,
}

type Gate = (oneshot::Sender<()>, oneshot::Receiver<()>);

#[derive(Default)]
struct FakeState {
    stored: Option<StoredCredential>,
    revocation: Option<AccountScope>,
    calls: Vec<StoreStep>,
    pauses: HashMap<StoreStep, Gate>,
    failures: HashSet<StoreStep>,
}

#[derive(Default)]
pub struct FakeCredentialStore(Mutex<FakeState>);

impl FakeCredentialStore {
    pub fn new(stored: Option<StoredCredential>) -> Self {
        Self(Mutex::new(FakeState {
            stored,
            ..FakeState::default()
        }))
    }

    pub fn pause_next(&self, step: StoreStep) -> Pause {
        let (signal, entered) = oneshot::channel();
        let (release, proceed) = oneshot::channel();
        assert!(
            mypikpak_core::sync::lock(&self.0)
                .pauses
                .insert(step, (signal, proceed))
                .is_none()
        );
        Pause { entered, release }
    }

    pub fn fail_next(&self, step: StoreStep) {
        mypikpak_core::sync::lock(&self.0).failures.insert(step);
    }

    pub fn calls(&self) -> Vec<StoreStep> {
        mypikpak_core::sync::lock(&self.0).calls.clone()
    }

    pub fn account_scope(&self) -> Option<AccountScope> {
        mypikpak_core::sync::lock(&self.0)
            .stored
            .as_ref()
            .map(|cred| cred.account_scope.clone())
    }

    async fn step<T>(
        &self,
        step: StoreStep,
        operation: impl FnOnce(&mut FakeState) -> T,
    ) -> Result<T, DomainError> {
        let (gate, fail) = {
            let mut state = mypikpak_core::sync::lock(&self.0);
            state.calls.push(step);
            (state.pauses.remove(&step), state.failures.remove(&step))
        };
        if let Some((signal, proceed)) = gate {
            let _ = signal.send(());
            let _ = proceed.await;
        }
        if fail {
            return Err(DomainError::StorageFailed);
        }
        Ok(operation(&mut mypikpak_core::sync::lock(&self.0)))
    }
}

impl CredentialStore for FakeCredentialStore {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        Box::pin(self.step(StoreStep::Load, |state| state.stored.clone()))
    }

    fn save<'a>(&'a self, credential: &'a StoredCredential) -> PortResult<'a, ()> {
        Box::pin(self.step(StoreStep::Save, |state| {
            state.stored = Some(credential.clone())
        }))
    }

    fn clear(&self) -> PortResult<'_, ()> {
        Box::pin(self.step(StoreStep::Clear, |state| state.stored = None))
    }

    fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
        Box::pin(self.step(StoreStep::ReadRevocation, |state| state.revocation.clone()))
    }

    fn write_revocation<'a>(&'a self, scope: &'a AccountScope) -> PortResult<'a, ()> {
        Box::pin(self.step(StoreStep::WriteRevocation, |state| {
            state.revocation = Some(scope.clone())
        }))
    }

    fn remove_revocation(&self) -> PortResult<'_, ()> {
        Box::pin(self.step(StoreStep::RemoveRevocation, |state| state.revocation = None))
    }
}

#[cfg(windows)]
pub use windows_store::WindowsCredentialStore;

#[cfg(windows)]
mod windows_store {
    use serde::{Deserialize, Serialize};
    use std::{
        fs::{self, File, OpenOptions},
        io::{self, Write},
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
        time::UNIX_EPOCH,
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_NOT_FOUND, GetLastError},
        Security::Credentials::{
            CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
            CredReadW, CredWriteW,
        },
    };

    use super::*;

    static TEMP_ID: AtomicU64 = AtomicU64::new(0);

    pub struct WindowsCredentialStore {
        marker_path: PathBuf,
    }

    #[derive(Deserialize, Serialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct RevocationMarker {
        account_scope: AccountScope,
        timestamp: u64,
    }

    impl WindowsCredentialStore {
        pub fn new(app_data: PathBuf) -> Self {
            Self {
                marker_path: app_data.join("session-revoked.json"),
            }
        }
    }

    fn store_io<T: Send + 'static>(
        operation: impl FnOnce() -> Result<T, DomainError> + Send + 'static,
    ) -> PortResult<'static, T> {
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(operation)
                .await
                .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn target() -> Vec<u16> {
        SLOT.encode_utf16().chain([0]).collect()
    }

    fn load() -> Result<Option<StoredCredential>, DomainError> {
        let target = target();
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
                Err(DomainError::StorageFailed)
            } else {
                let bytes = std::slice::from_raw_parts(
                    item.CredentialBlob,
                    item.CredentialBlobSize as usize,
                );
                serde_json::from_slice(bytes)
                    .map(Some)
                    .map_err(|_| DomainError::StorageFailed)
            };
            CredFree(credential.cast());
            result
        }
    }

    fn save(credential: &StoredCredential) -> Result<(), DomainError> {
        let mut bytes = serde_json::to_vec(credential).map_err(|_| DomainError::StorageFailed)?;
        let mut target = target();
        let entry = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            CredentialBlob: bytes.as_mut_ptr(),
            CredentialBlobSize: u32::try_from(bytes.len())
                .map_err(|_| DomainError::StorageFailed)?,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // The target and blob remain valid for the synchronous Win32 call.
        let success = unsafe { CredWriteW(&entry, 0) };
        if success == 0 {
            Err(DomainError::StorageFailed)
        } else {
            Ok(())
        }
    }

    fn clear() -> Result<(), DomainError> {
        let target = target();
        // The target remains valid for the call and is confined to the rewrite namespace.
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

    fn read_marker(path: &Path) -> Result<Option<AccountScope>, DomainError> {
        match File::open(path) {
            Ok(file) => serde_json::from_reader::<_, RevocationMarker>(file)
                .map(|marker| Some(marker.account_scope))
                .map_err(|_| DomainError::StorageFailed),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(DomainError::StorageFailed),
        }
    }

    fn write_marker(path: &Path, scope: AccountScope) -> Result<(), DomainError> {
        let timestamp = crate::platform::clock::now_utc()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| DomainError::StorageFailed)?
            .as_secs();
        let parent = path.parent().ok_or(DomainError::StorageFailed)?;
        fs::create_dir_all(parent).map_err(|_| DomainError::StorageFailed)?;
        let temp = parent.join(format!(
            ".session-revoked-{}-{}.tmp",
            std::process::id(),
            TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let bytes = serde_json::to_vec(&RevocationMarker {
            account_scope: scope,
            timestamp,
        })
        .map_err(|_| DomainError::StorageFailed)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|_| DomainError::StorageFailed)?;
        let written = file.write_all(&bytes).and_then(|()| file.sync_all());
        drop(file);
        let installed = written.and_then(|()| fs::rename(&temp, path));
        if installed.is_err() {
            let _ = fs::remove_file(&temp);
        }
        installed.map_err(|_| DomainError::StorageFailed)
    }

    fn remove_marker(path: &Path) -> Result<(), DomainError> {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(DomainError::StorageFailed),
        }
    }

    impl CredentialStore for WindowsCredentialStore {
        fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
            store_io(load)
        }

        fn save<'a>(&'a self, credential: &'a StoredCredential) -> PortResult<'a, ()> {
            let credential = credential.clone();
            store_io(move || save(&credential))
        }

        fn clear(&self) -> PortResult<'_, ()> {
            store_io(clear)
        }

        fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
            let path = self.marker_path.clone();
            store_io(move || read_marker(&path))
        }

        fn write_revocation<'a>(&'a self, scope: &'a AccountScope) -> PortResult<'a, ()> {
            let path = self.marker_path.clone();
            let scope = scope.clone();
            store_io(move || write_marker(&path, scope))
        }

        fn remove_revocation(&self) -> PortResult<'_, ()> {
            let path = self.marker_path.clone();
            store_io(move || remove_marker(&path))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn disk_marker_replaces_atomically_with_only_scope_and_timestamp() {
            let dir = std::env::temp_dir().join(format!("mypikpak-marker-{}", std::process::id()));
            let path = dir.join("session-revoked.json");
            fs::create_dir(&dir).unwrap();
            write_marker(&path, "scope-a".into()).unwrap();
            write_marker(&path, "scope-b".into()).unwrap();
            assert_eq!(read_marker(&path).unwrap().as_deref(), Some("scope-b"));
            let value: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(value.as_object().unwrap().len(), 2);
            assert_eq!(value["accountScope"], "scope-b");
            assert!(value["timestamp"].as_u64().unwrap() > 0);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
            remove_marker(&path).unwrap();
            fs::remove_dir(&dir).unwrap();
        }
    }
}
