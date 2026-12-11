use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use mypikpak_core::transfers::ports::{
    CandidateState, CommitOutcome, DeleteOutcome, PreparedCommit, RevealOutcome, SegmentedWriter,
    StagingWriter, TransferFileSystem, TransferFuture,
};
use mypikpak_domain::{
    error::DomainError,
    transfers::{FileIdentity, FinalFile, PrivatePath, StagingFile, TransferId},
};
use tokio::sync::oneshot;

pub struct FsEntry {
    pub owner: Option<String>,
    pub bytes: u64,
    pub identity: Option<FileIdentity>,
}

struct PreparedEntry {
    owner: String,
    destination: String,
    bytes: u64,
    identity: Option<FileIdentity>,
}

#[derive(Default)]
struct FsInner {
    staging: HashMap<String, FsEntry>,
    files: HashMap<String, FsEntry>,
    prepared: HashMap<String, PreparedEntry>,
    dirs: HashSet<String>,
    delete_completed_log: Vec<String>,
    reveal_log: Vec<String>,
    finalize_log: Vec<String>,
    finalize_gate: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    fail_method: Option<(&'static str, DomainError)>,
    panic_method: Option<&'static str>,
    cross_volume: bool,
    identity_unavailable: bool,
}

#[derive(Clone, Default)]
pub struct FakeFs {
    inner: Arc<Mutex<FsInner>>,
}

pub fn join_path(destination: &PrivatePath, relative_dir: &str, name: &str) -> String {
    if relative_dir.is_empty() {
        format!("{}/{name}", destination.0)
    } else {
        format!("{}/{relative_dir}/{name}", destination.0)
    }
}

impl FakeFs {
    pub fn gate_finalize(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered, enter) = oneshot::channel();
        let (release, released) = oneshot::channel();
        self.inner.lock().unwrap().finalize_gate = Some((entered, released));
        (enter, release)
    }
    pub fn set_cross_volume(&self, cross_volume: bool) {
        self.inner.lock().unwrap().cross_volume = cross_volume;
    }

    pub fn set_identity_unavailable(&self, unavailable: bool) {
        self.inner.lock().unwrap().identity_unavailable = unavailable;
    }

    pub fn fail_next(&self, method: &'static str, error: DomainError) {
        self.inner.lock().unwrap().fail_method = Some((method, error));
    }

    /// TRF-D06: the next call of `method` panics the worker task instead of
    /// answering, standing in for a crash inside the provider or staging layer.
    pub fn panic_next(&self, method: &'static str) {
        self.inner.lock().unwrap().panic_method = Some(method);
    }

    pub fn put_staging(&self, path: &str, owner: &str, bytes: u64, identity: Option<FileIdentity>) {
        self.inner.lock().unwrap().staging.insert(
            path.into(),
            FsEntry {
                owner: Some(owner.into()),
                bytes,
                identity,
            },
        );
    }

    pub fn put_final(&self, path: &str, bytes: u64, identity: Option<FileIdentity>) {
        self.inner.lock().unwrap().files.insert(
            path.into(),
            FsEntry {
                owner: None,
                bytes,
                identity,
            },
        );
    }

    pub fn put_prepared(
        &self,
        path: &str,
        owner: &str,
        destination: &str,
        bytes: u64,
        identity: Option<FileIdentity>,
    ) {
        self.inner.lock().unwrap().prepared.insert(
            path.into(),
            PreparedEntry {
                owner: owner.into(),
                destination: destination.into(),
                bytes,
                identity,
            },
        );
    }

    pub fn staging_bytes(&self, path: &str) -> Option<u64> {
        self.inner
            .lock()
            .unwrap()
            .staging
            .get(path)
            .map(|entry| entry.bytes)
    }

    pub fn remove_staging(&self, path: &str) {
        self.inner.lock().unwrap().staging.remove(path);
    }

    pub fn final_entry(&self, path: &str) -> Option<(u64, Option<FileIdentity>)> {
        self.inner
            .lock()
            .unwrap()
            .files
            .get(path)
            .map(|entry| (entry.bytes, entry.identity.clone()))
    }

    pub fn prepared_count(&self) -> usize {
        self.inner.lock().unwrap().prepared.len()
    }

