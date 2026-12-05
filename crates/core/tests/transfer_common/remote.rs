use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};

use mypikpak_core::transfers::ports::{Clock, TransferFuture, TransferRemote};
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
    transfers::{
        ChunkFuture, ChunkSource, DownloadSource, DownloadSourceKind, DownloadSourceToken,
        DownloadStream, FolderPage,
    },
};
use tokio::sync::oneshot;

use super::{TestClock, pattern};

pub struct SourceSpec {
    pub kind: DownloadSourceKind,
    pub name: String,
    pub category: EntryCategory,
    pub total: u64,
    pub identity: String,
}

pub struct FakeRemote {
    pub clock: Arc<TestClock>,
    pub sources: Mutex<HashMap<String, SourceSpec>>,
    pub folders: Mutex<HashMap<String, Vec<DriveEntry>>>,
    pub resolve_log: Mutex<Vec<String>>,
    pub open_log: Mutex<Vec<(String, u64)>>,
    pub folder_log: Mutex<Vec<(String, Option<String>)>>,
    pub resolve_fail_once: Mutex<HashMap<String, DomainError>>,
    pub open_fail_once: Mutex<HashMap<String, DomainError>>,
    pub identity_override: Mutex<HashMap<String, String>>,
    pub expire_enabled: AtomicBool,
    pub expired_once: AtomicBool,
    pub wrong_start: AtomicBool,
    pub midstream_fail_after: Mutex<Option<u64>>,
    pub chunk_gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    pub gate_after_bytes: AtomicU64,
    pub duplicate_folder_cursor: AtomicBool,
    pub empty_folders: AtomicBool,
}

impl FakeRemote {
    pub fn new(clock: Arc<TestClock>) -> Self {
        Self {
            clock,
            sources: Mutex::default(),
            folders: Mutex::default(),
            resolve_log: Mutex::default(),
            open_log: Mutex::default(),
            folder_log: Mutex::default(),
            resolve_fail_once: Mutex::default(),
            open_fail_once: Mutex::default(),
            identity_override: Mutex::default(),
            expire_enabled: AtomicBool::new(false),
            expired_once: AtomicBool::new(false),
            wrong_start: AtomicBool::new(false),
            midstream_fail_after: Mutex::new(None),
            chunk_gate: Mutex::new(None),
            gate_after_bytes: AtomicU64::new(0),
            duplicate_folder_cursor: AtomicBool::new(false),
            empty_folders: AtomicBool::new(false),
        }
    }

    pub fn add_file(&self, id: &str, name: &str, category: EntryCategory, total: u64) {
        self.sources.lock().unwrap().insert(
            id.into(),
            SourceSpec {
                kind: DownloadSourceKind::File,
                name: name.into(),
                category,
                total,
                identity: format!("identity:{id}"),
            },
        );
    }

    pub fn add_folder(&self, id: &str, name: &str, children: Vec<DriveEntry>) {
        self.sources.lock().unwrap().insert(
            id.into(),
            SourceSpec {
                kind: DownloadSourceKind::Folder,
                name: name.into(),
                category: EntryCategory::Folder,
                total: 0,
                identity: format!("folder:{id}"),
            },
        );
        self.folders.lock().unwrap().insert(id.into(), children);
    }

    pub fn resolve_count(&self) -> usize {
        self.resolve_log.lock().unwrap().len()
    }

    pub fn open_count(&self) -> usize {
        self.open_log.lock().unwrap().len()
    }

    pub fn gate_first_chunk(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        *self.chunk_gate.lock().unwrap() = Some((entered_tx, release_rx));
        (entered_rx, release_tx)
    }
}

pub fn file_entry(id: &str, name: &str, category: EntryCategory) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(id.into()),
        name: name.into(),
        kind: EntryKind::File,
        category,
        size_bytes: None,
        content_hash: None,
        modified_at: None,
        created_at: None,
        starred: false,
    }
}

pub fn folder_entry(id: &str, name: &str) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(id.into()),
        name: name.into(),
        kind: EntryKind::Folder,
        category: EntryCategory::Folder,
        size_bytes: None,
        content_hash: None,
        modified_at: None,
        created_at: None,
        starred: false,
    }
}

