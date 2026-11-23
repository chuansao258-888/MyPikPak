use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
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

const DOWNLOADS: &str = include_str!("../../../specs/fixtures/transfers/downloads.tsv");
const TREE: &str = include_str!("../../../specs/fixtures/drive/entries.tsv");
const LINK_TTL_MS: u64 = 60_000;
const SLOW_CHUNK_DELAY_MS: u64 = 200;
const FOLDER_PAGE_WIDTH: usize = 4;
const PARTIAL_FAIL_CHILD: &str = "travel-img-2";

fn category(value: &str) -> EntryCategory {
    match value {
        "folder" => EntryCategory::Folder,
        "video" => EntryCategory::Video,
        "image" => EntryCategory::Image,
        "audio" => EntryCategory::Audio,
        "doc" => EntryCategory::Doc,
        "archive" => EntryCategory::Archive,
        "other" => EntryCategory::Other,
        _ => panic!("invalid synthetic transfer category"),
    }
}

struct DownloadRecord {
    account: &'static str,
    entry: &'static str,
    name: &'static str,
    category: EntryCategory,
    total: u64,
    identity: &'static str,
    seed: u64,
}

fn downloads() -> impl Iterator<Item = DownloadRecord> {
    DOWNLOADS.lines().map(|line| {
        let columns: Vec<_> = line.split('\t').collect();
        let [account, entry, name, kind, total, identity, seed] = columns[..] else {
            panic!("invalid synthetic download record");
        };
        DownloadRecord {
            account,
            entry,
            name,
            category: category(kind),
            total: total.parse().expect("synthetic download size"),
            identity,
            seed: seed.parse().expect("synthetic scenario seed"),
        }
    })
}

struct TreeRecord {
    account: &'static str,
    parent: Option<&'static str>,
    entry: &'static str,
    name: &'static str,
    category: EntryCategory,
    modified_at: Option<&'static str>,
    starred: bool,
}

