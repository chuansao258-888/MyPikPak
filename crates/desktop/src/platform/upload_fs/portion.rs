//! LUP-B11/B18: the feeder walks. The portion walk collects the folder's
//! files metadata-only, orders them by their path inside the folder, skips
//! everything up to the cursor and opens each admitted file exactly once for
//! its fingerprint. The dir walks serve the end-of-directory comparison.

use std::{
    fs,
    path::{Path, PathBuf},
};

use mypikpak_core::transfers::ports::{FolderDirEntry, FolderPortion, FolderPortionFile};
use mypikpak_domain::error::DomainError;

use super::{checked_metadata, fingerprint, native_name, no_redirect, open_checked, private_path};

struct WalkedFile {
    cursor_path: String,
    name: String,
    relative_dir: String,
    path: PathBuf,
}

fn cursor_path(relative_dir: &str, name: &str) -> String {
    if relative_dir.is_empty() {
        name.to_string()
    } else {
        format!("{relative_dir}/{name}")
    }
}

// reuse-ignore: metadata-only feeder walk; scan::walk fingerprints files into ResolvedUpload (LUP split, shared dir-walk vocabulary only)
fn collect_files(
    dir: &Path,
    relative: &str,
    depth: usize,
    files: &mut Vec<WalkedFile>,
) -> Result<(), DomainError> {
    for child in super::read_capped_children(dir, depth)? {
        let metadata = checked_metadata(&child)?;
        let name = native_name(&child)?;
        if metadata.is_dir() {
            let nested = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            collect_files(&child, &nested, depth + 1, files)?;
        } else if metadata.is_file() {
            if files.len() >= mypikpak_domain::limits::UPLOAD_JOB_MAX_FILES {
                return Err(DomainError::UploadLimitExceeded);
            }
            files.push(WalkedFile {
                cursor_path: cursor_path(relative, &name),
                name,
                relative_dir: relative.to_string(),
                path: child,
            });
        } else {
            return Err(DomainError::SourceUnreadable);
        }
    }
    Ok(())
}

pub(crate) fn folder_portion_walk(
    root: &Path,
    cursor: Option<&str>,
    limit: usize,
) -> Result<FolderPortion, DomainError> {
    let mut walked = Vec::new();
    collect_files(root, "", 1, &mut walked)?;
    walked.sort_by(|left, right| left.cursor_path.cmp(&right.cursor_path));
    let mut files = Vec::new();
    let mut exhausted = true;
    for (ordinal, entry) in walked.iter().enumerate() {
        if cursor.is_some_and(|cursor| entry.cursor_path.as_str() <= cursor) {
            continue;
        }
        if files.len() >= limit {
            exhausted = false;
            break;
        }
        let file = open_checked(&entry.path)?;
        files.push(FolderPortionFile {
            path: private_path(&entry.path)?,
            name: entry.name.clone(),
            relative_dir: entry.relative_dir.clone(),
            ordinal: ordinal as u64,
            fingerprint: fingerprint(&file)?,
        });
    }
    Ok(FolderPortion { files, exhausted })
}

pub(crate) fn folder_dirs_walk(root: &Path) -> Result<Vec<String>, DomainError> {
    let mut dirs = vec![String::new()];
    collect_dirs(root, "", 1, &mut dirs)?;
    Ok(dirs)
}

// reuse-ignore: collects directory names only; distinct from the file walks (LUP split, shared vocabulary only)
fn collect_dirs(
    dir: &Path,
    relative: &str,
    depth: usize,
    dirs: &mut Vec<String>,
) -> Result<(), DomainError> {
    for child in super::read_capped_children(dir, depth)? {
        let metadata = checked_metadata(&child)?;
        if metadata.is_dir() {
            let name = native_name(&child)?;
            let nested = if relative.is_empty() {
                name
            } else {
                format!("{relative}/{name}")
            };
            dirs.push(nested.clone());
            collect_dirs(&child, &nested, depth + 1, dirs)?;
        }
    }
    Ok(())
}

// reuse-ignore: reads one directory's file metadata for the B18 compare; not the scan/portion walks (shared vocabulary only)
pub(crate) fn folder_dir_entries_walk(
    root: &Path,
    dir: &str,
) -> Result<Vec<FolderDirEntry>, DomainError> {
    let mut path = root.to_path_buf();
    for segment in dir.split('/').filter(|part| !part.is_empty()) {
        path.push(segment);
    }
    no_redirect(&path)?;
    let mut entries = Vec::new();
    for child in fs::read_dir(&path).map_err(|_| DomainError::SourceUnreadable)? {
        let child = child.map_err(|_| DomainError::SourceUnreadable)?;
        if entries.len() >= mypikpak_domain::limits::UPLOAD_JOB_MAX_DIR_ENTRIES {
            return Err(DomainError::UploadLimitExceeded);
        }
        let child_path = child.path();
        let metadata = checked_metadata(&child_path)?;
        if metadata.is_file() {
            entries.push(FolderDirEntry {
                name: native_name(&child_path)?,
                size: metadata.len(),
                path: private_path(&child_path)?,
            });
        }
    }
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(entries)
}
