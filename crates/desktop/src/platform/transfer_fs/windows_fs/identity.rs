use super::*;

pub(super) fn handle_identity(handle: HANDLE) -> Option<FileIdentity> {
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

pub(super) fn path_identity(path: &Path) -> Option<FileIdentity> {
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

pub(super) fn path_size(path: &Path) -> Option<u64> {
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

pub(super) fn volume_serial(path: &Path) -> Option<u32> {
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
