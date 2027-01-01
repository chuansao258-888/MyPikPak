//! Recovery and installation of downloaded parts.

use super::*;
use std::sync::atomic::AtomicBool;

// reuse-ignore: Recovers one installation; delete_downloaded removes all owned parts.
pub(super) fn prepare(
    prepare_root: &Path,
    prepare_part: mypikpak_core::playback::subtitle_ai::Part,
    cancelled: &AtomicBool,
) -> Result<(), DomainError> {
    let mut manifest = read_manifest(prepare_root)?;
    if !manifest
        .installing
        .iter()
        .any(|name| name == prepare_part.file)
    {
        manifest.installing.push(prepare_part.file.to_owned());
        save_manifest(prepare_root, &manifest)?;
    }
    remove_unpacking(prepare_root, prepare_part.file)?;
    let dest = prepare_root.join(prepare_part.file);
    if dest.exists()
        && (std::fs::metadata(&dest)
            .map_err(|_| DomainError::StorageFailed)?
            .len()
            != prepare_part.size_bytes
            || hash::file_sha256_blocking(&dest, cancelled)? != prepare_part.sha256)
    {
        std::fs::remove_file(dest).map_err(|_| DomainError::StorageFailed)?;
    }
    Ok(())
}

// reuse-ignore: Records an installation; delete_downloaded removes owned parts.
pub(super) fn finish(
    root2: &Path,
    dest: &Path,
    part: mypikpak_core::playback::subtitle_ai::Part,
    c: &AtomicBool,
) -> Result<(), DomainError> {
    let mut manifest = read_manifest(root2)?;
    let files = if part.kind == PartKind::Engine {
        let target = root2.join(format!("{}.files", part.file));
        if target.exists() || unpack::temporary(&target).exists() {
            return Err(DomainError::StorageFailed);
        }
        unpack::unpack(dest, &target, crate::limits::SAI_UNPACK_MAX_BYTES, c)?
    } else {
        vec![unpack::Written {
            path: dest.to_path_buf(),
            size: part.size_bytes,
            sha256: part.sha256.to_owned(),
        }]
    };
    for file in files {
        let name = file
            .path
            .strip_prefix(root2)
            .map_err(|_| DomainError::StorageFailed)?
            .to_path_buf();
        manifest.written.retain(|f| f.name != name);
        manifest.written.push(OwnedFile {
            name,
            size: file.size,
            sha256: file.sha256,
        });
    }
    if !manifest.installed.iter().any(|v| v == part.file) {
        manifest.installed.push(part.file.to_owned());
    }
    manifest.installing.retain(|name| name != part.file);
    save_manifest(root2, &manifest)?;
    if part.kind == PartKind::Engine {
        std::fs::remove_file(dest).map_err(|_| DomainError::StorageFailed)?;
    }
    Ok(())
}

pub(super) fn remove_unpacking(root: &Path, name: &str) -> Result<(), DomainError> {
    let target = root.join(format!("{name}.files"));
    for path in [target.clone(), unpack::temporary(&target)] {
        if path.exists() {
            std::fs::remove_dir_all(path).map_err(|_| DomainError::StorageFailed)?;
        }
    }
    Ok(())
}
