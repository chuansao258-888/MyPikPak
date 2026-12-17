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
        mypikpak_core::tasks::spawn_blocking(operation)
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

mod commit;
mod filesystem;
mod identity;
mod reveal;
mod staging;

pub use reveal::{Revealer, ShellRevealer};