impl TransferRemote for FakeRemote {
    fn resolve_source<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> TransferFuture<'a, DownloadSource> {
        Box::pin(async move {
            self.resolve_log.lock().unwrap().push(id.0.clone());
            if let Some(error) = self.resolve_fail_once.lock().unwrap().remove(&id.0) {
                return Err(error);
            }
            let sources = self.sources.lock().unwrap();
            let spec = sources.get(&id.0).ok_or(DomainError::DriveNotFound)?;
            let identity = self
                .identity_override
                .lock()
                .unwrap()
                .get(&id.0)
                .cloned()
                .unwrap_or_else(|| spec.identity.clone());
            let folder = spec.kind == DownloadSourceKind::Folder;
            let _ = account;
            Ok(DownloadSource {
                kind: spec.kind,
                name: spec.name.clone(),
                category: spec.category,
                token: (!folder).then(|| DownloadSourceToken(format!("token:{}", id.0))),
                size_bytes: (!folder).then_some(spec.total),
                identity,
                expires_at_ms: self.clock.now_ms() + 60_000,
            })
        })
    }

    fn open_stream<'a>(
        &'a self,
        account: &'a AccountScope,
        token: &'a DownloadSourceToken,
        offset: u64,
        max_len: u64,
    ) -> TransferFuture<'a, DownloadStream> {
        Box::pin(async move {
            let id = token
                .0
                .strip_prefix("token:")
                .ok_or(DomainError::DriveNotFound)?
                .to_string();
            self.open_log.lock().unwrap().push((id.clone(), offset));
            let _ = account;
            if self.expire_enabled.load(Relaxed) && !self.expired_once.swap(true, Relaxed) {
                return Err(DomainError::TransferSourceExpired);
            }
            if let Some(error) = self.open_fail_once.lock().unwrap().remove(&id) {
                return Err(error);
            }
            let sources = self.sources.lock().unwrap();
            let spec = sources.get(&id).ok_or(DomainError::DriveNotFound)?;
            if offset > spec.total {
                return Err(DomainError::InvalidInput);
            }
            let start = if self.wrong_start.load(Relaxed) {
                offset + 1
            } else {
                offset
            };
            let identity = self
                .identity_override
                .lock()
                .unwrap()
                .get(&id)
                .cloned()
                .unwrap_or_else(|| spec.identity.clone());
            Ok(DownloadStream {
                start,
                end: (offset + max_len).min(spec.total),
                total: spec.total,
                identity,
                chunks: Box::new(MemChunks {
                    position: offset,
                    total: spec.total,
                    fail_after: self.midstream_fail_after.lock().unwrap().take(),
                    gate: self.chunk_gate.lock().unwrap().take(),
                    gate_after: self.gate_after_bytes.load(Relaxed),
                }),
            })
        })
    }

    fn list_folder_children<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
        cursor: Option<&'a str>,
    ) -> TransferFuture<'a, FolderPage> {
        Box::pin(async move {
            self.folder_log
                .lock()
                .unwrap()
                .push((id.0.clone(), cursor.map(str::to_string)));
            let _ = account;
            if self.empty_folders.load(Relaxed) {
                return Ok(FolderPage {
                    items: Vec::new(),
                    next_cursor: None,
                });
            }
            let folders = self.folders.lock().unwrap();
            let children = folders.get(&id.0).ok_or(DomainError::DriveNotFound)?;
            let offset = cursor
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| DomainError::DriveInvalidResponse)
                })
                .transpose()?
                .unwrap_or(0);
            let end = offset + 2;
            let next_cursor = if end < children.len() {
                Some(end.to_string())
            } else if self.duplicate_folder_cursor.load(Relaxed) && offset > 0 {
                Some(offset.to_string())
            } else {
                None
            };
            Ok(FolderPage {
                items: children.iter().skip(offset).take(2).cloned().collect(),
                next_cursor,
            })
        })
    }
}

struct MemChunks {
    position: u64,
    total: u64,
    fail_after: Option<u64>,
    gate: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    gate_after: u64,
}

impl ChunkSource for MemChunks {
    fn next_chunk<'a>(&'a mut self, max_len: u64) -> ChunkFuture<'a> {
        Box::pin(async move {
            if self.position >= self.gate_after
                && let Some((entered, release)) = self.gate.take()
            {
                let _ = entered.send(());
                if release.await.is_err() {
                    return Err(DomainError::Cancelled);
                }
            }
            if self.position >= self.total {
                return Ok(None);
            }
            if self
                .fail_after
                .is_some_and(|threshold| self.position >= threshold)
            {
                return Err(DomainError::NetworkFailed);
            }
            let len = max_len.min(self.total - self.position);
            let bytes = pattern(self.position, len);
            self.position += len;
            Ok(Some(bytes))
        })
    }
}
