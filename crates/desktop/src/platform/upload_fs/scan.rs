//! LUP-B10: drop/pick classification and the metadata-only counts. A drop
//! whose folders hold more than 500 files together becomes path-only grants
//! (one job per top folder); the count runs in the background while the
//! confirm dialog is open. Smaller drops scan exactly as before.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use mypikpak_core::transfers::{
    ports::{FolderCount, ResolvedUpload},
    state::{MAX_FOLDER_DEPTH, MAX_FOLDER_FILES},
};
use mypikpak_domain::{
    error::DomainError,
    transfers::{SourceGrantId, UploadCandidate, UploadCandidateKind},
};

use super::{
    DeferredFolder, FolderCountState, Selection, blocking, checked_metadata, fingerprint,
    native_name, no_redirect, open_checked, private_path,
};

static COUNT_SLOTS: tokio::sync::Semaphore =
    tokio::sync::Semaphore::const_new(crate::limits::UPLOAD_FOLDER_COUNTS_MAX);

static SCAN_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) async fn scan_paths(
    paths: Vec<PathBuf>,
    folder: bool,
) -> Result<Vec<Selection>, DomainError> {
    blocking(move || {
        let cap = if folder {
            MAX_FOLDER_FILES + mypikpak_domain::limits::UPLOAD_JOB_MAX_FOLDERS
        } else {
            MAX_FOLDER_FILES
        };
        if paths.len() > cap {
            return Err(DomainError::UploadLimitExceeded);
        }
        let started = crate::platform::clock::monotonic_now();
        let large = folder && classify_large(&paths)?;
        let mut selections: Vec<Selection> = if large {
            paths
                .into_iter()
                .map(deferred_selection)
                .collect::<Result<_, _>>()?
        } else {
            paths
                .into_iter()
                .map(|path| scan(path, folder))
                .collect::<Result<_, _>>()?
        };
        stamp_scan_duration(&mut selections, started);
        Ok(selections)
    })
    .await
}

/// TRF-DD02 + LUP-B10: one native drop can mix files and folders. Only the
/// top paths are checked and granted; a large drop's folders become path-only
/// grants so the claim cannot expire while 240 000 files are counted.
// reuse-ignore: platform drop scan; accept_workspace_drop is the wiring handler that consumes its grants (different layers)
pub(crate) async fn scan_dropped_paths(paths: Vec<PathBuf>) -> Result<Vec<Selection>, DomainError> {
    blocking(move || {
        if paths.len() > MAX_FOLDER_FILES + mypikpak_domain::limits::UPLOAD_JOB_MAX_FOLDERS {
            return Err(DomainError::UploadLimitExceeded);
        }
        let started = crate::platform::clock::monotonic_now();
        let large = classify_large(&paths)?;
        let mut selections = Vec::with_capacity(paths.len());
        if large {
            let mut folders = 0_usize;
            for path in paths {
                if checked_metadata(&path)?.is_dir() {
                    folders += 1;
                    if folders > mypikpak_domain::limits::UPLOAD_JOB_MAX_FOLDERS {
                        return Err(DomainError::UploadLimitExceeded);
                    }
                    selections.push(deferred_selection(path)?);
                } else {
                    selections.push(scan(path, false)?);
                }
            }
        } else {
            let mut total_files = 0_usize;
            for path in paths {
                let folder = checked_metadata(&path)?.is_dir();
                let selection = scan(path, folder)?;
                total_files += selection.files.len();
                if total_files > MAX_FOLDER_FILES {
                    return Err(DomainError::UploadLimitExceeded);
                }
                selections.push(selection);
            }
        }
        stamp_scan_duration(&mut selections, started);
        Ok(selections)
    })
    .await
}

/// The classification count stops at 501 so the decision takes a few ms.
/// F18: the same depth/entry caps and reparse check as `walk`.
pub(super) fn classify_large(paths: &[PathBuf]) -> Result<bool, DomainError> {
    let mut total = 0_usize;
    for path in paths {
        if !checked_metadata(path)?.is_dir() {
            continue;
        }
        capped_count(path, 1, &mut total)?;
        if total > mypikpak_domain::limits::UPLOAD_JOB_CLASSIFY_FILES {
            return Ok(true);
        }
    }
    Ok(false)
}

