use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use mypikpak_core::transfers::ports::{Clock, TransferFuture, TransferRemote};
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
    transfers::{
        ChunkFuture, ChunkSource, DownloadSource, DownloadSourceKind, DownloadSourceToken,
        DownloadStream, FolderItem, FolderPage,
    },
};

use super::fixtures::{downloads, tree};
use super::scenarios::TransferScenario;
use super::state::FakeTransfer;

pub(super) const LINK_TTL_MS: u64 = 60_000;
pub(super) const SLOW_CHUNK_DELAY_MS: u64 = 200;
const FOLDER_PAGE_WIDTH: usize = 4;
pub(super) const PARTIAL_FAIL_CHILD: &str = "travel-img-2";

impl FakeTransfer {
    pub(super) fn resolve(
        &self,
        account: &str,
        id: &EntryId,
    ) -> Result<DownloadSource, DomainError> {
        let node = tree()
            .find(|record| record.account == account && record.entry == id.0)
            .ok_or(DomainError::DriveNotFound)?;
        let expires_at_ms = self.clock.now_ms() + LINK_TTL_MS;
        if node.category == EntryCategory::Folder {
            return Ok(DownloadSource {
                kind: DownloadSourceKind::Folder,
                name: node.name.into(),
                category: EntryCategory::Folder,
                token: None,
                size_bytes: None,
                identity: format!("synthetic-folder:{}", node.entry),
                expires_at_ms,
            });
        }
        if self.scenario == TransferScenario::FolderPartial && id.0 == PARTIAL_FAIL_CHILD {
            return Err(DomainError::NetworkFailed);
        }
        let record = downloads()
            .find(|record| record.account == account && record.entry == id.0)
            .ok_or(DomainError::DriveInvalidResponse)?;
        Ok(DownloadSource {
            kind: DownloadSourceKind::File,
            name: record.name.into(),
            category: record.category,
            token: Some(DownloadSourceToken(format!(
                "fake-token:{}:{}",
                account, record.entry
            ))),
            size_bytes: Some(record.total),
            identity: record.identity.into(),
            expires_at_ms,
        })
    }

    pub(super) fn open(
        &self,
        account: &str,
        token: &DownloadSourceToken,
        offset: u64,
        max_len: u64,
    ) -> Result<DownloadStream, DomainError> {
        let expected_prefix = format!("fake-token:{account}:");
        let entry = token
            .0
            .strip_prefix(&expected_prefix)
            .ok_or(DomainError::DriveNotFound)?;
        if self.scenario == TransferScenario::LinkExpiredOnce && !self.expired.swap(true, Relaxed) {
            return Err(DomainError::TransferSourceExpired);
        }
        if self.scenario == TransferScenario::RateLimitedOnce
            && !self.rate_limited.swap(true, Relaxed)
        {
            return Err(DomainError::RateLimited);
        }
        if self.scenario == TransferScenario::SegmentFailOnce
            && offset > 0
            && !self.segment_failed.swap(true, Relaxed)
        {
            return Err(DomainError::NetworkFailed);
        }
        let record = downloads()
            .find(|record| record.account == account && record.entry == entry)
            .ok_or(DomainError::DriveNotFound)?;
        if offset > record.total {
            return Err(DomainError::InvalidInput);
        }
        if self.scenario == TransferScenario::RangeUnsupported {
            return Ok(DownloadStream {
                start: 0,
                end: record.total,
                total: record.total,
                identity: record.identity.into(),
                chunks: Box::new(FakeChunks {
                    position: 0,
                    total: record.total,
                    seed: record.seed,
                    slow: false,
                    midstream: None,
                    clock: Arc::clone(&self.clock),
                }),
            });
        }
        let start = if self.scenario == TransferScenario::RangeMismatch {
            offset + 1
        } else {
            offset
        };
        let end = (offset + max_len).min(record.total);
        let midstream = (self.scenario == TransferScenario::MidStreamFailOnce)
            .then(|| Arc::clone(&self.midstream_failed));
        Ok(DownloadStream {
            start,
            end,
            total: record.total,
            identity: record.identity.into(),
            chunks: Box::new(FakeChunks {
                position: offset,
                total: end,
                seed: record.seed,
                slow: self.scenario == TransferScenario::Slow,
                midstream,
                clock: Arc::clone(&self.clock),
            }),
        })
    }

