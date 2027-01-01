//! Removal of files owned by the app.

use super::*;

/// Deletes only explicitly owned files. All filesystem work is on the blocking pool.
pub async fn delete_owned(folder: PathBuf, manifest: Manifest) -> Result<(), DomainError> {
    mypikpak_core::tasks::spawn_blocking(move || delete_owned_blocking(&folder, &manifest))
        .await
        .unwrap_or(Err(DomainError::StorageFailed))
}

// reuse-ignore: Deletes manifest entries; delete_downloaded coordinates cleanup and refresh.
pub(super) fn delete_owned_blocking(folder: &Path, manifest: &Manifest) -> Result<(), DomainError> {
    let root = match folder.canonicalize() {
        Ok(root) => root,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(DomainError::StorageFailed),
    };
    let protected: Vec<_> = manifest
        .found
        .iter()
        .chain(&manifest.picked)
        .filter_map(|path| path.canonicalize().ok())
        .collect();
    for file in &manifest.written {
        if file.name.as_os_str().is_empty()
            || !file
                .name
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            continue;
        }
        let candidate = root.join(&file.name);
        let resolved = match candidate.canonicalize() {
            Ok(path) => path,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(DomainError::StorageFailed),
        };
        if !resolved.starts_with(&root) || protected.contains(&resolved) {
            continue;
        }
        std::fs::remove_file(candidate).map_err(|_| DomainError::StorageFailed)?;
        let mut parent = root.join(&file.name).parent().map(Path::to_path_buf);
        while let Some(dir) = parent {
            if dir == root {
                break;
            }
            match std::fs::remove_dir(&dir) {
                Ok(()) => parent = dir.parent().map(Path::to_path_buf),
                Err(_) => break,
            }
        }
    }
    Ok(())
}
