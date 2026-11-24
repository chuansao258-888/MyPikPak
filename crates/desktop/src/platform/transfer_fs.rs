use mypikpak_core::transfers::ports::{
    CandidateState, CommitOutcome, DeleteOutcome, PreparedCommit, RevealOutcome, SegmentedWriter,
    StagingWriter, TransferFileSystem, TransferFuture,
};
use mypikpak_domain::{
    error::DomainError,
    transfers::{FileIdentity, FinalFile, PrivatePath, StagingFile, TransferId},
};

/// Login-only assemblies carry no transfer filesystem; every operation fails
/// closed. Transfer commands reject on the missing store before reaching it.
pub struct DisabledFs;

macro_rules! disabled {
    ($name:ident($($arg:ident: $ty:ty),* $(,)?) -> $out:ty) => {
        fn $name<'a>(&'a self, $($arg: $ty),*) -> TransferFuture<'a, $out> {
            $(let _ = $arg;)*
            Box::pin(async { Err(DomainError::FileFailed) })
        }
    };
}

impl TransferFileSystem for DisabledFs {
    disabled!(create_staging(id: &'a TransferId, owner: &'a str) -> StagingFile);
    disabled!(staging_size(path: &'a PrivatePath) -> Option<u64>);
    disabled!(file_identity(path: &'a PrivatePath) -> Option<FileIdentity>);
    disabled!(open_append(path: &'a PrivatePath, offset: u64) -> Box<dyn StagingWriter>);
    disabled!(
        prepare_commit(
            staging: &'a StagingFile,
            destination: &'a PrivatePath,
            relative_dir: &'a str,
            owner: &'a str,
        ) -> PreparedCommit
    );
    disabled!(
        finalize_commit(
            prepared: &'a PreparedCommit,
            destination: &'a PrivatePath,
            relative_dir: &'a str,
            candidate: &'a str,
        ) -> CommitOutcome
    );
    disabled!(discard_prepared(prepared: &'a PreparedCommit) -> ());
    disabled!(
        discard_orphan_prepared(
            destination: &'a PrivatePath,
            id: &'a TransferId,
            owner: &'a str,
        ) -> ()
    );
    disabled!(delete_owned_staging(staging: &'a StagingFile) -> ());
    disabled!(delete_completed(file: &'a FinalFile) -> DeleteOutcome);
    disabled!(create_directory(destination: &'a PrivatePath, relative_dir: &'a str) -> ());
    disabled!(
        inspect_candidate(
            destination: &'a PrivatePath,
            relative_dir: &'a str,
            candidate: &'a str,
        ) -> CandidateState
    );
    disabled!(reveal(file: &'a FinalFile) -> RevealOutcome);
}

#[cfg(windows)]
pub use windows_fs::{Revealer, ShellRevealer, WindowsTransferFs};

#[cfg(windows)]
mod windows_fs {
    use super::*;
    use std::{
        fs::{File, OpenOptions},
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        path::{Path, PathBuf},
        sync::Arc,
    };
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_FILE_NOT_FOUND,
            ERROR_PATH_NOT_FOUND, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
            INVALID_HANDLE_VALUE,
        },
        Storage::FileSystem::{
            CREATE_NEW, CreateFileW, DELETE, DeleteFileW, FILE_ATTRIBUTE_NORMAL, FILE_BEGIN,
            FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_GENERIC_WRITE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            FileDispositionInfo, FlushFileBuffers, GetFileAttributesW, GetFileInformationByHandle,
            GetFileSizeEx, INVALID_FILE_ATTRIBUTES, MoveFileExW, OPEN_EXISTING, RemoveDirectoryW,
            SetEndOfFile, SetFileInformationByHandle, SetFilePointerEx, WriteFile,
        },
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems},
    };

    const PREPARED_DIR: &str = ".mypikpak-staging";

    pub trait Revealer: Send + Sync {
        fn reveal(&self, path: &Path) -> Result<RevealOutcome, DomainError>;
    }

    pub struct ShellRevealer;

    impl Revealer for ShellRevealer {
        fn reveal(&self, path: &Path) -> Result<RevealOutcome, DomainError> {
            // spawn_blocking threads have no COM apartment; the shell call needs STA.
            let initialized =
                unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
            let pidl = unsafe { ILCreateFromPathW(wide(&path.to_string_lossy()).as_ptr()) };
            let outcome = if pidl.is_null() {
                Ok(RevealOutcome::MissingOrReplaced)
            } else {
                let status = unsafe { SHOpenFolderAndSelectItems(pidl, 0, std::ptr::null(), 0) };
                unsafe { ILFree(pidl) };
                if status >= 0 {
                    Ok(RevealOutcome::Revealed)
                } else {
                    Err(DomainError::FileFailed)
                }
            };
            // S_OK/S_FALSE both require a balancing CoUninitialize; RPC_E_CHANGED_MODE does not.
            if initialized >= 0 {
                unsafe { CoUninitialize() };
            }
            outcome
        }
    }

    pub struct WindowsTransferFs {
        staging_root: PathBuf,
        revealer: Arc<dyn Revealer>,
    }

    impl WindowsTransferFs {
        pub fn new(staging_root: PathBuf, revealer: Arc<dyn Revealer>) -> Self {
            Self {
                staging_root,
                revealer,
            }
        }
    }

    fn fs_io<T: Send + 'static>(
        operation: impl FnOnce() -> Result<T, DomainError> + Send + 'static,
    ) -> TransferFuture<'static, T> {
        Box::pin(async move {
            tokio::task::spawn_blocking(operation)
                .await
                .map_err(|_| DomainError::FileFailed)?
        })
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn open(
        path: &Path,
        access: u32,
        share: u32,
        disposition: u32,
        flags: u32,
    ) -> Result<HANDLE, DomainError> {
        let handle = unsafe {
            CreateFileW(
                wide(&path.to_string_lossy()).as_ptr(),
                access,
                share,
                std::ptr::null(),
                disposition,
                flags,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            Err(DomainError::FileFailed)
        } else {
            Ok(handle)
        }
    }

    fn handle_identity(handle: HANDLE) -> Option<FileIdentity> {
        let mut info = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
            return None;
        }
        Some(FileIdentity {
            volume_serial: format!("{:08x}", info.dwVolumeSerialNumber),
            file_index: format!(
                "{:016x}",
                ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64
            ),
        })
    }

    fn path_identity(path: &Path) -> Option<FileIdentity> {
        let handle = open(
            path,
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
        )
        .ok()?;
        let identity = handle_identity(handle);
        unsafe { CloseHandle(handle) };
        identity
    }

    fn path_size(path: &Path) -> Option<u64> {
        let attributes = unsafe { GetFileAttributesW(wide(&path.to_string_lossy()).as_ptr()) };
        if attributes == INVALID_FILE_ATTRIBUTES || attributes & 0x10 != 0 {
            return None;
        }
        let handle = open(
            path,
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
        )
        .ok()?;
        let mut size = 0i64;
        let ok = unsafe { GetFileSizeEx(handle, &mut size) };
        unsafe { CloseHandle(handle) };
        (ok != 0 && size >= 0).then_some(size as u64)
    }

    fn volume_serial(path: &Path) -> Option<u32> {
        let handle = open(
            path,
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
        )
        .ok()?;
        let mut info = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetFileInformationByHandle(handle, &mut info) };
        unsafe { CloseHandle(handle) };
        (ok != 0).then_some(info.dwVolumeSerialNumber)
    }

    fn remove_file_if_exists(path: &Path) -> Result<(), DomainError> {
        if unsafe { DeleteFileW(wide(&path.to_string_lossy()).as_ptr()) } != 0 {
            return Ok(());
        }
        match unsafe { GetLastError() } {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
            _ => Err(DomainError::FileFailed),
        }
    }

    fn delete_matching(path: &Path, expected: &FileIdentity) -> Result<DeleteOutcome, DomainError> {
        let handle = match open(
            path,
            DELETE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT,
        ) {
            Ok(handle) => unsafe { OwnedHandle::from_raw_handle(handle) },
            Err(error) => match unsafe { GetLastError() } {
                ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => return Ok(DeleteOutcome::Missing),
                _ => return Err(error),
            },
        };
        let raw = handle.as_raw_handle();
        if handle_identity(raw).as_ref() != Some(expected) {
            return Ok(DeleteOutcome::IdentityMismatch);
        }
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        let deleted = unsafe {
            SetFileInformationByHandle(
                raw,
                FileDispositionInfo,
                (&raw const disposition).cast(),
                std::mem::size_of_val(&disposition) as u32,
            )
        };
        if deleted == 0 {
            return Err(DomainError::FileFailed);
        }
        Ok(DeleteOutcome::Deleted)
    }

    fn remove_dir_if_empty(path: &Path) {
        unsafe { RemoveDirectoryW(wide(&path.to_string_lossy()).as_ptr()) };
    }

    fn prepared_dir(destination: &PrivatePath) -> PathBuf {
        Path::new(&destination.0).join(PREPARED_DIR)
    }

    fn staging_name(id: &TransferId, owner: &str) -> String {
        format!("{}-{owner}.part", id.0)
    }

    struct HandleWriter {
        handle: Arc<OwnedHandle>,
    }

    impl StagingWriter for HandleWriter {
        fn append<'a>(&'a mut self, bytes: &'a [u8]) -> TransferFuture<'a, ()> {
            let handle = Arc::clone(&self.handle);
            Box::pin(async move {
                let bytes = bytes.to_vec();
                fs_io(move || {
                    let mut written_total = 0usize;
                    while written_total < bytes.len() {
                        let mut written = 0u32;
                        let chunk = &bytes[written_total..];
                        let ok = unsafe {
                            WriteFile(
                                handle.as_raw_handle(),
                                chunk.as_ptr(),
                                chunk.len().min(u32::MAX as usize) as u32,
                                &mut written,
                                std::ptr::null_mut(),
                            )
                        };
                        if ok == 0 || written == 0 {
                            return Err(DomainError::FileFailed);
                        }
                        written_total += written as usize;
                    }
                    Ok(())
                })
                .await
            })
        }

        fn sync_data<'a>(&'a mut self) -> TransferFuture<'a, Option<FileIdentity>> {
            let handle = Arc::clone(&self.handle);
            fs_io(move || {
                if unsafe { FlushFileBuffers(handle.as_raw_handle()) } == 0 {
                    return Err(DomainError::FileFailed);
                }
                Ok(handle_identity(handle.as_raw_handle()))
            })
        }

        fn close(self: Box<Self>) -> TransferFuture<'static, ()> {
            Box::pin(async move {
                drop(self);
                Ok(())
            })
        }
    }

    struct HandleSegmentedWriter {
        file: Arc<File>,
    }

    impl SegmentedWriter for HandleSegmentedWriter {
        fn write_at<'a>(&'a self, offset: u64, bytes: &'a [u8]) -> TransferFuture<'a, ()> {
            use std::os::windows::fs::FileExt;
            let file = Arc::clone(&self.file);
            let bytes = bytes.to_vec();
            Box::pin(async move {
                fs_io(move || {
                    let mut written = 0usize;
                    while written < bytes.len() {
                        let count = file
                            .seek_write(&bytes[written..], offset + written as u64)
                            .map_err(|_| DomainError::FileFailed)?;
                        if count == 0 {
                            return Err(DomainError::FileFailed);
                        }
                        written += count;
                    }
                    Ok(())
                })
                .await
            })
        }

        fn sync_data<'a>(&'a self) -> TransferFuture<'a, Option<FileIdentity>> {
            let file = Arc::clone(&self.file);
            fs_io(move || {
                file.sync_data().map_err(|_| DomainError::FileFailed)?;
                Ok(handle_identity(file.as_raw_handle()))
            })
        }

        fn close(self: Arc<Self>) -> TransferFuture<'static, ()> {
            Box::pin(async move {
                drop(self);
                Ok(())
            })
        }
    }

    impl TransferFileSystem for WindowsTransferFs {
        fn create_staging<'a>(
            &'a self,
            id: &'a TransferId,
            owner: &'a str,
        ) -> TransferFuture<'a, StagingFile> {
            let root = self.staging_root.clone();
            let name = staging_name(id, owner);
            let owner = owner.to_owned();
            fs_io(move || {
                std::fs::create_dir_all(&root).map_err(|_| DomainError::FileFailed)?;
                let path = root.join(&name);
                let handle = open(
                    &path,
                    GENERIC_WRITE,
                    FILE_SHARE_READ,
                    CREATE_NEW,
                    FILE_ATTRIBUTE_NORMAL,
                )?;
                let identity = handle_identity(handle);
                unsafe { CloseHandle(handle) };
                Ok(StagingFile {
                    path: PrivatePath(path.to_string_lossy().into_owned()),
                    owner,
                    identity,
                })
            })
        }

        fn staging_size<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, Option<u64>> {
            let path = PathBuf::from(&path.0);
            fs_io(move || Ok(path_size(&path)))
        }

        fn file_identity<'a>(
            &'a self,
            path: &'a PrivatePath,
        ) -> TransferFuture<'a, Option<FileIdentity>> {
            let path = PathBuf::from(&path.0);
            fs_io(move || Ok(path_identity(&path)))
        }