fn tree() -> impl Iterator<Item = TreeRecord> {
    TREE.lines().map(|line| {
        let columns: Vec<_> = line.split('\t').collect();
        let [account, parent, entry, name, kind, _size, time, starred] = columns[..] else {
            panic!("invalid synthetic drive record");
        };
        TreeRecord {
            account,
            parent: (parent != "__root__").then_some(parent),
            entry,
            name,
            category: category(kind),
            modified_at: (!time.is_empty()).then_some(time),
            starred: starred == "1",
        }
    })
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum TransferScenario {
    #[default]
    Normal,
    LinkExpiredOnce,
    MidStreamFailOnce,
    Slow,
    RateLimitedOnce,
    RangeMismatch,
    FolderPartial,
    Empty,
}

pub struct FakeTransfer {
    scenario: TransferScenario,
    clock: Arc<dyn Clock>,
    expired: AtomicBool,
    rate_limited: AtomicBool,
    midstream_failed: Arc<AtomicBool>,
    resolve_calls: AtomicUsize,
    open_calls: AtomicUsize,
    folder_calls: AtomicUsize,
}

impl FakeTransfer {
    pub fn new(scenario: TransferScenario, clock: Arc<dyn Clock>) -> Self {
        Self {
            scenario,
            clock,
            expired: AtomicBool::new(false),
            rate_limited: AtomicBool::new(false),
            midstream_failed: Arc::new(AtomicBool::new(false)),
            resolve_calls: AtomicUsize::new(0),
            open_calls: AtomicUsize::new(0),
            folder_calls: AtomicUsize::new(0),
        }
    }

    pub fn calls(&self) -> usize {
        self.resolve_calls() + self.open_calls() + self.folder_calls()
    }

    pub fn resolve_calls(&self) -> usize {
        self.resolve_calls.load(Relaxed)
    }

    pub fn open_calls(&self) -> usize {
        self.open_calls.load(Relaxed)
    }

    pub fn folder_calls(&self) -> usize {
        self.folder_calls.load(Relaxed)
    }

    fn resolve(&self, account: &str, id: &EntryId) -> Result<DownloadSource, DomainError> {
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

    fn open(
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
        let record = downloads()
            .find(|record| record.account == account && record.entry == entry)
            .ok_or(DomainError::DriveNotFound)?;
        if offset > record.total {
            return Err(DomainError::InvalidInput);
        }
        let start = if self.scenario == TransferScenario::RangeMismatch {
            offset + 1
        } else {
            offset
        };
        let midstream = (self.scenario == TransferScenario::MidStreamFailOnce)
            .then(|| Arc::clone(&self.midstream_failed));
        Ok(DownloadStream {
            start,
            end: (offset + max_len).min(record.total),
            total: record.total,
            identity: record.identity.into(),
            chunks: Box::new(FakeChunks {
                position: offset,
                total: record.total,
                seed: record.seed,
                slow: self.scenario == TransferScenario::Slow,
                midstream,
                clock: Arc::clone(&self.clock),
            }),
        })
    }

    fn folder(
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
        let mut children: Vec<DriveEntry> = tree()
            .filter(|record| record.account == account && record.parent == Some(id.0.as_str()))
            .map(|record| DriveEntry {
                id: EntryId(record.entry.into()),
                name: record.name.into(),
                kind: if record.category == EntryCategory::Folder {
                    EntryKind::Folder
                } else {
                    EntryKind::File
                },
                category: record.category,
                size_bytes: downloads()
                    .find(|download| download.account == account && download.entry == record.entry)
                    .map(|download| download.total),
                modified_at: record.modified_at.map(str::to_string),
                starred: record.starred,
            })
            .collect();
        children.sort_by(|a, b| a.id.0.cmp(&b.id.0));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    struct TestClock {
        now: AtomicU64,
    }

    impl TestClock {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                now: AtomicU64::new(1_700_000_000_000),
            })
        }
    }

    impl Clock for TestClock {
        fn now_ms(&self) -> u64 {
            self.now.load(Relaxed)
        }

        fn sleep_until<'a>(&'a self, deadline_ms: u64) -> TransferFuture<'a, ()> {
            self.now.fetch_max(deadline_ms, Relaxed);
            Box::pin(std::future::ready(Ok(())))
        }
    }

    async fn drain(stream: &mut DownloadStream, chunk_len: u64) -> Result<Vec<u8>, DomainError> {
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.chunks.next_chunk(chunk_len).await? {
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    fn pattern(offset: u64, len: u64) -> Vec<u8> {
        (0..len)
            .map(|index| (((offset + index) * 31 + 7) % 256) as u8)
            .collect()
    }

    #[tokio::test]
    async fn fixture_metadata_is_account_scoped_and_folder_sources_have_no_token() {
        let clock = TestClock::new();
        let api = FakeTransfer::new(TransferScenario::Normal, clock.clone());
        let account = "synthetic-a".to_string();
        let source = api
            .resolve_source(&account, &EntryId("fixture-video-1".into()))
            .await
            .unwrap();
        assert_eq!(source.kind, DownloadSourceKind::File);
        assert_eq!(source.name, "海边日记.mp4");
        assert_eq!(source.size_bytes, Some(1_048_576));
        assert_eq!(source.identity, "synthetic-object:fixture-video-1:v1");
        assert_eq!(source.expires_at_ms, clock.now_ms() + LINK_TTL_MS);
        assert!(source.token.is_some());
        let folder = api
            .resolve_source(&account, &EntryId("fixture-folder-travel".into()))
            .await
            .unwrap();
        assert_eq!(folder.kind, DownloadSourceKind::Folder);
        assert!(folder.token.is_none() && folder.size_bytes.is_none());
        assert_eq!(
            api.resolve_source(&account, &EntryId("missing".into()))
                .await
                .err(),
            Some(DomainError::DriveNotFound)
        );
        assert_eq!(
            api.resolve_source(
                &"synthetic-b".to_string(),
                &EntryId("fixture-video-1".into())
            )
            .await
            .err(),
            Some(DomainError::DriveNotFound)
        );
        let b = api
            .resolve_source(&"synthetic-b".to_string(), &EntryId("fixture-b-1".into()))
            .await
            .unwrap();
        assert_eq!(b.size_bytes, Some(1024));
        assert_eq!(api.resolve_calls(), 5);
        assert_eq!(api.calls(), 5);
    }

    #[tokio::test]
    async fn streams_serve_exact_ranges_and_resume_from_any_offset() {
        let api = FakeTransfer::default_with_clock();
        let account = "synthetic-a".to_string();
        let source = api
            .resolve_source(&account, &EntryId("fixture-doc-1".into()))
            .await
            .unwrap();
        let total = source.size_bytes.unwrap();
        let mut stream = api
            .open_stream(&account, source.token.as_ref().unwrap(), 0, total)
            .await
            .unwrap();
        assert_eq!((stream.start, stream.end, stream.total), (0, total, total));
        assert_eq!(drain(&mut stream, 1000).await.unwrap(), pattern(0, total));
        let offset = 65_536 + 13;
        let mut resumed = api
            .open_stream(
                &account,
                source.token.as_ref().unwrap(),
                offset,
                total - offset,
            )
            .await
            .unwrap();
        assert_eq!(resumed.start, offset);
        assert_eq!(
            drain(&mut resumed, 65_536).await.unwrap(),
            pattern(offset, total - offset)
        );
        assert_eq!(api.open_calls(), 2);
    }

    #[tokio::test]
    async fn link_expiry_and_rate_limit_fail_once_then_recover() {
        let account = "synthetic-a".to_string();
        for (scenario, error) in [
            (
                TransferScenario::LinkExpiredOnce,
                DomainError::TransferSourceExpired,
            ),
            (TransferScenario::RateLimitedOnce, DomainError::RateLimited),
        ] {
            let api = FakeTransfer::new(scenario, TestClock::new());
            let source = api
                .resolve_source(&account, &EntryId("fixture-image-1".into()))
                .await
                .unwrap();
            let token = source.token.unwrap();
            let total = source.size_bytes.unwrap();
            assert_eq!(
                api.open_stream(&account, &token, 0, total).await.err(),
                Some(error)
            );
            let mut stream = api.open_stream(&account, &token, 0, total).await.unwrap();
            assert_eq!(
                drain(&mut stream, 65_536).await.unwrap().len() as u64,
                total
            );
            assert_eq!(api.open_calls(), 2);
        }
    }

    #[tokio::test]
    async fn midstream_failure_happens_once_after_seed_chunks() {
        let api = FakeTransfer::new(TransferScenario::MidStreamFailOnce, TestClock::new());
        let account = "synthetic-a".to_string();
        let source = api
            .resolve_source(&account, &EntryId("fixture-archive-1".into()))
            .await
            .unwrap();
        let token = source.token.unwrap();
        let total = source.size_bytes.unwrap();
        let mut stream = api.open_stream(&account, &token, 0, total).await.unwrap();
        let mut received = 0u64;
        loop {
            match stream.chunks.next_chunk(65_536).await {
                Ok(Some(chunk)) => received += chunk.len() as u64,
                Ok(None) => panic!("stream ended before the injected failure"),
                Err(error) => {
                    assert_eq!(error, DomainError::NetworkFailed);
                    break;
                }
            }
        }
        assert_eq!(received, source_seed_chunks(&api) * 65_536);
        let mut retry = api
            .open_stream(&account, &token, received, total - received)
            .await
            .unwrap();
        assert_eq!(
            drain(&mut retry, 65_536).await.unwrap(),
            pattern(received, total - received)
        );
    }

    fn source_seed_chunks(_api: &FakeTransfer) -> u64 {
        downloads()
            .find(|record| record.entry == "fixture-archive-1")
            .unwrap()
            .seed
    }

    #[tokio::test]
    async fn range_mismatch_returns_a_wrong_start() {
        let api = FakeTransfer::new(TransferScenario::RangeMismatch, TestClock::new());
        let account = "synthetic-a".to_string();
        let source = api
            .resolve_source(&account, &EntryId("fixture-audio-1".into()))
            .await
            .unwrap();
        let stream = api
            .open_stream(&account, source.token.as_ref().unwrap(), 4096, 65_536)
            .await
            .unwrap();
        assert_eq!(stream.start, 4097);
    }

    #[tokio::test]
    async fn slow_scenario_is_gated_by_the_injected_clock() {
        let clock = TestClock::new();
        let start = clock.now_ms();
        let api = FakeTransfer::new(TransferScenario::Slow, clock.clone());
        let account = "synthetic-a".to_string();
        let source = api
            .resolve_source(&account, &EntryId("travel-doc-1".into()))
            .await
            .unwrap();
        let mut stream = api
            .open_stream(&account, source.token.as_ref().unwrap(), 0, 14_336)
            .await
            .unwrap();
        let bytes = drain(&mut stream, 4096).await.unwrap();
        assert_eq!(bytes.len(), 14_336);
        assert_eq!(clock.now_ms() - start, 4 * SLOW_CHUNK_DELAY_MS);
    }

    #[tokio::test]
    async fn folder_pages_reuse_the_drive_tree_and_partial_scenario_fails_one_child() {
        let account = "synthetic-a".to_string();
        let api = FakeTransfer::default_with_clock();
        let folder = EntryId("fixture-folder-travel".into());
        let first = api
            .list_folder_children(&account, &folder, None)
            .await
            .unwrap();
        assert_eq!(first.items.len(), 4);
        assert_eq!(first.next_cursor.as_deref(), Some("4"));
        let second = api
            .list_folder_children(&account, &folder, first.next_cursor.as_deref())
            .await
            .unwrap();
        assert_eq!(second.items.len(), 2);
        assert!(second.next_cursor.is_none());
        assert!(
            first
                .items
                .iter()
                .chain(&second.items)
                .any(|entry| entry.id.0 == "travel-folder-sub")
        );
        assert_eq!(
            api.list_folder_children(&account, &EntryId("fixture-folder-empty".into()), None)
                .await
                .unwrap()
                .items
                .len(),
            0
        );
        assert_eq!(
            api.list_folder_children(&account, &EntryId("fixture-doc-1".into()), None)
                .await
                .err(),
            Some(DomainError::DriveNotFound)
        );
        let partial = FakeTransfer::new(TransferScenario::FolderPartial, TestClock::new());
        assert_eq!(
            partial
                .resolve_source(&account, &EntryId(PARTIAL_FAIL_CHILD.into()))
                .await
                .err(),
            Some(DomainError::NetworkFailed)
        );
        assert!(
            partial
                .resolve_source(&account, &EntryId("travel-img-1".into()))
                .await
                .is_ok()
        );
        let empty = FakeTransfer::new(TransferScenario::Empty, TestClock::new());
        assert!(
            empty
                .list_folder_children(&account, &folder, None)
                .await
                .unwrap()
                .items
                .is_empty()
        );
        assert!(
            empty
                .resolve_source(&account, &EntryId("fixture-video-1".into()))
                .await
                .is_ok()
        );
        assert_eq!(api.folder_calls(), 4);
    }

    impl FakeTransfer {
        fn default_with_clock() -> Self {
            Self::new(TransferScenario::Normal, TestClock::new())
        }
    }
}
