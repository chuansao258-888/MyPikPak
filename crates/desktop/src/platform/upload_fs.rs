use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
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
use sha1::{Digest, Sha1};

/// GCID content hash (api.md §2.7 / TRN-10): the `hash` PikPak stores for
/// instant-upload dedup, and the `gcid` reused by the media links and the
/// decompress `file_id` association. Implemented here (the only place that
/// computes it — the provider just forwards `write.hash`), streamed so a
/// gigabyte file never buffers whole, cancellable, and progress-bearing.
///
/// Block size starts at 256 KiB and doubles while the file spans >512 blocks
/// and the block is still <2 MiB; GCID is `SHA1` over the binary concatenation
/// of every block's `SHA1`. The chain applies uniformly — a single-block file is
/// `SHA1(SHA1(data))`, NOT `SHA1(data)` (the 2026-11-26 wave fixed this; a
/// rclone-style early return mis-hashes every file <= 256 KiB, so 秒传 never
/// hits). Output is 40 uppercase hex.
struct Gcid {
    block: usize,
    current: Vec<u8>,
    digests: Vec<u8>,
}

pub(crate) fn sha1_block(bytes: &[u8]) -> [u8; 20] {
    let mut hasher = Sha1::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

impl Gcid {
    fn new(size: u64) -> Self {
        let mut block = 256 * 1024;
        while size / (block as u64) > 512 && block < 2 * 1024 * 1024 {
            block *= 2;
        }
        Self {
            block,
            current: Vec::with_capacity(block),
            digests: Vec::new(),
        }
    }

    fn push(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            let take = (self.block - self.current.len()).min(data.len());
            self.current.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.current.len() == self.block {
                self.digests.extend_from_slice(&sha1_block(&self.current));
                self.current.clear();
            }
        }
    }

    fn finish(mut self) -> String {
        if !self.current.is_empty() {
            self.digests.extend_from_slice(&sha1_block(&self.current));
        }
        sha1_block(&self.digests)
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect()
    }
}

/// Computes the PikPak GCID content hash for an in-memory byte slice.
pub fn gcid_bytes(bytes: &[u8]) -> String {
    let mut gcid = Gcid::new(bytes.len() as u64);
    gcid.push(bytes);
    gcid.finish()
}

static SCAN_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub(crate) struct Selection {
    root: PrivatePath,
    candidate: UploadCandidate,
    files: Vec<ResolvedUpload>,
    empty: u32,
    scan_batch_id: u64,
    scan_ms: u64,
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
        let mut owner = mypikpak_core::sync::lock(&self.grants);
        if owner.session.as_deref() != session {
            owner.by_id.clear();
            owner.session = session.map(str::to_string);
        }
    }

    pub(super) fn issue_staged(
        &self,
        session: &str,
        path: PathBuf,
        name: String,
    ) -> Result<SourceGrantId, DomainError> {
        let mut selection = scan(path, false)?;
        selection.files[0].name.clone_from(&name);
        selection.candidate.display_name = name;
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        if grants.session.as_deref() != Some(session) {
            return Err(DomainError::SessionChanged);
        }
        // LIB-B09: retries must never reuse a picker grant for the same path.
        insert_grant(&mut grants, selection).map(|(candidate, _)| candidate.source_grant_id)
    }

    pub fn issue(
        &self,
        session: &str,
        selections: Vec<Selection>,
    ) -> Result<Vec<(UploadCandidate, u32)>, DomainError> {
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        if grants.session.as_deref() != Some(session) {
            grants.by_id.clear();
            grants.session = Some(session.to_string());
        }
        let mut issued = Vec::new();
        for selection in selections {
            if let Some(existing) = grants
                .by_id
                .values()
                .find(|existing| existing.root == selection.root)
            {
                issued.push((existing.candidate.clone(), existing.empty));
                continue;
            }
            issued.push(insert_grant(&mut grants, selection)?);
        }
        Ok(issued)
    }
}

