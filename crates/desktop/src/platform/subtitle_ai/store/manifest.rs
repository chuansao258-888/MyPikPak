//! The list of files written in the parts folder.

use super::*;

pub(super) fn read_manifest(root: &Path) -> Result<Manifest, DomainError> {
    match std::fs::read(root.join("parts.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Manifest::default()),
        Err(_) => Err(DomainError::StorageFailed),
    }
}

// reuse-ignore: Atomically persists a manifest; opening a folder is unrelated.
pub(super) fn save_manifest(root: &Path, manifest: &Manifest) -> Result<(), DomainError> {
    let bytes = serde_json::to_vec(manifest).map_err(|_| DomainError::StorageFailed)?;
    write_beside(root, "parts.json", &bytes)
}

// reuse-ignore: Replaces a local JSON file; free_bytes queries disk capacity.
pub(super) fn write_beside(root: &Path, name: &str, bytes: &[u8]) -> Result<(), DomainError> {
    std::fs::create_dir_all(root).map_err(|_| DomainError::StorageFailed)?;
    let temp = root.join(format!("{name}.tmp"));
    std::fs::write(&temp, bytes).map_err(|_| DomainError::StorageFailed)?;
    // Windows rename does not replace an existing file.
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
    let from: Vec<u16> = temp.as_os_str().encode_wide().chain([0]).collect();
    let to: Vec<u16> = root
        .join(name)
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    // SAFETY: both pointers refer to terminated paths that live through the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING) } == 0 {
        return Err(DomainError::StorageFailed);
    }
    Ok(())
}
