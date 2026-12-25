#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod upload_common;

use std::sync::{Arc, atomic::Ordering::Relaxed};

use mypikpak_core::transfers::{
    ControlAction, drain_upload_admission_diag,
    ports::{ResolvedUpload, SourceGrants, TransferFuture, UploadPlan},
    upload_counters_snapshot,
};
use mypikpak_domain::{
    error::DomainError,
    transfers::{
        PrivatePath, SourceFingerprint, SourceGrantId, TransferState, UploadCandidate,
        UploadCandidateKind,
    },
};
use upload_common::{TestClock, UploadFixture, id, wait_state};

async fn global_lock() -> tokio::sync::MutexGuard<'static, ()> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    LOCK.lock().await
}

struct TimedSource {
    scan_ms: u64,
}

impl SourceGrants for TimedSource {
    fn resolve(
        &self,
        _session: &str,
        grant: &SourceGrantId,
    ) -> Result<(UploadCandidate, Vec<ResolvedUpload>, u32), DomainError> {
        let is_dir = grant.0 == "dir-grant";
        let files = if is_dir {
            vec![
                ResolvedUpload {
                    path: PrivatePath("C:\\Users\\secret\\photos\\album\\a.jpg".into()),
                    fingerprint: SourceFingerprint {
                        size_bytes: 1_000,
                        modified_at_unix_ms: 1,
                        identity: Some("id-a".into()),
                        content_hash: None,
                    },
                    name: "a.jpg".into(),
                    relative_dir: "album".into(),
                },
                ResolvedUpload {
                    path: PrivatePath("C:\\Users\\secret\\photos\\album\\sub\\b.jpg".into()),
                    fingerprint: SourceFingerprint {
                        size_bytes: 2_500,
                        modified_at_unix_ms: 1,
                        identity: Some("id-b".into()),
                        content_hash: None,
                    },
                    name: "b.jpg".into(),
                    relative_dir: "album/sub".into(),
                },
            ]
        } else {
            vec![ResolvedUpload {
                path: PrivatePath("C:\\Users\\secret\\single.jpg".into()),
                fingerprint: SourceFingerprint {
                    size_bytes: 500,
                    modified_at_unix_ms: 1,
                    identity: Some("id-c".into()),
                    content_hash: None,
                },
                name: "single.jpg".into(),
                relative_dir: String::new(),
            }]
        };
        let total_bytes: u64 = files.iter().map(|f| f.fingerprint.size_bytes).sum();
        Ok((
            UploadCandidate {
                source_grant_id: grant.clone(),
                kind: if is_dir {
                    UploadCandidateKind::Directory
                } else {
                    UploadCandidateKind::File
                },
                display_name: if is_dir {
                    "album".into()
                } else {
                    "single.jpg".into()
                },
                relative_dir: String::new(),
                file_count: files.len() as u32,
                total_bytes,
            },
            files,
            if is_dir { 1 } else { 0 },
        ))
    }

    fn scan_ms(&self, _session: &str, _grants: &[SourceGrantId]) -> u64 {
        self.scan_ms
    }

    fn consume(&self, _session: &str, _grants: &[SourceGrantId]) {}

    fn fingerprint<'a>(&'a self, _: &'a PrivatePath) -> TransferFuture<'a, SourceFingerprint> {
        Box::pin(async {
            Ok(SourceFingerprint {
                size_bytes: 1_000,
                modified_at_unix_ms: 1,
                identity: Some("id-a".into()),
                content_hash: None,
            })
        })
    }

    fn hash<'a>(&'a self, _: &'a PrivatePath) -> TransferFuture<'a, String> {
        Box::pin(async { Ok("synthetic-hash".into()) })
    }

    fn read<'a>(
        &'a self,
        _: &'a PrivatePath,
        _offset: u64,
        len: usize,
    ) -> TransferFuture<'a, Vec<u8>> {
        Box::pin(async move { Ok(vec![0_u8; len]) })
    }
}

#[tokio::test]
async fn lup_b01_upload_counters_exclude_downloads() {
    let _serial = global_lock().await;
    let fixture = UploadFixture::new(UploadPlan::InstantHit).await;
    let mut events = fixture.subscribe().await;
    let before = upload_counters_snapshot();

    // Downloads must never affect upload counters.
    let dl_id = fixture.download("lup-dl-only").await.unwrap();
    wait_state(&mut events, &dl_id, TransferState::Completed).await;
    let after_dl = upload_counters_snapshot();
    assert_eq!(after_dl.done, before.done);
    assert_eq!(after_dl.failed, before.failed);
    assert_eq!(after_dl.bytes, before.bytes);
    assert_eq!(after_dl.queued, 0);
    assert_eq!(after_dl.active, 0);

    // An upload updates done and bytes, then returns queued/active to 0.
    let admitted = fixture.admit("lup-up-1", &["one"]).await.unwrap();
    let up_id = id(&admitted);
    wait_state(&mut events, &up_id, TransferState::Completed).await;
    let after_up = upload_counters_snapshot();
    assert_eq!(after_up.done, before.done + 1);
    assert_eq!(after_up.bytes, before.bytes + 6);
    assert_eq!(after_up.queued, 0);
    assert_eq!(after_up.active, 0);
}

