use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use mypikpak_core::transfers::ports::{
    Clock, TransferFuture, TransferRemote, UploadPlan, UploadRemote,
};
use mypikpak_domain::{
    drive::{EntryId, EntryKind},
    error::DomainError,
    transfers::{DownloadSourceKind, DownloadStream, OperationId},
};

use super::download_remote::{LINK_TTL_MS, PARTIAL_FAIL_CHILD, SLOW_CHUNK_DELAY_MS};
use super::fixtures::{DOWNLOADS, TREE, UPLOADS, downloads, tree};
use super::{FakeTransfer, FakeUpload, TransferScenario, UploadScenario};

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

#[test]
fn upload_fixture_names_round_trip_and_unknown_names_stay_normal() {
    let names = UPLOADS
        .lines()
        .filter_map(|line| line.split_once('\t').map(|(name, _)| name))
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 10);
    for name in names {
        assert_eq!(UploadScenario::parse(name).name(), name);
    }
    assert_eq!(UploadScenario::parse("missing").name(), "normal");
}

#[tokio::test]
async fn upload_probe_plans_and_counters_are_deterministic() {
    use mypikpak_core::transfers::ports::{UploadTarget, UploadWrite};

    let api = FakeUpload::new(
        crate::drive::FakeDrive::new_shared_tree(),
        UploadScenario::InstantHit,
    );
    let account = "synthetic-a".to_string();
    let operation = OperationId("synthetic-operation".into());
    let target = UploadTarget {
        folder: None,
        folder_group: "synthetic".into(),
        relative_dir: String::new(),
        name: "sample.bin".into(),
    };
    let request = UploadWrite {
        operation: &operation,
        target: &target,
        size: 16,
        hash: "0123456789abcdef0123456789abcdef01234567",
    };
    assert_eq!(api.counts(), (0, 0, 0, 0));
    assert!(matches!(
        api.probe_instant(&account, &request).await.unwrap(),
        UploadPlan::InstantHit
    ));
    assert_eq!(api.counts(), (1, 0, 0, 0));
    assert!(matches!(
        api.probe_instant(&account, &request).await.unwrap(),
        UploadPlan::InstantHit
    ));
    assert_eq!(api.counts(), (2, 0, 0, 0));
    let invalid = UploadWrite {
        hash: "not-a-hash",
        ..request
    };
    assert_eq!(
        api.probe_instant(&account, &invalid).await.err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(api.counts(), (3, 0, 0, 0));
}

#[tokio::test]
async fn upload_creates_relative_folders_and_numbers_conflicting_names() {
    use mypikpak_core::transfers::ports::{UploadTarget, UploadWrite};

    let api = FakeUpload::new(
        crate::drive::FakeDrive::new_shared_tree(),
        UploadScenario::InstantMissWhole,
    );
    let account = "synthetic-a".to_string();
    let bytes = b"same".to_vec();
    // A GCID-shaped hash; the fake completes a whole upload without recomputing
    // it (source-change is a stat-fingerprint concern, not this value).
    let hash = "0123456789abcdef0123456789abcdef01234567";
    let target = UploadTarget {
        folder: None,
        folder_group: "batch".into(),
        relative_dir: "Album/2026".into(),
        name: "same.txt".into(),
    };
    let first = OperationId("upload-one".into());
    let receipt = api
        .upload_whole(
            &account,
            &UploadWrite {
                operation: &first,
                target: &target,
                size: 4,
                hash,
            },
            bytes.clone(),
        )
        .await
        .unwrap();
    assert_eq!(receipt.final_name, "same.txt");

    let second = OperationId("upload-two".into());
    let receipt = api
        .upload_whole(
            &account,
            &UploadWrite {
                operation: &second,
                target: &target,
                size: 4,
                hash,
            },
            bytes,
        )
        .await
        .unwrap();
    assert_eq!(receipt.final_name, "same(1).txt");

    let tree = api.tree.lock().unwrap();
    let nodes = tree.get(&account).unwrap();
    let album = nodes
        .values()
        .find(|node| node.entry.name == "Album")
        .unwrap();
    let year = nodes
        .values()
        .find(|node| {
            node.parent.as_deref() == Some(album.entry.id.0.as_str()) && node.entry.name == "2026"
        })
        .unwrap();
    assert_eq!(
        nodes
            .values()
            .filter(|node| node.entry.name == "Album")
            .count(),
        1
    );
    assert_eq!(
        nodes
            .values()
            .filter(|node| {
                node.parent.as_deref() == Some(year.entry.id.0.as_str())
                    && node.entry.kind == EntryKind::File
            })
            .count(),
        2
    );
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
            .any(|item| item.entry.id.0 == "travel-folder-sub")
    );
    // TRF-D05: a listing row mirrors the fixture download identity verbatim and
    // a folder row never carries one.
    let listed = |id: &str| {
        first
            .items
            .iter()
            .chain(&second.items)
            .find(|item| item.entry.id.0 == id)
            .expect("listed child")
    };
    assert_eq!(
        listed("travel-img-1").identity.as_deref(),
        Some("synthetic-object:travel-img-1:v1")
    );
    assert_eq!(
        listed("travel-img-1").entry.size_bytes,
        Some(262_144),
        "the listing row keeps the fixture byte count"
    );
    assert_eq!(listed("travel-folder-sub").identity, None);
    let partial_api = FakeTransfer::new(TransferScenario::FolderPartial, TestClock::new());
    assert_eq!(
        partial_api
            .list_folder_children(&account, &folder, None)
            .await
            .unwrap()
            .items
            .iter()
            .find(|item| item.entry.id.0 == PARTIAL_FAIL_CHILD)
            .expect("partial child is listed")
            .identity,
        None,
        "TRF-D05: the partial-failure child lists without an identity, so enqueue \
         still resolves it and the folder still fails at enqueue time"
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

#[tokio::test]
async fn range_unsupported_returns_full_200_and_segment_fail_once_recovers() {
    let account = "synthetic-a".to_string();
    let entry = EntryId("fixture-video-1".into());

    let unsupported = FakeTransfer::new(TransferScenario::RangeUnsupported, TestClock::new());
    let source = unsupported.resolve_source(&account, &entry).await.unwrap();
    let total = source.size_bytes.unwrap();
    let mut stream = unsupported
        .open_stream(&account, source.token.as_ref().unwrap(), 4096, 1024)
        .await
        .unwrap();
    assert_eq!(stream.start, 0);
    assert_eq!(stream.end, total);
    let bytes = drain(&mut stream, 65_536).await.unwrap();
    assert_eq!(bytes.len() as u64, total);

    let seg_fail = FakeTransfer::new(TransferScenario::SegmentFailOnce, TestClock::new());
    let source2 = seg_fail.resolve_source(&account, &entry).await.unwrap();
    let tok = source2.token.as_ref().unwrap();
    assert_eq!(
        seg_fail.open_stream(&account, tok, 4096, 1024).await.err(),
        Some(DomainError::NetworkFailed)
    );
    let mut retried = seg_fail
        .open_stream(&account, tok, 4096, 1024)
        .await
        .unwrap();
    assert_eq!(retried.start, 4096);
    assert_eq!(retried.end, 5120);
    assert_eq!(
        drain(&mut retried, 1024).await.unwrap(),
        pattern(4096, 1024)
    );
}

impl FakeTransfer {
    fn default_with_clock() -> Self {
        Self::new(TransferScenario::Normal, TestClock::new())
    }
}

#[test]
fn synthetic_transfer_fixtures_parse_every_row() {
    assert_eq!(
        downloads().count(),
        DOWNLOADS.lines().count(),
        "every download row must parse"
    );
    assert_eq!(
        tree().count(),
        TREE.lines().count(),
        "every drive row must parse as a transfer tree record"
    );
}
