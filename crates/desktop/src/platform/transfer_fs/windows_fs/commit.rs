use super::identity::handle_identity;
use super::*;

pub(super) fn remove_file_if_exists(path: &Path) -> Result<(), DomainError> {
    if unsafe { DeleteFileW(wide(&path.to_string_lossy()).as_ptr()) } != 0 {
        return Ok(());
    }
    match unsafe { GetLastError() } {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        _ => Err(DomainError::FileFailed),
    }
}

pub(super) fn delete_matching(
    path: &Path,
    expected: &FileIdentity,
) -> Result<DeleteOutcome, DomainError> {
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

pub(super) fn remove_dir_if_empty(path: &Path) {
    unsafe { RemoveDirectoryW(wide(&path.to_string_lossy()).as_ptr()) };
}
