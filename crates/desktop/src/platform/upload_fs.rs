use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::UNIX_EPOCH,
};

use mypikpak_core::transfers::{
    ports::{ResolvedUpload, SourceGrants, TransferFuture},
    state::{MAX_FOLDER_DEPTH, MAX_FOLDER_FILES, sanitize_segment},
};
use mypikpak_domain::{
    error::DomainError,
    transfers::{
        PrivatePath, SourceFingerprint, SourceGrantId, UploadCandidate, UploadCandidateKind,
    },
};

#[derive(Clone)]
pub(crate) struct Selection {
    root: PrivatePath,
    candidate: UploadCandidate,
    files: Vec<ResolvedUpload>,
    empty: u32,
}

#[derive(Default)]
struct Grants {
    session: Option<String>,
    by_id: HashMap<SourceGrantId, Selection>,
}

#[derive(Default)]
pub(crate) struct NativeSources {
    grants: Mutex<Grants>,
    change_once: AtomicBool,
}

impl NativeSources {
    pub fn new(change_once: bool) -> Self {
        Self {
            change_once: AtomicBool::new(change_once),
            ..Self::default()
        }
    }

    pub fn select_session(&self, session: Option<&str>) {
        let mut owner = self.grants.lock().unwrap();
        if owner.session.as_deref() != session {
            owner.by_id.clear();
            owner.session = session.map(str::to_string);
        }
    }

    pub fn issue(
        &self,
        session: &str,
        selections: Vec<Selection>,
    ) -> Result<Vec<(UploadCandidate, u32)>, DomainError> {
        let mut grants = self.grants.lock().unwrap();
        if grants.session.as_deref() != Some(session) {
            grants.by_id.clear();
            grants.session = Some(session.to_string());
        }
        let mut issued = Vec::new();
        for mut selection in selections {
            if let Some(existing) = grants
                .by_id
                .values()
                .find(|existing| existing.root == selection.root)
            {
                issued.push((existing.candidate.clone(), existing.empty));
                continue;
            }
            if grants.by_id.len() >= MAX_FOLDER_FILES {
                return Err(DomainError::UploadLimitExceeded);
            }
            let id = SourceGrantId(
                super::token::confirmation_token().ok_or(DomainError::SourceUnreadable)?,
            );
            selection.candidate.source_grant_id = id.clone();
            issued.push((selection.candidate.clone(), selection.empty));
            grants.by_id.insert(id, selection);
        }
        Ok(issued)
    }
}

pub(crate) async fn scan_paths(
    paths: Vec<PathBuf>,
    folder: bool,
) -> Result<Vec<Selection>, DomainError> {
    blocking(move || {
        if paths.len() > MAX_FOLDER_FILES {
            return Err(DomainError::UploadLimitExceeded);
        }
        paths.into_iter().map(|path| scan(path, folder)).collect()
    })
    .await
}

fn native_name(path: &Path) -> Result<String, DomainError> {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(sanitize_segment)
        .ok_or(DomainError::InvalidInput)
}

fn reparse(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    false
}

fn checked_metadata(path: &Path) -> Result<fs::Metadata, DomainError> {
    let metadata = fs::symlink_metadata(path).map_err(|_| DomainError::SourceUnreadable)?;
    if reparse(&metadata) {
        return Err(DomainError::SourceUnreadable);
    }
    Ok(metadata)
}

fn no_redirect(path: &Path) -> Result<(), DomainError> {
    if !path.is_absolute() {
        return Err(DomainError::SourceUnreadable);
    }
    for item in path.ancestors().filter(|item| !item.as_os_str().is_empty()) {
        checked_metadata(item)?;
    }
    Ok(())
}

fn scan(path: PathBuf, folder: bool) -> Result<Selection, DomainError> {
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
    })
}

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

fn private_path(path: &Path) -> Result<PrivatePath, DomainError> {
    path.to_str()
        .map(|value| PrivatePath(value.to_string()))
        .ok_or(DomainError::SourceUnreadable)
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

fn open_checked(path: &Path) -> Result<File, DomainError> {
    let metadata = checked_metadata(path)?;
    if !metadata.is_file() {
        return Err(DomainError::SourceUnreadable);
    }
    no_redirect(path)?;
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        options
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ);
    }
    let file = options
        .open(path)
        .map_err(|_| DomainError::SourceUnreadable)?;
    let metadata = file.metadata().map_err(|_| DomainError::SourceUnreadable)?;
    if !metadata.is_file() || reparse(&metadata) {
        return Err(DomainError::SourceUnreadable);
    }
    Ok(file)
}

fn fingerprint(file: &File) -> Result<SourceFingerprint, DomainError> {
    let metadata = file.metadata().map_err(|_| DomainError::SourceUnreadable)?;
    let time = metadata
        .modified()
        .map_err(|_| DomainError::SourceUnreadable)?;
    let modified_at_unix_ms = time.duration_since(UNIX_EPOCH).map_or_else(
        |before| -(before.duration().as_millis() as i64),
        |after| after.as_millis() as i64,
    );
    #[cfg(windows)]
    let identity = {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        let success = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0;
        success.then(|| {
            format!(
                "{:08x}:{:08x}{:08x}",
                info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
            )
        })
    };
    #[cfg(not(windows))]
    let identity = None;
    Ok(SourceFingerprint {
        size_bytes: metadata.len(),
        modified_at_unix_ms,
        identity,
        content_hash: None,
    })
}

fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, DomainError> + Send + 'static,
) -> TransferFuture<'static, T> {
    Box::pin(async move {
        tokio::task::spawn_blocking(job)
            .await
            .map_err(|_| DomainError::SourceUnreadable)?
    })
}

impl SourceGrants for NativeSources {
    fn resolve(
        &self,
        session: &str,
        id: &SourceGrantId,
    ) -> Result<(UploadCandidate, Vec<ResolvedUpload>, u32), DomainError> {
        let grants = self.grants.lock().unwrap();
        if grants.session.as_deref() != Some(session) {
            return Err(DomainError::SourceUnreadable);
        }
        let record = grants.by_id.get(id).ok_or(DomainError::SourceUnreadable)?;
        Ok((record.candidate.clone(), record.files.clone(), record.empty))
    }

    fn consume(&self, session: &str, ids: &[SourceGrantId]) {
        let mut grants = self.grants.lock().unwrap();
        if grants.session.as_deref() == Some(session) {
            for id in ids {
                grants.by_id.remove(id);
            }
        }
    }

    fn fingerprint<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, SourceFingerprint> {
        let path = path.clone();
        let changed = self.change_once.swap(false, Ordering::Relaxed);
        blocking(move || {
            let mut source = fingerprint(&open_checked(Path::new(&path.0))?)?;
            if changed {
                source.modified_at_unix_ms += 1;
            }
            Ok(source)
        })
    }

    fn hash<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, String> {
        self.hash_with_control(path, Arc::new(AtomicBool::new(false)), Arc::new(|_| {}))
    }

    fn hash_with_control<'a>(
        &'a self,
        path: &'a PrivatePath,
        cancel: Arc<AtomicBool>,
        on_progress: Arc<dyn Fn(u64) + Send + Sync>,
    ) -> TransferFuture<'a, String> {
        let path = path.clone();
        blocking(move || {
            // Synthetic hash contract. A real protocol hash requires P01 evidence.
            let mut reader = BufReader::new(open_checked(Path::new(&path.0))?);
            let mut hash = 0xcbf29ce484222325_u64;
            let mut buffer = [0_u8; 64 * 1024];
            let mut hashed_bytes = 0_u64;
            loop {
                if cancel.load(Ordering::Acquire) {
                    return Err(DomainError::Cancelled);
                }
                let n = reader
                    .read(&mut buffer)
                    .map_err(|_| DomainError::SourceUnreadable)?;
                if n == 0 {
                    break;
                }
                for byte in &buffer[..n] {
                    hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
                }
                hashed_bytes += n as u64;
                on_progress(hashed_bytes);
            }
            Ok(format!("{hash:016x}"))
        })
    }

    fn read<'a>(
        &'a self,
        path: &'a PrivatePath,
        offset: u64,
        len: usize,
    ) -> TransferFuture<'a, Vec<u8>> {
        let path = path.clone();
        blocking(move || {
            let mut file = open_checked(Path::new(&path.0))?;
            file.seek(SeekFrom::Start(offset))
                .map_err(|_| DomainError::SourceUnreadable)?;
            let mut bytes = vec![0; len];
            match file.read_exact(&mut bytes) {
                Ok(()) => Ok(bytes),
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                    Err(DomainError::SourceChanged)
                }
                Err(_) => Err(DomainError::SourceUnreadable),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::Mutex;

    #[tokio::test]
    async fn native_hash_with_control_cancels_mid_hash_and_reports_monotonic_progress() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.bin");
        {
            let mut file = File::create(&path).unwrap();
            file.write_all(&vec![0x42_u8; 512 * 1024]).unwrap();
            file.sync_all().unwrap();
        }
        let sources = NativeSources::default();
        let private = PrivatePath(path.to_string_lossy().into_owned());

        let reported = Arc::new(Mutex::new(Vec::new()));
        let full_hash = sources
            .hash_with_control(
                &private,
                Arc::new(AtomicBool::new(false)),
                Arc::new({
                    let reported = Arc::clone(&reported);
                    move |bytes| reported.lock().unwrap().push(bytes)
                }),
            )
            .await
            .unwrap();
        assert_eq!(full_hash, sources.hash(&private).await.unwrap());
        let progress = reported.lock().unwrap().clone();
        assert_eq!(progress.len(), 8);
        assert_eq!(*progress.last().unwrap(), 512 * 1024);
        assert!(progress.windows(2).all(|w| w[0] < w[1]));

        let cancel = Arc::new(AtomicBool::new(false));
        let partial = Arc::new(Mutex::new(Vec::new()));
        let cancelled = sources
            .hash_with_control(
                &private,
                Arc::clone(&cancel),
                Arc::new({
                    let cancel = Arc::clone(&cancel);
                    let partial = Arc::clone(&partial);
                    move |bytes| {
                        partial.lock().unwrap().push(bytes);
                        if bytes >= 128 * 1024 {
                            cancel.store(true, Ordering::Release);
                        }
                    }
                }),
            )
            .await;
        assert_eq!(cancelled, Err(DomainError::Cancelled));
        assert!(partial.lock().unwrap().len() <= 2);
    }
}