fn capped_count(dir: &Path, depth: usize, total: &mut usize) -> Result<(), DomainError> {
    for child in super::read_capped_children(dir, depth)? {
        let metadata = checked_metadata(&child)?;
        if metadata.is_dir() {
            capped_count(&child, depth + 1, total)?;
        } else if metadata.is_file() {
            *total += 1;
        } else {
            return Err(DomainError::SourceUnreadable);
        }
        if *total > mypikpak_domain::limits::UPLOAD_JOB_CLASSIFY_FILES {
            return Ok(());
        }
    }
    Ok(())
}

// reuse-ignore: constructs a path-only Selection for a large drop; name overlap with the struct only
fn deferred_selection(path: PathBuf) -> Result<Selection, DomainError> {
    no_redirect(&path)?;
    let path = fs::canonicalize(path).map_err(|_| DomainError::SourceUnreadable)?;
    let name = native_name(&path)?;
    Ok(Selection {
        root: private_path(&path)?,
        candidate: UploadCandidate {
            source_grant_id: SourceGrantId(String::new()),
            kind: UploadCandidateKind::Directory,
            display_name: name.clone(),
            relative_dir: String::new(),
            file_count: 0,
            total_bytes: 0,
        },
        files: Vec::new(),
        empty: 0,
        scan_batch_id: 0,
        scan_ms: 0,
        deferred: Some(DeferredFolder {
            root: path,
            name,
            count: Arc::new(Mutex::new(FolderCountState::default())),
        }),
    })
}

fn stamp_scan_duration(selections: &mut [Selection], started: std::time::Instant) {
    let scan_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let batch_id = SCAN_SEQ.fetch_add(1, Ordering::Relaxed);
    for selection in selections {
        selection.scan_batch_id = batch_id;
        selection.scan_ms = scan_ms;
    }
}

// reuse-ignore: moved unchanged from upload_fs.rs in the LUP split (name overlap only)
pub(super) fn scan(path: PathBuf, folder: bool) -> Result<Selection, DomainError> {
    no_redirect(&path)?;
    let path = fs::canonicalize(path).map_err(|_| DomainError::SourceUnreadable)?;
    let name = native_name(&path)?;
    let mut files = Vec::new();
    let mut empty = 0;
    let mut visited = 0;
    if folder {
        walk(&path, &name, 1, &mut visited, &mut files, &mut empty)?;
    } else {
        files.push(scan_file(&path, name.clone(), String::new())?);
    }
    let total_bytes = files
        .iter()
        .try_fold(0_u64, |total, file| {
            total.checked_add(file.fingerprint.size_bytes)
        })
        .filter(|total| *total < (1_u64 << 53))
        .ok_or(DomainError::UploadLimitExceeded)?;
    Ok(Selection {
        root: private_path(&path)?,
        candidate: UploadCandidate {
            source_grant_id: SourceGrantId(String::new()),
            kind: if folder {
                UploadCandidateKind::Directory
            } else {
                UploadCandidateKind::File
            },
            display_name: name,
            relative_dir: String::new(),
            file_count: files.len() as u32,
            total_bytes,
        },
        files,
        empty,
        scan_batch_id: 0,
        scan_ms: 0,
        deferred: None,
    })
}

// reuse-ignore: moved unchanged from upload_fs.rs in the LUP split; fingerprints files, unlike the metadata-only portion walks
fn walk(
    path: &Path,
    relative: &str,
    depth: usize,
    visited: &mut usize,
    files: &mut Vec<ResolvedUpload>,
    empty: &mut u32,
) -> Result<(), DomainError> {
    if depth > MAX_FOLDER_DEPTH {
        return Err(DomainError::UploadLimitExceeded);
    }
    if !checked_metadata(path)?.is_dir() {
        return Err(DomainError::SourceUnreadable);
    }
    let mut children = Vec::new();
    for child in fs::read_dir(path).map_err(|_| DomainError::SourceUnreadable)? {
        *visited += 1;
        if *visited > MAX_FOLDER_FILES {
            return Err(DomainError::UploadLimitExceeded);
        }
        children.push(child.map_err(|_| DomainError::SourceUnreadable)?.path());
    }
    children.sort_unstable();
    if children.is_empty() {
        *empty += 1;
    }
    for child in children {
        let metadata = checked_metadata(&child)?;
        let name = native_name(&child)?;
        if metadata.is_dir() {
            walk(
                &child,
                &format!("{relative}/{name}"),
                depth + 1,
                visited,
                files,
                empty,
            )?;
        } else if metadata.is_file() {
            files.push(scan_file(&child, name, relative.to_string())?);
        } else {
            return Err(DomainError::SourceUnreadable);
        }
    }
    Ok(())
}