    pub fn file_count(&self) -> usize {
        self.inner.lock().unwrap().files.len()
    }

    pub fn staging_count(&self) -> usize {
        self.inner.lock().unwrap().staging.len()
    }

    pub fn delete_completed_log(&self) -> Vec<String> {
        self.inner.lock().unwrap().delete_completed_log.clone()
    }

    pub fn finalize_log(&self) -> Vec<String> {
        self.inner.lock().unwrap().finalize_log.clone()
    }

    fn take_writer_sync_panic(&self) -> bool {
        let mut inner = self.inner.lock().unwrap();
        inner.panic_method.take() == Some("writer_sync_data")
    }

    fn check_fail(inner: &mut FsInner, method: &'static str) -> Result<(), DomainError> {
        if inner.fail_method.is_some_and(|(name, _)| name == method) {
            let (_, error) = inner.fail_method.take().unwrap();
            return Err(error);
        }
        Ok(())
    }

    fn size_of(inner: &FsInner, path: &str) -> Option<u64> {
        inner
            .staging
            .get(path)
            .map(|entry| entry.bytes)
            .or_else(|| inner.files.get(path).map(|entry| entry.bytes))
    }

    fn identity_of(inner: &FsInner, path: &str) -> Option<FileIdentity> {
        inner
            .staging
            .get(path)
            .and_then(|entry| entry.identity.clone())
            .or_else(|| {
                inner
                    .files
                    .get(path)
                    .and_then(|entry| entry.identity.clone())
            })
    }
}