fn insert_grant(
    grants: &mut Grants,
    mut selection: Selection,
) -> Result<(UploadCandidate, u32), DomainError> {
    if grants.by_id.len() >= MAX_FOLDER_FILES {
        return Err(DomainError::UploadLimitExceeded);
    }
    let id =
        SourceGrantId(super::token::confirmation_token().ok_or(DomainError::SourceUnreadable)?);
    selection.candidate.source_grant_id = id.clone();
    let issued = (selection.candidate.clone(), selection.empty);
    grants.by_id.insert(id, selection);
    Ok(issued)
}

pub(crate) async fn scan_paths(
    paths: Vec<PathBuf>,
    folder: bool,
) -> Result<Vec<Selection>, DomainError> {
    blocking(move || {
        if paths.len() > MAX_FOLDER_FILES {
            return Err(DomainError::UploadLimitExceeded);
        }
        let started = crate::platform::clock::monotonic_now();
        let mut selections: Vec<Selection> = paths
            .into_iter()
            .map(|path| scan(path, folder))
            .collect::<Result<_, _>>()?;
        stamp_scan_duration(&mut selections, started);
        Ok(selections)
    })
    .await
}

/// TRF-DD02: one native drop can mix files and folders, so the kind is decided
/// per path (reparse/symlink rules identical to `scan`) and the
/// `MAX_FOLDER_FILES` cap applies to the combined file total of all paths.
pub(crate) async fn scan_dropped_paths(paths: Vec<PathBuf>) -> Result<Vec<Selection>, DomainError> {
    blocking(move || {
        if paths.len() > MAX_FOLDER_FILES {
            return Err(DomainError::UploadLimitExceeded);
        }
        let started = crate::platform::clock::monotonic_now();
        let mut selections = Vec::with_capacity(paths.len());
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
        stamp_scan_duration(&mut selections, started);
        Ok(selections)
    })
    .await
}