fn scan_file(
    path: &Path,
    name: String,
    relative_dir: String,
) -> Result<ResolvedUpload, DomainError> {
    Ok(ResolvedUpload {
        path: private_path(path)?,
        fingerprint: fingerprint(&open_checked(path)?)?,
        name,
        relative_dir,
    })
}

/// LUP-B10: the full metadata-only count of one job folder. Sizes come from
/// the directory listing; the ancestors are checked once per directory.
pub(super) fn count_folder_tree(root: &Path) -> Result<FolderCount, DomainError> {
    let mut count = FolderCount::default();
    count_walk(root, 1, &mut count, &mut |_, _| {})?;
    Ok(count)
}

// reuse-ignore: metadata-only count walk (sizes from listing, no opens); distinct from scan::walk and the portion walks
fn count_walk(
    dir: &Path,
    depth: usize,
    count: &mut FolderCount,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), DomainError> {
    let children = super::read_capped_children(dir, depth)?;
    if children.is_empty() {
        count.empty_dirs += 1;
    }
    for path in children {
        let metadata = checked_metadata(&path)?;
        if metadata.is_dir() {
            count_walk(&path, depth + 1, count, progress)?;
        } else if metadata.is_file() {
            count.files += 1;
            if count.files > mypikpak_domain::limits::UPLOAD_JOB_MAX_FILES as u64 {
                return Err(DomainError::UploadLimitExceeded);
            }
            count.bytes = count
                .bytes
                .checked_add(metadata.len())
                .filter(|total| *total < (1_u64 << 53))
                .ok_or(DomainError::UploadLimitExceeded)?;
        } else {
            return Err(DomainError::SourceUnreadable);
        }
    }
    progress(count.files, count.bytes);
    Ok(())
}

pub(super) async fn count_with_slot<T: Send + 'static>(
    count: impl FnOnce() -> Result<T, DomainError> + Send + 'static,
) -> Result<T, DomainError> {
    let permit = COUNT_SLOTS
        .acquire()
        .await
        .map_err(|_| DomainError::SourceUnreadable)?;
    blocking(move || {
        let _permit = permit;
        count()
    })
    .await
}

/// The background count of one deferred grant while the dialog is open.
/// LUPB3-3: a count that failed is no result, so it never reports `done` (the
/// feeder surfaces the reason at its own walk). Only one past the bound of a
/// drop is, although its walk ends with an error: the engine stops the job.
/// F19: at most `UPLOAD_FOLDER_COUNTS_MAX` counts run at the same time.
pub(crate) async fn count_deferred(
    root: PathBuf,
    state: Arc<Mutex<FolderCountState>>,
    on_progress: Arc<dyn Fn(u64, u64, bool) + Send + Sync>,
) {
    let _ = count_with_slot(move || {
        let mut count = FolderCount::default();
        let outcome = {
            let mut report = |files: u64, bytes: u64| {
                {
                    let mut current = mypikpak_core::sync::lock(&state);
                    current.files = files;
                    current.bytes = bytes;
                }
                on_progress(files, bytes, false);
            };
            count_walk(&root, 1, &mut count, &mut report)
        };
        if outcome.is_err() && count.files <= mypikpak_domain::limits::UPLOAD_JOB_MAX_FILES as u64 {
            return outcome;
        }
        {
            let mut current = mypikpak_core::sync::lock(&state);
            current.files = count.files;
            current.bytes = count.bytes;
            current.done = true;
        }
        on_progress(count.files, count.bytes, true);
        outcome
    })
    .await;
}
