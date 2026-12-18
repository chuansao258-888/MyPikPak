#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "upload_common/mod.rs"]
mod upload_common;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_core::transfers::{
    ControlAction, TransferEvent, TransferUpdate,
    ports::{ResolvedUpload, SourceGrants, TransferFuture, UploadPlan},
    state::PROGRESS_TICK_MS,
};
use mypikpak_domain::{
    error::DomainError,
    transfers::{
        PrivatePath, SourceFingerprint, SourceGrantId, TransferState, UploadCandidate,
        UploadCandidateKind,
    },
};
use tokio::sync::Notify;
use upload_common::{UploadFixture, id, wait_state};

struct GatedHashSources {
    size: u64,
    chunk_size: u64,
    pause_after_first: bool,
    entered: Arc<Notify>,
    release: Arc<Notify>,
    cancelled_seen: Arc<AtomicBool>,
    clock: Arc<upload_common::TestClock>,
}

impl SourceGrants for GatedHashSources {
    fn resolve(
        &self,
        _session: &str,
        grant: &SourceGrantId,
    ) -> Result<(UploadCandidate, Vec<ResolvedUpload>, u32), DomainError> {
        let fp = SourceFingerprint {
            size_bytes: self.size,
            modified_at_unix_ms: 1,
            identity: Some("id-1".into()),
            content_hash: None,
        };
        Ok((
            UploadCandidate {
                source_grant_id: grant.clone(),
                kind: UploadCandidateKind::File,
                display_name: "big-upload.bin".into(),
                relative_dir: String::new(),
                file_count: 1,
                total_bytes: self.size,
            },
            vec![ResolvedUpload {
                path: PrivatePath("big-upload.bin".into()),
                fingerprint: fp,
                name: "big-upload.bin".into(),
                relative_dir: String::new(),
            }],
            0,
        ))
    }

    fn consume(&self, _session: &str, _grants: &[SourceGrantId]) {}

    fn fingerprint<'a>(&'a self, _path: &'a PrivatePath) -> TransferFuture<'a, SourceFingerprint> {
        let size = self.size;
        Box::pin(async move {
            Ok(SourceFingerprint {
                size_bytes: size,
                modified_at_unix_ms: 1,
                identity: Some("id-1".into()),
                content_hash: None,
            })
        })
    }

    fn hash<'a>(&'a self, _path: &'a PrivatePath) -> TransferFuture<'a, String> {
        Box::pin(async { Ok("synthetic-hash".into()) })
    }

    fn hash_with_control<'a>(
        &'a self,
        _path: &'a PrivatePath,
        cancel: Arc<AtomicBool>,
        on_progress: Arc<dyn Fn(u64) + Send + Sync>,
    ) -> TransferFuture<'a, String> {
        let size = self.size;
        let chunk_size = self.chunk_size;
        let pause_after_first = self.pause_after_first;
        let entered = Arc::clone(&self.entered);
        let release = Arc::clone(&self.release);
        let cancelled_seen = Arc::clone(&self.cancelled_seen);
        let clock = Arc::clone(&self.clock);
        Box::pin(async move {
            let mut hashed = 0_u64;
            while hashed < size {
                if cancel.load(Ordering::Acquire) {
                    cancelled_seen.store(true, Ordering::Release);
                    return Err(DomainError::Cancelled);
                }
                let step = chunk_size.min(size - hashed);
                hashed += step;
                clock.advance(PROGRESS_TICK_MS);
                on_progress(hashed);
                if pause_after_first && hashed == step {
                    entered.notify_one();
                    release.notified().await;
                }
            }
            Ok("synthetic-hash".into())
        })
    }

    fn read<'a>(
        &'a self,
        _path: &'a PrivatePath,
        _offset: u64,
        len: usize,
    ) -> TransferFuture<'a, Vec<u8>> {
        Box::pin(async move { Ok(vec![0x11_u8; len]) })
    }
}

#[tokio::test]
async fn cancel_mid_hash_stops_immediately_with_no_leftovers() {
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let cancelled_seen = Arc::new(AtomicBool::new(false));
    let clock = upload_common::TestClock::auto();
    let sources = Arc::new(GatedHashSources {
        size: 512 * 1024,
        chunk_size: 64 * 1024,
        pause_after_first: true,
        entered: Arc::clone(&entered),
        release: Arc::clone(&release),
        cancelled_seen: Arc::clone(&cancelled_seen),
        clock: Arc::clone(&clock),
    });
    let fixture = UploadFixture::with_sources(UploadPlan::InstantHit, sources, clock).await;
    let mut stream = fixture.subscribe().await;
    let task = id(&fixture.admit("req-cancel-hash", &["g1"]).await.unwrap());

    entered.notified().await;
    assert_eq!(fixture.control(&task, ControlAction::Cancel).await, 0);
    release.notify_one();

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            match stream.recv().await.unwrap() {
                TransferEvent::Delta {
                    update: TransferUpdate::Removed(removed_id),
                    ..
                } if removed_id == task => break,
                _ => {}
            }
        }
    })
    .await
    .expect("task should be removed promptly after mid-hash cancel");
    assert_eq!(fixture.provider.probes.load(Ordering::Relaxed), 0);
    assert!(
        fixture
            .service
            .snapshot(&fixture.sid)
            .await
            .unwrap()
            .tasks
            .is_empty()
    );
}

#[tokio::test]
async fn hashing_progress_projects_monotonically_to_task_row() {
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let cancelled_seen = Arc::new(AtomicBool::new(false));
    let clock = upload_common::TestClock::auto();
    let sources = Arc::new(GatedHashSources {
        size: 256 * 1024,
        chunk_size: 64 * 1024,
        pause_after_first: false,
        entered,
        release,
        cancelled_seen,
        clock: Arc::clone(&clock),
    });
    let fixture = UploadFixture::with_sources(UploadPlan::InstantHit, sources, clock).await;
    let mut stream = fixture.subscribe().await;
    let task = id(&fixture.admit("req-mono-hash", &["g1"]).await.unwrap());

    let mut seen_bytes = Vec::new();
    let mut final_state = None;
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while let Some(event) = stream.recv().await {
            if let TransferEvent::Delta {
                update: TransferUpdate::Task(view),
                ..
            } = event
                && view.transfer_id == task
            {
                seen_bytes.push(view.transferred_bytes);
                if matches!(
                    view.state,
                    TransferState::Completed | TransferState::Failed | TransferState::Removed
                ) {
                    final_state = Some((view.state, view.error_code));
                    break;
                }
            }
        }
    })
    .await
    .expect("upload should reach terminal state");
    assert_eq!(final_state, Some((TransferState::Completed, None)));
    assert!(
        seen_bytes.len() >= 3,
        "expected multiple progress updates, got {seen_bytes:?}"
    );
    for pair in seen_bytes.windows(2) {
        assert!(
            pair[0] <= pair[1],
            "progress must be monotonic: {seen_bytes:?}"
        );
    }
    assert_eq!(*seen_bytes.last().unwrap(), 256 * 1024);
    let _ = wait_state;
}