    pub(super) fn folder(
        &self,
        account: &str,
        id: &EntryId,
        cursor: Option<&str>,
    ) -> Result<FolderPage, DomainError> {
        if !tree().any(|record| {
            record.account == account
                && record.entry == id.0
                && record.category == EntryCategory::Folder
        }) {
            return Err(DomainError::DriveNotFound);
        }
        if self.scenario == TransferScenario::Empty {
            return Ok(FolderPage {
                items: Vec::new(),
                next_cursor: None,
            });
        }
        let mut children: Vec<FolderItem> = tree()
            .filter(|record| record.account == account && record.parent == Some(id.0.as_str()))
            .map(|record| {
                let folder = record.category == EntryCategory::Folder;
                let download = downloads()
                    .find(|download| download.account == account && download.entry == record.entry);
                let entry = DriveEntry {
                    width: None,
                    height: None,
                    id: EntryId(record.entry.into()),
                    name: record.name.into(),
                    kind: if folder {
                        EntryKind::Folder
                    } else {
                        EntryKind::File
                    },
                    category: record.category,
                    size_bytes: download.as_ref().map(|download| download.total),
                    content_hash: None,
                    modified_at: record.modified_at.map(str::to_string),
                    created_at: record.modified_at.map(str::to_string),
                    starred: record.starred,
                };
                // TRF-D05: the listing mirrors the fixture identity verbatim; only
                // the partial-failure child is withheld, so its enqueue-time
                // resolve still fails the way the replayed test records it.
                let withheld = self.scenario == TransferScenario::FolderPartial
                    && record.entry == PARTIAL_FAIL_CHILD;
                let identity = (!folder && !withheld)
                    .then_some(download)
                    .flatten()
                    .map(|record| record.identity.into());
                FolderItem { entry, identity }
            })
            .collect();
        children.sort_by(|a, b| a.entry.id.0.cmp(&b.entry.id.0));
        let offset = cursor
            .map(|value| {
                value
                    .parse::<usize>()
                    .map_err(|_| DomainError::DriveInvalidResponse)
            })
            .transpose()?
            .unwrap_or(0);
        let end = offset
            .checked_add(FOLDER_PAGE_WIDTH)
            .ok_or(DomainError::DriveInvalidResponse)?;
        let next_cursor = (end < children.len()).then(|| end.to_string());
        Ok(FolderPage {
            items: children
                .into_iter()
                .skip(offset)
                .take(FOLDER_PAGE_WIDTH)
                .collect(),
            next_cursor,
        })
    }
}

struct FakeChunks {
    position: u64,
    total: u64,
    seed: u64,
    slow: bool,
    midstream: Option<Arc<AtomicBool>>,
    clock: Arc<dyn Clock>,
}

impl ChunkSource for FakeChunks {
    fn next_chunk<'a>(&'a mut self, max_len: u64) -> ChunkFuture<'a> {
        Box::pin(async move {
            if self.position >= self.total {
                return Ok(None);
            }
            if let Some(failed) = self.midstream.as_ref()
                && self.position >= self.seed * 65_536
                && !failed.swap(true, Relaxed)
            {
                return Err(DomainError::NetworkFailed);
            }
            if self.slow {
                let deadline = self.clock.now_ms() + SLOW_CHUNK_DELAY_MS;
                self.clock.sleep_until(deadline).await?;
            }
            let len = max_len.min(self.total - self.position) as usize;
            let bytes = (0..len)
                .map(|index| (((self.position + index as u64) * 31 + 7) % 256) as u8)
                .collect();
            self.position += len as u64;
            Ok(Some(bytes))
        })
    }
}

impl TransferRemote for FakeTransfer {
    fn resolve_source<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> TransferFuture<'a, DownloadSource> {
        self.resolve_calls.fetch_add(1, Relaxed);
        Box::pin(async move { self.resolve(account, id) })
    }

    fn open_stream<'a>(
        &'a self,
        account: &'a AccountScope,
        token: &'a DownloadSourceToken,
        offset: u64,
        max_len: u64,
    ) -> TransferFuture<'a, DownloadStream> {
        self.open_calls.fetch_add(1, Relaxed);
        Box::pin(async move { self.open(account, token, offset, max_len) })
    }

    fn list_folder_children<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
        cursor: Option<&'a str>,
    ) -> TransferFuture<'a, FolderPage> {
        self.folder_calls.fetch_add(1, Relaxed);
        Box::pin(async move { self.folder(account, id, cursor) })
    }
}