#[tokio::test]
async fn lup_b05_admission_records_folders_files_bytes_and_stage_ms() {
    let _serial = global_lock().await;
    let _ = drain_upload_admission_diag();
    let clock = TestClock::auto();
    let source: Arc<dyn SourceGrants> = Arc::new(TimedSource { scan_ms: 42 });
    let fixture = UploadFixture::with_sources(UploadPlan::InstantHit, source, clock).await;

    let admitted = fixture
        .admit("lup-b05-req", &["dir-grant", "file-grant"])
        .await
        .unwrap();
    assert_eq!(admitted.expanded_file_count, 3);

    let lines = drain_upload_admission_diag();
    assert_eq!(lines.len(), 1, "one line per admission: {lines:?}");
    let line = &lines[0];
    // 2 non-empty folder prefixes ("album", "album/sub") + 1 empty subfolder = 3 folders.
    assert!(line.contains("folders=3"), "{line}");
    assert!(line.contains("files=3"), "{line}");
    assert!(line.contains("bytes=4000"), "{line}");
    assert!(line.contains("scan_ms=42"), "{line}");
    assert!(line.contains("db_ms="), "{line}");
    assert!(line.contains("engine_ms="), "{line}");
    // Never logs names, paths, ids or accounts.
    for forbidden in [
        "album",
        "a.jpg",
        "single.jpg",
        "secret",
        "lup-b05-req",
        "dir-grant",
    ] {
        assert!(!line.contains(forbidden), "leaked {forbidden}: {line}");
    }

    // Replaying the same request_id must not emit a duplicate admission line.
    let replayed = fixture
        .admit("lup-b05-req", &["dir-grant", "file-grant"])
        .await
        .unwrap();
    assert_eq!(replayed, admitted);
    assert!(
        drain_upload_admission_diag().is_empty(),
        "replayed admission must not emit a second line"
    );
}

#[tokio::test]
async fn lup_b01_user_retry_counts_as_upload_retry() {
    let _serial = global_lock().await;

    // 1. User retry on an ambiguous failure goes through requeue.rs::requeue_failed_row.
    let fixture = UploadFixture::new(UploadPlan::Whole).await;
    let mut events = fixture.subscribe().await;
    fixture.provider.lost.store(true, Relaxed);
    fixture.provider.report_unknown.store(true, Relaxed);
    let admitted = fixture
        .admit("lup-user-retry-ambig", &["one"])
        .await
        .unwrap();
    let up_id = id(&admitted);
    let failed = wait_state(&mut events, &up_id, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("outcome_unknown"));

    let before_ambig = upload_counters_snapshot().retries;
    fixture.provider.lost.store(false, Relaxed);
    assert_eq!(fixture.control(&up_id, ControlAction::Retry).await, 0);
    wait_state(&mut events, &up_id, TransferState::Completed).await;
    assert_eq!(
        upload_counters_snapshot().retries,
        before_ambig + 1,
        "user retry through requeue_failed_row must count as a retry"
    );

    // 2. User retry on a directly retryable failure goes through engine.rs::control_upload.
    let fixture = UploadFixture::new(UploadPlan::Parts { part_bytes: 3 }).await;
    let mut events = fixture.subscribe().await;
    *fixture.provider.reject_part.lock().unwrap() = Some(DomainError::CheckpointRejected);
    let admitted = fixture
        .admit("lup-user-retry-direct", &["one"])
        .await
        .unwrap();
    let up_id = id(&admitted);
    let failed = wait_state(&mut events, &up_id, TransferState::Failed).await;
    assert_eq!(failed.error_code.as_deref(), Some("checkpoint_rejected"));

    let before_direct = upload_counters_snapshot().retries;
    assert_eq!(fixture.control(&up_id, ControlAction::Retry).await, 0);
    wait_state(&mut events, &up_id, TransferState::Completed).await;
    assert_eq!(
        upload_counters_snapshot().retries,
        before_direct + 1,
        "user retry through control_upload must count as a retry"
    );
}