        fn open_append<'a>(
            &'a self,
            path: &'a PrivatePath,
            offset: u64,
        ) -> TransferFuture<'a, Box<dyn StagingWriter>> {
            let path = PathBuf::from(&path.0);
            fs_io(move || {
                let handle = open(
                    &path,
                    FILE_GENERIC_WRITE,
                    FILE_SHARE_READ,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                )?;
                let mut size = 0i64;
                let sized = unsafe { GetFileSizeEx(handle, &mut size) } != 0;
                if !sized || (size as u64) < offset {
                    unsafe { CloseHandle(handle) };
                    return Err(DomainError::FileFailed);
                }
                let positioned = unsafe {
                    SetFilePointerEx(handle, offset as i64, std::ptr::null_mut(), FILE_BEGIN)
                } != 0;
                let truncated = unsafe { SetEndOfFile(handle) } != 0;
                if !positioned || !truncated {
                    unsafe { CloseHandle(handle) };
                    return Err(DomainError::FileFailed);
                }
                Ok(Box::new(HandleWriter {
                    handle: Arc::new(unsafe { OwnedHandle::from_raw_handle(handle) }),
                }) as Box<dyn StagingWriter>)
            })
        }

        fn open_segmented<'a>(
            &'a self,
            path: &'a PrivatePath,
            total_size: u64,
        ) -> TransferFuture<'a, Arc<dyn SegmentedWriter>> {
            let path = PathBuf::from(&path.0);
            fs_io(move || {
                let handle = open(
                    &path,
                    FILE_GENERIC_WRITE,
                    FILE_SHARE_READ,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                )?;
                let positioned = unsafe {
                    SetFilePointerEx(handle, total_size as i64, std::ptr::null_mut(), FILE_BEGIN)
                } != 0;
                let sized = unsafe { SetEndOfFile(handle) } != 0;
                if !positioned || !sized {
                    unsafe { CloseHandle(handle) };
                    return Err(DomainError::FileFailed);
                }
                let file = unsafe { File::from_raw_handle(handle) };
                Ok(Arc::new(HandleSegmentedWriter {
                    file: Arc::new(file),
                }) as Arc<dyn SegmentedWriter>)
            })
        }

        fn prepare_commit<'a>(
            &'a self,
            staging: &'a StagingFile,
            destination: &'a PrivatePath,
            relative_dir: &'a str,
            _owner: &'a str,
        ) -> TransferFuture<'a, PreparedCommit> {
            let staging_path = PathBuf::from(&staging.path.0);
            let staging = staging.clone();
            let destination = destination.clone();
            let relative_dir = relative_dir.to_owned();
            fs_io(move || {
                if path_size(&staging_path).is_none() {
                    return Err(DomainError::FileFailed);
                }
                let dest_dir = Path::new(&destination.0).join(&relative_dir);
                let same_volume = match (volume_serial(&staging_path), volume_serial(&dest_dir)) {
                    (Some(source), Some(target)) => source == target,
                    _ => false,
                };
                if same_volume {
                    return Ok(PreparedCommit {
                        source_path: staging.path.clone(),
                        source_identity: path_identity(&staging_path),
                        cross_volume: false,
                    });
                }
                let dir = prepared_dir(&destination);
                std::fs::create_dir_all(&dir).map_err(|_| DomainError::FileFailed)?;
                let name = staging_path
                    .file_name()
                    .ok_or(DomainError::FileFailed)?
                    .to_owned();
                let target = dir.join(name);
                let mut source = File::open(&staging_path).map_err(|_| DomainError::FileFailed)?;
                let mut copy = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)
                    .map_err(|_| DomainError::FileFailed)?;
                std::io::copy(&mut source, &mut copy)
                    .and_then(|_| copy.sync_all())
                    .map_err(|_| DomainError::FileFailed)?;
                let source_identity = handle_identity(copy.as_raw_handle());
                Ok(PreparedCommit {
                    source_path: PrivatePath(target.to_string_lossy().into_owned()),
                    source_identity,
                    cross_volume: true,
                })
            })
        }

        fn finalize_commit<'a>(
            &'a self,
            prepared: &'a PreparedCommit,
            destination: &'a PrivatePath,
            relative_dir: &'a str,
            candidate: &'a str,
        ) -> TransferFuture<'a, CommitOutcome> {
            let source = PathBuf::from(&prepared.source_path.0);
            let expected = prepared.source_identity.clone();
            let cross_volume = prepared.cross_volume;
            let target = Path::new(&destination.0).join(relative_dir).join(candidate);
            fs_io(move || {
                if expected.is_some() && path_identity(&source) != expected {
                    return Err(DomainError::FileFailed);
                }
                // No REPLACE_EXISTING: an existing target always wins.
                let moved = unsafe {
                    MoveFileExW(
                        wide(&source.to_string_lossy()).as_ptr(),
                        wide(&target.to_string_lossy()).as_ptr(),
                        0,
                    )
                };
                if moved != 0 {
                    if cross_volume && let Some(parent) = source.parent() {
                        remove_dir_if_empty(parent);
                    }
                    return Ok(CommitOutcome::Committed(FinalFile {
                        path: PrivatePath(target.to_string_lossy().into_owned()),
                        identity: path_identity(&target),
                    }));
                }
                match unsafe { GetLastError() } {
                    ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS => Ok(CommitOutcome::NameTaken),
                    _ if unsafe {
                        GetFileAttributesW(wide(&target.to_string_lossy()).as_ptr())
                    } != INVALID_FILE_ATTRIBUTES =>
                    {
                        Ok(CommitOutcome::NameTaken)
                    }
                    _ => Err(DomainError::FileFailed),
                }
            })
        }

        fn discard_prepared<'a>(&'a self, prepared: &'a PreparedCommit) -> TransferFuture<'a, ()> {
            let prepared = prepared.clone();
            fs_io(move || {
                if prepared.cross_volume {
                    let path = PathBuf::from(&prepared.source_path.0);
                    if let Some(expected) = prepared.source_identity.as_ref() {
                        delete_matching(&path, expected)?;
                    }
                    if let Some(parent) = path.parent() {
                        remove_dir_if_empty(parent);
                    }
                }
                Ok(())
            })
        }

        fn discard_orphan_prepared<'a>(
            &'a self,
            destination: &'a PrivatePath,
            id: &'a TransferId,
            owner: &'a str,
        ) -> TransferFuture<'a, ()> {
            let dir = prepared_dir(destination);
            let name = staging_name(id, owner);
            fs_io(move || {
                remove_file_if_exists(&dir.join(name))?;
                remove_dir_if_empty(&dir);
                Ok(())
            })
        }

        fn delete_owned_staging<'a>(&'a self, staging: &'a StagingFile) -> TransferFuture<'a, ()> {
            let root = self.staging_root.clone();
            let staging = staging.clone();
            fs_io(move || {
                let path = PathBuf::from(&staging.path.0);
                let owned_name = path
                    .file_name()
                    .map(|name| {
                        name.to_string_lossy()
                            .ends_with(&format!("-{}.part", staging.owner))
                    })
                    .unwrap_or(false);
                if path.parent() != Some(root.as_path()) || !owned_name {
                    return Ok(());
                }
                if let Some(expected) = staging.identity.as_ref() {
                    delete_matching(&path, expected)?;
                    return Ok(());
                }
                remove_file_if_exists(&path)
            })
        }

        fn delete_completed<'a>(
            &'a self,
            file: &'a FinalFile,
        ) -> TransferFuture<'a, DeleteOutcome> {
            let file = file.clone();
            fs_io(move || {
                let Some(expected) = file.identity.as_ref() else {
                    return Ok(DeleteOutcome::IdentityMismatch);
                };
                delete_matching(Path::new(&file.path.0), expected)
            })
        }

        fn create_directory<'a>(
            &'a self,
            destination: &'a PrivatePath,
            relative_dir: &'a str,
        ) -> TransferFuture<'a, ()> {
            let target = Path::new(&destination.0).join(relative_dir);
            fs_io(move || std::fs::create_dir_all(&target).map_err(|_| DomainError::FileFailed))
        }

        fn inspect_candidate<'a>(
            &'a self,
            destination: &'a PrivatePath,
            relative_dir: &'a str,
            candidate: &'a str,
        ) -> TransferFuture<'a, CandidateState> {
            let path = Path::new(&destination.0).join(relative_dir).join(candidate);
            fs_io(move || {
                let attributes =
                    unsafe { GetFileAttributesW(wide(&path.to_string_lossy()).as_ptr()) };
                if attributes == INVALID_FILE_ATTRIBUTES {
                    return Ok(CandidateState::Missing);
                }
                Ok(CandidateState::Present {
                    path: PrivatePath(path.to_string_lossy().into_owned()),
                    identity: path_identity(&path),
                })
            })
        }

        fn reveal<'a>(&'a self, file: &'a FinalFile) -> TransferFuture<'a, RevealOutcome> {
            let file = file.clone();
            let revealer = Arc::clone(&self.revealer);
            fs_io(move || {
                let path = Path::new(&file.path.0);
                if let Some(expected) = file.identity.as_ref() {
                    if path_identity(path).as_ref() != Some(expected) {
                        return Ok(RevealOutcome::MissingOrReplaced);
                    }
                } else if unsafe { GetFileAttributesW(wide(&path.to_string_lossy()).as_ptr()) }
                    == INVALID_FILE_ATTRIBUTES
                {
                    return Ok(RevealOutcome::MissingOrReplaced);
                }
                revealer.reveal(path)
            })
        }
    }
}