impl TransferFileSystem for FakeFs {
    fn create_staging<'a>(
        &'a self,
        id: &'a TransferId,
        owner: &'a str,
    ) -> TransferFuture<'a, StagingFile> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "create_staging")?;
            let path = format!("staging://{}/{owner}", id.0);
            inner.staging.insert(
                path.clone(),
                FsEntry {
                    owner: Some(owner.into()),
                    bytes: 0,
                    identity: None,
                },
            );
            Ok(StagingFile {
                path: PrivatePath(path),
                owner: owner.into(),
                identity: None,
            })
        })
    }

    fn staging_size<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, Option<u64>> {
        Box::pin(async move {
            let inner = self.inner.lock().unwrap();
            Ok(Self::size_of(&inner, &path.0))
        })
    }

    fn file_identity<'a>(
        &'a self,
        path: &'a PrivatePath,
    ) -> TransferFuture<'a, Option<FileIdentity>> {
        Box::pin(async move {
            let inner = self.inner.lock().unwrap();
            Ok(Self::identity_of(&inner, &path.0))
        })
    }

    fn open_append<'a>(
        &'a self,
        path: &'a PrivatePath,
        offset: u64,
    ) -> TransferFuture<'a, Box<dyn StagingWriter>> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "open_append")?;
            let entry = inner.staging.get(&path.0).ok_or(DomainError::FileFailed)?;
            if entry.bytes < offset {
                return Err(DomainError::FileFailed);
            }
            Ok(Box::new(MemWriter {
                fs: self.clone(),
                path: path.0.clone(),
                position: offset,
            }) as Box<dyn StagingWriter>)
        })
    }

    fn open_segmented<'a>(
        &'a self,
        path: &'a PrivatePath,
        total_size: u64,
    ) -> TransferFuture<'a, Arc<dyn SegmentedWriter>> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "open_segmented")?;
            let entry = inner
                .staging
                .get_mut(&path.0)
                .ok_or(DomainError::FileFailed)?;
            entry.bytes = total_size;
            Ok(Arc::new(MemSegmentedWriter {
                fs: self.clone(),
                path: path.0.clone(),
                total_size,
            }) as Arc<dyn SegmentedWriter>)
        })
    }

    fn prepare_commit<'a>(
        &'a self,
        staging: &'a StagingFile,
        destination: &'a PrivatePath,
        _relative_dir: &'a str,
        owner: &'a str,
    ) -> TransferFuture<'a, PreparedCommit> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "prepare_commit")?;
            let entry = inner
                .staging
                .get(&staging.path.0)
                .ok_or(DomainError::FileFailed)?;
            let bytes = entry.bytes;
            let identity = entry.identity.clone();
            if inner.cross_volume {
                let path = format!("prepared://{owner}");
                inner.prepared.insert(
                    path.clone(),
                    PreparedEntry {
                        owner: owner.into(),
                        destination: destination.0.clone(),
                        bytes,
                        identity: identity.clone(),
                    },
                );
                Ok(PreparedCommit {
                    source_path: PrivatePath(path),
                    source_identity: identity,
                    cross_volume: true,
                })
            } else {
                Ok(PreparedCommit {
                    source_path: staging.path.clone(),
                    source_identity: identity,
                    cross_volume: false,
                })
            }
        })
    }

    fn finalize_commit<'a>(
        &'a self,
        prepared: &'a PreparedCommit,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
        candidate: &'a str,
    ) -> TransferFuture<'a, CommitOutcome> {
        Box::pin(async move {
            let gate = self.inner.lock().unwrap().finalize_gate.take();
            if let Some((entered, released)) = gate {
                let _ = entered.send(());
                released.await.map_err(|_| DomainError::Cancelled)?;
            }
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "finalize_commit")?;
            let target = join_path(destination, relative_dir, candidate);
            inner.finalize_log.push(target.clone());
            if inner.files.contains_key(&target) {
                return Ok(CommitOutcome::NameTaken);
            }
            let (bytes, identity) = if prepared.cross_volume {
                let entry = inner
                    .prepared
                    .remove(&prepared.source_path.0)
                    .ok_or(DomainError::FileFailed)?;
                (entry.bytes, entry.identity)
            } else {
                let entry = inner
                    .staging
                    .remove(&prepared.source_path.0)
                    .ok_or(DomainError::FileFailed)?;
                (entry.bytes, entry.identity)
            };
            inner.files.insert(
                target.clone(),
                FsEntry {
                    owner: None,
                    bytes,
                    identity: identity.clone(),
                },
            );
            Ok(CommitOutcome::Committed(FinalFile {
                path: PrivatePath(target),
                identity,
            }))
        })
    }

    fn discard_prepared<'a>(&'a self, prepared: &'a PreparedCommit) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            if prepared.cross_volume {
                self.inner
                    .lock()
                    .unwrap()
                    .prepared
                    .remove(&prepared.source_path.0);
            }
            Ok(())
        })
    }

    fn discard_orphan_prepared<'a>(
        &'a self,
        destination: &'a PrivatePath,
        _id: &'a TransferId,
        owner: &'a str,
    ) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .unwrap()
                .prepared
                .retain(|_, entry| !(entry.owner == owner && entry.destination == destination.0));
            Ok(())
        })
    }

    fn delete_owned_staging<'a>(
        &'a self,
        staging: &'a StagingFile,
    ) -> TransferFuture<'a, DeleteOutcome> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "delete_owned_staging")?;
            match inner.staging.get(&staging.path.0) {
                None => Ok(DeleteOutcome::Missing),
                Some(entry) if entry.owner.as_deref() != Some(staging.owner.as_str()) => {
                    Ok(DeleteOutcome::IdentityMismatch)
                }
                Some(_) => {
                    inner.staging.remove(&staging.path.0);
                    Ok(DeleteOutcome::Deleted)
                }
            }
        })
    }

    fn delete_completed<'a>(&'a self, file: &'a FinalFile) -> TransferFuture<'a, DeleteOutcome> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "delete_completed")?;
            inner.delete_completed_log.push(file.path.0.clone());
            let Some(entry) = inner.files.get(&file.path.0) else {
                return Ok(DeleteOutcome::Missing);
            };
            if file.identity.is_some() && file.identity != entry.identity {
                return Ok(DeleteOutcome::IdentityMismatch);
            }
            inner.files.remove(&file.path.0);
            Ok(DeleteOutcome::Deleted)
        })
    }

    fn create_directory<'a>(
        &'a self,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
    ) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "create_directory")?;
            if !relative_dir.is_empty() {
                inner
                    .dirs
                    .insert(format!("{}/{relative_dir}", destination.0));
            }
            Ok(())
        })
    }

    fn inspect_candidate<'a>(
        &'a self,
        destination: &'a PrivatePath,
        relative_dir: &'a str,
        candidate: &'a str,
    ) -> TransferFuture<'a, CandidateState> {
        Box::pin(async move {
            let inner = self.inner.lock().unwrap();
            let target = join_path(destination, relative_dir, candidate);
            Ok(match inner.files.get(&target) {
                Some(entry) => CandidateState::Present {
                    path: PrivatePath(target),
                    identity: entry.identity.clone(),
                },
                None => CandidateState::Missing,
            })
        })
    }

    fn reveal<'a>(&'a self, file: &'a FinalFile) -> TransferFuture<'a, RevealOutcome> {
        Box::pin(async move {
            let mut inner = self.inner.lock().unwrap();
            Self::check_fail(&mut inner, "reveal")?;
            inner.reveal_log.push(file.path.0.clone());
            Ok(match inner.files.get(&file.path.0) {
                Some(entry) if file.identity.is_none() || entry.identity == file.identity => {
                    RevealOutcome::Revealed
                }
                _ => RevealOutcome::MissingOrReplaced,
            })
        })
    }
}