fn stamp_scan_duration(selections: &mut [Selection], started: std::time::Instant) {
    let scan_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let batch_id = SCAN_SEQ.fetch_add(1, Ordering::Relaxed);
    for selection in selections {
        selection.scan_batch_id = batch_id;
        selection.scan_ms = scan_ms;
    }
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

pub(super) fn no_redirect(path: &Path) -> Result<(), DomainError> {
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
        scan_batch_id: 0,
        scan_ms: 0,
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

pub(super) fn open_checked(path: &Path) -> Result<File, DomainError> {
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
        mypikpak_core::tasks::spawn_blocking(job)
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
        let grants = mypikpak_core::sync::lock(&self.grants);
        if grants.session.as_deref() != Some(session) {
            return Err(DomainError::SourceUnreadable);
        }
        let record = grants.by_id.get(id).ok_or(DomainError::SourceUnreadable)?;
        Ok((record.candidate.clone(), record.files.clone(), record.empty))
    }

    fn scan_ms(&self, session: &str, ids: &[SourceGrantId]) -> u64 {
        let grants = mypikpak_core::sync::lock(&self.grants);
        if grants.session.as_deref() != Some(session) {
            return 0;
        }
        let mut seen_batches = std::collections::HashSet::new();
        let mut total = 0_u64;
        for id in ids {
            if let Some(record) = grants.by_id.get(id)
                && record.scan_batch_id != 0
                && seen_batches.insert(record.scan_batch_id)
            {
                total = total.saturating_add(record.scan_ms);
            }
        }
        total
    }

    fn consume(&self, session: &str, ids: &[SourceGrantId]) {
        let mut grants = mypikpak_core::sync::lock(&self.grants);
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
            // GCID over the private file, streamed so the read stays cancellable
            // and progress-bearing; `Gcid` slices the bytes into its own blocks.
            let mut reader = BufReader::new(open_checked(Path::new(&path.0))?);
            let size = reader
                .get_ref()
                .metadata()
                .map_err(|_| DomainError::SourceUnreadable)?
                .len();
            let mut gcid = Gcid::new(size);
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
                gcid.push(&buffer[..n]);
                hashed_bytes += n as u64;
                on_progress(hashed_bytes);
            }
            Ok(gcid.finish())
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

    fn hex_upper(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02X}")).collect()
    }

    #[test]
    fn gcid_single_block_is_sha1_of_sha1_no_shortcut() {
        for data in [b"mypikpak".to_vec(), vec![0x42_u8; 4096], vec![7_u8; 1]] {
            let mut gcid = Gcid::new(data.len() as u64);
            gcid.push(&data);
            // NOT SHA1(data): the chain applies uniformly (api.md 4096 B -> 91DE2984…).
            assert_eq!(gcid.finish(), hex_upper(&sha1_block(&sha1_block(&data))));
        }
    }

    #[test]
    fn gcid_multi_block_chains_and_ignores_chunking() {
        let data: Vec<u8> = (0..300_000).map(|index| (index % 251) as u8).collect();
        let mut expected_digests: Vec<u8> = Vec::new();
        for chunk in data.chunks(256 * 1024) {
            expected_digests.extend_from_slice(&sha1_block(chunk));
        }
        let expected = hex_upper(&sha1_block(&expected_digests));
        for step in [1usize, 7_000, 300_000] {
            let mut gcid = Gcid::new(data.len() as u64);
            for slice in data.chunks(step) {
                gcid.push(slice);
            }
            assert_eq!(gcid.finish(), expected, "push step {step}");
        }
    }

    #[test]
    fn gcid_block_size_ladder() {
        // `size / block > 512` is integer division (matches the official rclone
        // calcGcid): 512 whole blocks is NOT >512, so doubling starts at 513.
        assert_eq!(Gcid::new(20 * 1024 * 1024).block, 256 * 1024); // 80 blocks
        assert_eq!(Gcid::new(128 * 1024 * 1024).block, 256 * 1024); // exactly 512
        assert_eq!(Gcid::new(513 * 256 * 1024).block, 512 * 1024); // 513 -> double
        assert_eq!(Gcid::new(2 * 1024 * 1024 * 1024).block, 2 * 1024 * 1024); // cap
    }

    #[tokio::test]
    async fn upl_dd02_scan_dropped_paths_mixed_files_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("docs")).unwrap();
        fs::write(dir.path().join("docs/a.txt"), b"a").unwrap();
        fs::create_dir(dir.path().join("docs/sub")).unwrap();
        fs::write(dir.path().join("b.bin"), b"bb").unwrap();
        let selections =
            scan_dropped_paths(vec![dir.path().join("b.bin"), dir.path().join("docs")])
                .await
                .unwrap();
        assert_eq!(selections.len(), 2);
        assert!(matches!(
            selections[0].candidate.kind,
            UploadCandidateKind::File
        ));
        assert_eq!(selections[0].candidate.display_name, "b.bin");
        assert_eq!(selections[0].candidate.file_count, 1);
        assert!(matches!(
            selections[1].candidate.kind,
            UploadCandidateKind::Directory
        ));
        assert_eq!(selections[1].candidate.display_name, "docs");
        assert_eq!(selections[1].candidate.file_count, 1);
    }

    #[tokio::test]
    async fn upl_dd02_scan_dropped_paths_over_cap_is_limit_exceeded() {
        let dir = tempfile::tempdir().unwrap();
        // Two folders just under the cap each; the combined file total crosses it.
        let per = MAX_FOLDER_FILES / 2 + 1;
        for name in ["a", "b"] {
            let folder = dir.path().join(name);
            fs::create_dir(&folder).unwrap();
            for index in 0..per {
                fs::write(folder.join(format!("f{index}.bin")), []).unwrap();
            }
        }
        let result = scan_dropped_paths(vec![dir.path().join("a"), dir.path().join("b")]).await;
        assert!(matches!(result, Err(DomainError::UploadLimitExceeded)));
    }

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
