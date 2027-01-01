//! LUP L1 split: `scan` owns the drop/pick classification and the metadata
//! counts, `portion` owns the feeder walks; this facade owns the grants, the
//! GCID hash and the `SourceGrants` port.

mod portion;
mod scan;

pub(crate) use scan::{count_deferred, scan_dropped_paths, scan_paths};

#[cfg(test)]
#[path = "../../../../core/tests/support/budget.rs"]
mod budget_support;

use std::{
    collections::{HashMap, HashSet},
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
    ports::{
        FolderCount, FolderDirEntry, FolderJobSource, FolderPortion, FolderPortionFile,
        ResolvedUpload, SourceGrants, TransferFuture,
    },
    state::{MAX_FOLDER_DEPTH, MAX_FOLDER_FILES, sanitize_segment},
};
use mypikpak_domain::{
    error::DomainError,
    transfers::{PrivatePath, SourceFingerprint, SourceGrantId, UploadCandidate},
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

    // reuse-ignore: moved unchanged from upload_fs.rs in the LUP split (name overlap only)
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

    // reuse-ignore: moved unchanged from upload_fs.rs in the LUP split (name overlap only)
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

/// LUP-B10: a path-only folder grant of a large drop. The count runs in the
/// background while the confirm dialog is open; the job row persists the
/// root as the restart read permission (LUP-B13).
#[derive(Clone)]
pub(crate) struct DeferredFolder {
    pub root: PathBuf,
    pub name: String,
    pub count: Arc<Mutex<FolderCountState>>,
}

#[derive(Clone, Default)]
pub(crate) struct FolderCountState {
    pub files: u64,
    pub bytes: u64,
    pub done: bool,
}

#[derive(Clone)]
// reuse-ignore: moved unchanged from upload_fs.rs in the LUP split (name overlap only)
pub(crate) struct Selection {
    root: PrivatePath,
    candidate: UploadCandidate,
    files: Vec<ResolvedUpload>,
    empty: u32,
    scan_batch_id: u64,
    scan_ms: u64,
    deferred: Option<DeferredFolder>,
}

impl Selection {
    pub(crate) fn display_name(&self) -> &str {
        &self.candidate.display_name
    }

    pub(crate) fn is_folder(&self) -> bool {
        self.candidate.kind == mypikpak_domain::transfers::UploadCandidateKind::Directory
    }

    /// Renames the root upload target before a grant is issued (CLI-R14 keep-both).
    pub(crate) fn rename_target(&mut self, new_name: String) {
        if self.is_folder() {
            if let Some(deferred) = &mut self.deferred {
                deferred.name.clone_from(&new_name);
            }
            for file in &mut self.files {
                if let Some(rest) = file.relative_dir.split_once('/').map(|(_, tail)| tail) {
                    file.relative_dir = format!("{new_name}/{rest}");
                } else if !file.relative_dir.is_empty() {
                    file.relative_dir.clone_from(&new_name);
                }
            }
        } else if let Some(file) = self.files.first_mut() {
            file.name.clone_from(&new_name);
        }
        self.candidate.display_name = new_name;
    }
}

#[derive(Default)]
struct Grants {
    session: Option<String>,
    by_id: HashMap<SourceGrantId, Selection>,
    exclusive: HashSet<SourceGrantId>,
    portion: Arc<Mutex<Option<portion::PortionWalk>>>,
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

    // reuse-ignore: moved unchanged from upload_fs.rs in the LUP split (name overlap only)
    pub fn select_session(&self, session: Option<&str>) {
        let mut owner = mypikpak_core::sync::lock(&self.grants);
        if owner.session.as_deref() != session {
            owner.by_id.clear();
            owner.exclusive.clear();
            owner.portion = Arc::default();
            owner.session = session.map(str::to_string);
        }
    }

    pub(super) fn issue_staged(
        &self,
        session: &str,
        path: PathBuf,
        name: String,
    ) -> Result<SourceGrantId, DomainError> {
        let mut selection = scan::scan(path, false)?;
        selection.files[0].name.clone_from(&name);
        selection.candidate.display_name = name;
        self.issue_fresh(session, selection)
            .map(|(candidate, _)| candidate.source_grant_id)
    }

    /// Issues a separate grant even when a dialog already selected this path.
    pub(crate) fn issue_fresh(
        &self,
        session: &str,
        selection: Selection,
    ) -> Result<(UploadCandidate, u32), DomainError> {
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        if grants.session.as_deref() != Some(session) {
            return Err(DomainError::SessionChanged);
        }
        let issued = insert_grant(&mut grants, selection)?;
        grants.exclusive.insert(issued.0.source_grant_id.clone());
        Ok(issued)
    }

    /// Issues separate grants for every selection in a batch (CLI-R14).
    /// If any insertion fails, grants issued earlier in this batch are removed
    /// so nothing is left behind.
    pub(crate) fn issue_fresh_batch(
        &self,
        session: &str,
        selections: Vec<Selection>,
    ) -> Result<Vec<(UploadCandidate, u32)>, DomainError> {
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        if grants.session.as_deref() != Some(session) {
            return Err(DomainError::SessionChanged);
        }
        let mut issued = Vec::with_capacity(selections.len());
        for selection in selections {
            match insert_grant(&mut grants, selection) {
                Ok(entry) => {
                    grants.exclusive.insert(entry.0.source_grant_id.clone());
                    issued.push(entry);
                }
                Err(error) => {
                    for (candidate, _) in issued {
                        grants.by_id.remove(&candidate.source_grant_id);
                        grants.exclusive.remove(&candidate.source_grant_id);
                    }
                    return Err(error);
                }
            }
        }
        Ok(issued)
    }

    // reuse-ignore: moved unchanged from upload_fs.rs in the LUP split (name overlap only)
    pub fn issue(
        &self,
        session: &str,
        selections: Vec<Selection>,
    ) -> Result<Vec<(UploadCandidate, u32)>, DomainError> {
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        if grants.session.as_deref() != Some(session) {
            grants.by_id.clear();
            grants.exclusive.clear();
            grants.portion = Arc::default();
            grants.session = Some(session.to_string());
        }
        let mut issued = Vec::new();
        for selection in selections {
            if let Some(existing) = grants.by_id.iter().find(|(id, existing)| {
                !grants.exclusive.contains(*id) && existing.root == selection.root
            }) {
                let existing = existing.1;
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

// reuse-ignore: moved unchanged from upload_fs.rs in the LUP split (name overlap only)
fn private_path(path: &Path) -> Result<PrivatePath, DomainError> {
    path.to_str()
        .map(|value| PrivatePath(value.to_string()))
        .ok_or(DomainError::SourceUnreadable)
}

/// The shared directory-read preamble of the LUP walks: depth bound, one
/// ancestor check per directory, the 50 000-entry cap and sorted child paths.
// reuse-ignore: shared dir-read preamble of the LUP walks; folder_dir_entries_walk reads one dir's entries (different responsibility)
fn read_capped_children(dir: &Path, depth: usize) -> Result<Vec<PathBuf>, DomainError> {
    if depth > MAX_FOLDER_DEPTH {
        return Err(DomainError::UploadLimitExceeded);
    }
    no_redirect(dir)?;
    let mut children = Vec::new();
    for child in fs::read_dir(dir).map_err(|_| DomainError::SourceUnreadable)? {
        children.push(child.map_err(|_| DomainError::SourceUnreadable)?.path());
        if children.len() > mypikpak_domain::limits::UPLOAD_JOB_MAX_DIR_ENTRIES {
            return Err(DomainError::UploadLimitExceeded);
        }
    }
    children.sort_unstable();
    Ok(children)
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

// reuse-ignore: moved unchanged from upload_fs.rs in the LUP split; computes the source fingerprint (name overlap only)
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

impl NativeSources {
    /// LUP-B10: the deferred folders of issued grants, so the shell can start
    /// their background counts with the grant ids.
    pub(crate) fn deferred_of(
        &self,
        session: &str,
        ids: &[SourceGrantId],
    ) -> Vec<(String, DeferredFolder)> {
        let grants = mypikpak_core::sync::lock(&self.grants);
        if grants.session.as_deref() != Some(session) {
            return Vec::new();
        }
        ids.iter()
            .filter_map(|id| {
                grants
                    .by_id
                    .get(id)
                    .and_then(|record| record.deferred.clone())
                    .map(|deferred| (id.0.clone(), deferred))
            })
            .collect()
    }
}

impl SourceGrants for NativeSources {
    // reuse-ignore: moved unchanged from upload_fs.rs in the LUP split (name overlap only)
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
        if record.deferred.is_some() {
            // A large-drop folder resolves as a job, never as a file list.
            return Err(DomainError::InvalidInput);
        }
        Ok((record.candidate.clone(), record.files.clone(), record.empty))
    }

    // reuse-ignore: SourceGrants port impl; the name is the port contract, not a second implementation
    fn folder_job_source(
        &self,
        session: &str,
        grant: &SourceGrantId,
    ) -> Result<Option<FolderJobSource>, DomainError> {
        let grants = mypikpak_core::sync::lock(&self.grants);
        if grants.session.as_deref() != Some(session) {
            return Err(DomainError::SourceUnreadable);
        }
        let record = grants
            .by_id
            .get(grant)
            .ok_or(DomainError::SourceUnreadable)?;
        let Some(deferred) = &record.deferred else {
            return Ok(None);
        };
        Ok(Some(FolderJobSource {
            root: private_path(&deferred.root)?,
            name: deferred.name.clone(),
        }))
    }

    // reuse-ignore: SourceGrants port impl; the name is the port contract, not a second implementation
    fn folder_scan_progress(
        &self,
        session: &str,
        grant: &SourceGrantId,
    ) -> Option<(u64, u64, bool)> {
        let grants = mypikpak_core::sync::lock(&self.grants);
        if grants.session.as_deref() != Some(session) {
            return None;
        }
        let deferred = grants.by_id.get(grant)?.deferred.as_ref()?;
        let count = mypikpak_core::sync::lock(&deferred.count);
        Some((count.files, count.bytes, count.done))
    }

    fn count_folder<'a>(&'a self, root: &'a PrivatePath) -> TransferFuture<'a, FolderCount> {
        let root = root.clone();
        Box::pin(scan::count_with_slot(move || {
            scan::count_folder_tree(Path::new(&root.0))
        }))
    }

    // reuse-ignore: SourceGrants port impl; the name is the port contract, not a second implementation
    fn folder_portion<'a>(
        &'a self,
        root: &'a PrivatePath,
        cursor: Option<&'a str>,
        limit: usize,
    ) -> TransferFuture<'a, FolderPortion> {
        let root = root.clone();
        let cursor = cursor.map(str::to_string);
        let kept = mypikpak_core::sync::lock(&self.grants).portion.clone();
        blocking(move || {
            portion::folder_portion_walk(
                &mut mypikpak_core::sync::lock(&kept),
                Path::new(&root.0),
                cursor.as_deref(),
                limit,
            )
        })
    }

    fn folder_portion_for_paths<'a>(
        &'a self,
        root: &'a PrivatePath,
        paths: &'a [String],
    ) -> TransferFuture<'a, Vec<FolderPortionFile>> {
        let root = root.clone();
        let paths = paths.to_vec();
        blocking(move || portion::read_marked_paths(Path::new(&root.0), &paths))
    }

    fn folder_dirs<'a>(&'a self, root: &'a PrivatePath) -> TransferFuture<'a, Vec<String>> {
        let root = root.clone();
        blocking(move || portion::folder_dirs_walk(Path::new(&root.0)))
    }

    fn folder_dir_entries<'a>(
        &'a self,
        root: &'a PrivatePath,
        dir: &'a str,
    ) -> TransferFuture<'a, Vec<FolderDirEntry>> {
        let root = root.clone();
        let dir = dir.to_string();
        blocking(move || portion::folder_dir_entries_walk(Path::new(&root.0), &dir))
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

    // reuse-ignore: moved unchanged from upload_fs.rs in the LUP split (name overlap only)
    fn consume(&self, session: &str, ids: &[SourceGrantId]) {
        let mut grants = mypikpak_core::sync::lock(&self.grants);
        if grants.session.as_deref() == Some(session) {
            for id in ids {
                grants.by_id.remove(id);
                grants.exclusive.remove(id);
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

    // reuse-ignore: moved unchanged from upload_fs.rs in the LUP split (name overlap only)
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
    use super::budget_support;
    use super::*;
    use mypikpak_domain::transfers::UploadCandidateKind;
    use std::io::Write;
    use std::sync::Mutex;
    use std::time::Duration;

    #[test]
    fn cli_upload_grants_are_not_shared_with_a_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.txt");
        fs::write(&path, b"content").unwrap();
        let sources = NativeSources::new(false);
        sources.select_session(Some("session"));
        let selection = scan::scan(path, false).unwrap();
        let dialog = sources.issue("session", vec![selection.clone()]).unwrap();
        let cli = sources.issue_fresh("session", selection.clone()).unwrap();
        let second_cli = sources.issue_fresh("session", selection).unwrap();
        assert_ne!(dialog[0].0.source_grant_id, cli.0.source_grant_id);
        assert_ne!(cli.0.source_grant_id, second_cli.0.source_grant_id);
        sources.consume("session", std::slice::from_ref(&cli.0.source_grant_id));
        assert!(sources.resolve("session", &cli.0.source_grant_id).is_err());
        assert!(
            sources
                .resolve("session", &dialog[0].0.source_grant_id)
                .is_ok()
        );
        assert!(
            sources
                .resolve("session", &second_cli.0.source_grant_id)
                .is_ok()
        );

        sources.consume(
            "session",
            std::slice::from_ref(&dialog[0].0.source_grant_id),
        );
        let selection = scan::scan(dir.path().join("file.txt"), false).unwrap();
        let cli = sources.issue_fresh("session", selection.clone()).unwrap();
        let later_dialog = sources.issue("session", vec![selection]).unwrap();
        assert_ne!(cli.0.source_grant_id, later_dialog[0].0.source_grant_id);
    }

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

    /// LUP-B10 replaces the old 5 000-file refusal: a drop whose folders hold
    /// more than 500 files together is granted as path-only folders (one job
    /// per top folder) without listing a single file into the grant.
    #[tokio::test]
    async fn lup_b10_large_drop_is_granted_as_path_only_folders() {
        let dir = tempfile::tempdir().unwrap();
        let per = MAX_FOLDER_FILES / 2 + 1;
        for name in ["a", "b"] {
            let folder = dir.path().join(name);
            fs::create_dir(&folder).unwrap();
            for index in 0..per {
                fs::write(folder.join(format!("f{index}.bin")), []).unwrap();
            }
        }
        fs::write(dir.path().join("loose.bin"), b"x").unwrap();
        let selections = scan_dropped_paths(vec![
            dir.path().join("a"),
            dir.path().join("loose.bin"),
            dir.path().join("b"),
        ])
        .await
        .unwrap();
        assert_eq!(selections.len(), 3);
        for index in [0, 2] {
            let selection = &selections[index];
            assert!(selection.deferred.is_some());
            assert!(selection.files.is_empty());
            assert_eq!(selection.candidate.file_count, 0);
            assert!(matches!(
                selection.candidate.kind,
                UploadCandidateKind::Directory
            ));
        }
        // The loose file still scans as today.
        assert!(selections[1].deferred.is_none());
        assert_eq!(selections[1].files.len(), 1);
        // The background count fills the totals without opening files.
        let deferred = selections[0].deferred.clone().unwrap();
        count_deferred(
            deferred.root.clone(),
            deferred.count.clone(),
            Arc::new(|_, _, _| {}),
        )
        .await;
        let count = mypikpak_core::sync::lock(&deferred.count);
        assert!(count.done);
        assert_eq!(count.files, per as u64);
    }

    /// LUPB3-3: a count that failed is no result, whether it saw nothing or a part.
    #[tokio::test]
    async fn lupb3_3_a_failed_folder_count_never_reports_done() {
        let dir = tempfile::tempdir().unwrap();
        let partly = dir.path().join("partly");
        fs::create_dir_all(partly.join("a")).unwrap();
        fs::write(partly.join("a/1.bin"), b"123").unwrap();
        let too_deep = (0..MAX_FOLDER_DEPTH).fold(partly.clone(), |path, _| path.join("z"));
        fs::create_dir_all(too_deep).unwrap();
        for (root, seen) in [(dir.path().join("gone"), vec![]), (partly, vec![(1, 3)])] {
            let state = Arc::new(Mutex::new(FolderCountState::default()));
            let reports = Arc::new(Mutex::new(Vec::new()));
            let sink = reports.clone();
            count_deferred(
                root,
                state.clone(),
                Arc::new(move |files, bytes, done| {
                    mypikpak_core::sync::lock(&sink).push((files, bytes, done));
                }),
            )
            .await;
            let expected: Vec<(u64, u64, bool)> = seen
                .into_iter()
                .map(|(files, bytes)| (files, bytes, false))
                .collect();
            assert_eq!(*mypikpak_core::sync::lock(&reports), expected);
            assert!(!mypikpak_core::sync::lock(&state).done);
        }
    }

    #[tokio::test]
    async fn lup_b11_portion_walks_in_path_order_from_the_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("pics");
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("sub")).unwrap();
        for name in ["b.bin", "a.bin", "sub/c.bin", "sub/a.bin"] {
            fs::write(root.join(name), b"123456").unwrap();
        }
        let private = private_path(&root).unwrap();
        let sources = NativeSources::default();
        use mypikpak_core::transfers::ports::SourceGrants as _;
        let first = sources.folder_portion(&private, None, 2).await.unwrap();
        let names: Vec<_> = first.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["a.bin", "b.bin"]);
        assert!(!first.exhausted);
        assert_eq!(first.files[0].ordinal, 0);
        let cursor = "b.bin".to_string();
        let second = sources
            .folder_portion(&private, Some(&cursor), 2)
            .await
            .unwrap();
        let paths: Vec<_> = second
            .files
            .iter()
            .map(|f| format!("{}/{}", f.relative_dir, f.name))
            .collect();
        assert_eq!(paths, ["sub/a.bin", "sub/c.bin"]);
        assert!(second.exhausted);
        assert_eq!(second.files[0].fingerprint.size_bytes, 6);
        // The end-check walks see the same directories and entries.
        let dirs = sources.folder_dirs(&private).await.unwrap();
        assert_eq!(dirs, vec!["".to_string(), "sub".to_string()]);
        let entries = sources.folder_dir_entries(&private, "sub").await.unwrap();
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["a.bin", "c.bin"]);
    }

    /// Plan §5: 300 folders × 800 files. The drop grants within 300 ms
    /// (top paths only) and the background count of all 240 000 files stays
    /// under 20 s. Builds real files; runs in the perf workflow only.
    #[tokio::test]
    #[ignore = "perf: LUP, creates 240k temporary files"]
    async fn perf_lup_scan() {
        let dir = tempfile::tempdir().unwrap();
        let mut roots = Vec::new();
        for folder in 0..300 {
            let root = dir.path().join(format!("folder-{folder:03}"));
            fs::create_dir(&root).unwrap();
            for file in 0..800 {
                fs::write(root.join(format!("img-{file:04}.jpg")), []).unwrap();
            }
            roots.push(root);
        }
        let started = std::time::Instant::now();
        let selections = scan_dropped_paths(roots.clone()).await.unwrap();
        let grant_elapsed = started.elapsed();
        eprintln!("perf_lup_scan grant elapsed={grant_elapsed:?}");
        assert_eq!(selections.len(), 300);
        assert!(selections.iter().all(|s| s.deferred.is_some()));
        assert!(
            grant_elapsed < budget_support::budget(Duration::from_millis(300)),
            "drop to dialog budget"
        );
        let started = std::time::Instant::now();
        let mut files = 0_u64;
        for root in &roots {
            files += scan::count_folder_tree(root).unwrap().files;
        }
        let count_elapsed = started.elapsed();
        eprintln!("perf_lup_scan count elapsed={count_elapsed:?}");
        assert_eq!(files, 240_000);
        assert!(
            count_elapsed < budget_support::budget(Duration::from_secs(20)),
            "240k-file count budget"
        );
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

    /// F18: classify_large has the same depth cap as `walk` instead of
    /// recursing without bound.
    #[test]
    fn lup_f18_classify_large_caps_depth() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        fs::create_dir(&root).unwrap();
        let mut path = root.clone();
        for _ in 0..=MAX_FOLDER_DEPTH {
            path = path.join("d");
            fs::create_dir(&path).unwrap();
        }
        assert_eq!(
            scan::classify_large(std::slice::from_ref(&root)).unwrap_err(),
            DomainError::UploadLimitExceeded
        );
    }

    /// F18: a reparse point inside the tree is refused, as `walk` does.
    #[cfg(windows)]
    #[test]
    fn lup_f18_classify_large_rejects_reparse_point() {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let outside = dir.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("a.bin"), b"x").unwrap();
        let link = root.join("link");
        let status = Command::new("cmd")
            .arg("/C")
            .raw_arg(format!(
                "mklink /J \"{}\" \"{}\"",
                link.display(),
                outside.display()
            ))
            .status()
            .unwrap();
        assert!(status.success(), "junction created without admin");
        assert_eq!(
            scan::classify_large(std::slice::from_ref(&root)).unwrap_err(),
            DomainError::SourceUnreadable
        );
    }

    /// F19: at most `UPLOAD_FOLDER_COUNTS_MAX` folder counts run at one time.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn lup_b2_21_at_most_four_folder_counts_run_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut roots = Vec::new();
        for folder in 0..12 {
            let root = dir.path().join(format!("f{folder}"));
            fs::create_dir(&root).unwrap();
            for sub in 0..8 {
                let sub = root.join(format!("s{sub}"));
                fs::create_dir(&sub).unwrap();
                fs::write(sub.join("a.bin"), b"x").unwrap();
            }
            roots.push(root);
        }
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let peak = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut handles = Vec::new();
        for (index, root) in roots.into_iter().enumerate() {
            let active = Arc::clone(&active);
            let peak = Arc::clone(&peak);
            let started = Arc::new(std::sync::atomic::AtomicBool::new(false));
            handles.push(tokio::spawn(async move {
                if index % 2 == 0 {
                    scan::count_with_slot(move || {
                        let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(20));
                        let result = scan::count_folder_tree(&root);
                        active.fetch_sub(1, Ordering::SeqCst);
                        result
                    })
                    .await
                    .unwrap();
                    return;
                }
                count_deferred(
                    root,
                    Arc::new(Mutex::new(FolderCountState::default())),
                    Arc::new(move |_, _, done| {
                        use std::sync::atomic::Ordering;
                        if done {
                            if started.load(Ordering::SeqCst) {
                                active.fetch_sub(1, Ordering::SeqCst);
                            }
                            return;
                        }
                        if !started.swap(true, Ordering::SeqCst) {
                            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                            peak.fetch_max(now, Ordering::SeqCst);
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }),
                )
                .await;
            }));
        }
        for handle in handles {
            handle.await.unwrap();
        }
        assert!(
            peak.load(std::sync::atomic::Ordering::SeqCst)
                <= crate::limits::UPLOAD_FOLDER_COUNTS_MAX,
            "peak {}",
            peak.load(std::sync::atomic::Ordering::SeqCst)
        );
    }
}
