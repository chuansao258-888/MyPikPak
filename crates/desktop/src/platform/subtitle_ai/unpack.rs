//! SAI-R4: an engine comes as a zip file. It is written into `<folder>.tmp`,
//! then renamed; a name that leaves the folder refuses the whole file.

use super::hash::Sha256;
use crate::limits::SAI_FILE_BUFFER_BYTES;
use mypikpak_domain::error::DomainError;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, PartialEq, Eq)]
pub struct Written {
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
}

impl std::fmt::Debug for Written {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Written")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// `folder` with `.tmp` added.
pub fn temporary(folder: &Path) -> PathBuf {
    let mut name = folder.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

/// Replaces `folder` with the content of `archive`, at most `max_bytes` of it.
pub fn unpack(
    archive: &Path,
    folder: &Path,
    max_bytes: u64,
    cancelled: &AtomicBool,
) -> Result<Vec<Written>, DomainError> {
    let aside = temporary(folder);
    remove(&aside)?;
    let done = extract(archive, &aside, max_bytes, cancelled).and_then(|files| {
        remove(folder)?;
        fs::rename(&aside, folder).map_err(|_| DomainError::StorageFailed)?;
        Ok(files)
    });
    match done {
        Ok(files) => Ok(files
            .into_iter()
            .map(|file| Written {
                path: folder.join(&file.path),
                ..file
            })
            .collect()),
        Err(error) => {
            let _ = remove(&aside);
            Err(error)
        }
    }
}

fn remove(folder: &Path) -> Result<(), DomainError> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(DomainError::StorageFailed)
        }
        _ => Ok(()),
    }
}

/// The name of an entry as a path below the folder.
fn inside(name: &str) -> Option<PathBuf> {
    if name.starts_with(['/', '\\']) {
        return None;
    }
    let mut path = PathBuf::new();
    for step in name.split(['/', '\\']).filter(|step| !step.is_empty()) {
        // Windows drops dots and spaces at the end: ".. " would be "..".
        if step.contains(':') || step.trim_end_matches(['.', ' ']).is_empty() {
            return None;
        }
        path.push(step);
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

/// Paths in the result are relative.
// reuse-ignore: Extracts zip entries while hashing; file hashing reads a single file.
fn extract(
    archive: &Path,
    into: &Path,
    max_bytes: u64,
    cancelled: &AtomicBool,
) -> Result<Vec<Written>, DomainError> {
    let file = fs::File::open(archive).map_err(|_| DomainError::StorageFailed)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| DomainError::FileFailed)?;
    fs::create_dir_all(into).map_err(|_| DomainError::StorageFailed)?;
    let mut buffer = vec![0u8; SAI_FILE_BUFFER_BYTES];
    let mut total = 0u64;
    let mut files = Vec::new();
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|_| DomainError::FileFailed)?;
        let relative = entry
            .name()
            .ok()
            .and_then(|name| inside(&name))
            .filter(|_| !entry.is_symlink())
            .ok_or(DomainError::FileFailed)?;
        let target = into.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|_| DomainError::StorageFailed)?;
            continue;
        }
        if entry.size() > max_bytes.saturating_sub(total) {
            return Err(DomainError::FileFailed);
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|_| DomainError::StorageFailed)?;
        }
        let mut output = fs::File::create(&target).map_err(|_| DomainError::StorageFailed)?;
        let mut hash = Sha256::new()?;
        let mut size = 0u64;
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Err(DomainError::Cancelled);
            }
            let read = entry
                .read(&mut buffer)
                .map_err(|_| DomainError::FileFailed)?;
            if read == 0 {
                break;
            }
            size += read as u64;
            total += read as u64;
            // The size in the directory of the zip may be untrue.
            if total > max_bytes {
                return Err(DomainError::FileFailed);
            }
            hash.update(&buffer[..read])?;
            output
                .write_all(&buffer[..read])
                .map_err(|_| DomainError::StorageFailed)?;
        }
        files.push(Written {
            path: relative,
            size,
            sha256: hash.finish()?,
        });
    }
    Ok(files)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use zip::{ZipWriter, write::SimpleFileOptions};

    pub(crate) fn zip_of(path: &Path, entries: &[(&str, &[u8])]) {
        let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
        for (name, content) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn sai_r4_a_zip_is_unpacked_beside_and_then_renamed() {
        let folder = tempfile::tempdir().unwrap();
        let archive = folder.path().join("engine.zip");
        zip_of(
            &archive,
            &[("Release/engine.exe", b"program"), ("readme", b"text")],
        );
        let into = folder.path().join("engine");
        fs::create_dir_all(&into).unwrap();
        fs::write(into.join("stale"), b"old").unwrap();
        let files = unpack(&archive, &into, 100, &AtomicBool::new(false)).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, into.join("Release").join("engine.exe"));
        assert_eq!(fs::read(&files[0].path).unwrap(), b"program");
        assert_eq!(files[0].size, 7);
        assert!(!into.join("stale").exists() && !temporary(&into).exists());
    }

    #[test]
    fn sai_r4_a_zip_that_leaves_its_folder_or_is_too_large_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let archive = folder.path().join("engine.zip");
        let into = folder.path().join("out").join("engine");
        for name in [
            "../escape",
            "a/../../escape",
            "a\\..\\..\\escape",
            "/absolute",
            "C:/absolute",
            ".. /escape",
        ] {
            zip_of(&archive, &[("good", b"x"), (name, b"x")]);
            let result = unpack(&archive, &into, 100, &AtomicBool::new(false));
            assert_eq!(result, Err(DomainError::FileFailed), "{name}");
            assert!(!into.exists() && !temporary(&into).exists(), "{name}");
        }
        zip_of(&archive, &[("a", b"123456"), ("b", b"123456")]);
        let result = unpack(&archive, &into, 10, &AtomicBool::new(false));
        assert_eq!(result, Err(DomainError::FileFailed));
        assert!(!into.exists() && !temporary(&into).exists());
        assert!(!folder.path().join("escape").exists());
    }
}