struct MemSegmentedWriter {
    fs: FakeFs,
    path: String,
    total_size: u64,
}

impl SegmentedWriter for MemSegmentedWriter {
    fn write_at<'a>(&'a self, offset: u64, bytes: &'a [u8]) -> TransferFuture<'a, ()> {
        let len = bytes.len() as u64;
        Box::pin(async move {
            let mut inner = self.fs.inner.lock().unwrap();
            let entry = inner
                .staging
                .get_mut(&self.path)
                .ok_or(DomainError::FileFailed)?;
            if offset + len > self.total_size {
                return Err(DomainError::FileFailed);
            }
            entry.bytes = entry.bytes.max(self.total_size);
            Ok(())
        })
    }

    fn sync_data<'a>(&'a self) -> TransferFuture<'a, Option<FileIdentity>> {
        Box::pin(async move {
            let mut inner = self.fs.inner.lock().unwrap();
            if inner.identity_unavailable {
                return Ok(None);
            }
            let entry = inner
                .staging
                .get_mut(&self.path)
                .ok_or(DomainError::FileFailed)?;
            let identity = FileIdentity {
                volume_serial: "vol-synthetic".into(),
                file_index: format!("index:{}:{}", self.path, entry.bytes),
            };
            entry.identity = Some(identity.clone());
            Ok(Some(identity))
        })
    }

    fn close(self: Arc<Self>) -> TransferFuture<'static, ()> {
        Box::pin(async move { Ok(()) })
    }
}

struct MemWriter {
    fs: FakeFs,
    path: String,
    position: u64,
}

impl StagingWriter for MemWriter {
    fn append<'a>(&'a mut self, bytes: &'a [u8]) -> TransferFuture<'a, ()> {
        Box::pin(async move {
            let mut inner = self.fs.inner.lock().unwrap();
            let entry = inner
                .staging
                .get_mut(&self.path)
                .ok_or(DomainError::FileFailed)?;
            if entry.bytes != self.position {
                return Err(DomainError::FileFailed);
            }
            entry.bytes += bytes.len() as u64;
            self.position = entry.bytes;
            Ok(())
        })
    }

    fn sync_data<'a>(&'a mut self) -> TransferFuture<'a, Option<FileIdentity>> {
        Box::pin(async move {
            // TRF-D06: the panic is raised with no lock held, so the rest of the
            // fixture still answers after the worker task dies.
            if self.fs.take_writer_sync_panic() {
                panic!("synthetic provider panic");
            }
            let mut inner = self.fs.inner.lock().unwrap();
            if inner.identity_unavailable {
                return Ok(None);
            }
            let entry = inner
                .staging
                .get_mut(&self.path)
                .ok_or(DomainError::FileFailed)?;
            let identity = FileIdentity {
                volume_serial: "vol-synthetic".into(),
                file_index: format!("index:{}:{}", self.path, entry.bytes),
            };
            entry.identity = Some(identity.clone());
            Ok(Some(identity))
        })
    }

    fn close(self: Box<Self>) -> TransferFuture<'static, ()> {
        Box::pin(async { Ok(()) })
    }
}
