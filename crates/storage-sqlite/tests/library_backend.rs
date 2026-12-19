#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod library_support;
#[path = "../../core/tests/session_common/mod.rs"]
#[allow(dead_code, unused_imports)]
mod session_common;
use library_support::*;
use mypikpak_core::library::{LibraryService, LibraryStore, ScrapeStage, cover::cid};
use mypikpak_domain::{error::DomainError, library::*};
use std::sync::{Arc, atomic::Ordering::SeqCst};

#[tokio::test]
async fn lib_b08_preview_never_writes_cloud() {
    let h = Harness::new().await;
    let (job, result) = h.preview().await;
    assert!(matches!(result, ScrapeOutcome::Matched(_)));
    assert!(h.cloud().calls.is_empty());
    assert!(h.ops().is_empty());
    h.service.cancel(&h.sid, &job);
    assert!(h.commit(&job, false).await.is_err());
}
#[tokio::test]
async fn lib_b08_ambiguous_requires_choice() {
    let h = Harness::new().await;
    h.source.ambiguous.store(true, SeqCst);
    let (job, outcome) = h.preview().await;
    assert!(matches!(outcome, ScrapeOutcome::Ambiguous(_)));
    assert!(h.commit(&job, false).await.is_err());
    h.service.choose(&h.sid, &job, "w", "two").unwrap();
    h.commit(&job, false).await.unwrap();
    assert_eq!(h.metadata().title, "two");
}
#[tokio::test]
async fn lib_b08_cancel_stops_queue() {
    let h = Harness::new().await;
    h.source.block.store(true, SeqCst);
    let (job, mut rx) = h.start();
    h.started().await;
    h.service.cancel(&h.sid, &job);
    h.source.resume.notify_one();
    assert!(bounded(rx.recv()).await.is_none());
    assert_eq!(h.source.calls.load(SeqCst), 1);
}
#[tokio::test]
async fn lib_b08_session_switch_drops_job_and_events() {
    let h = Harness::new().await;
    h.source.block.store(true, SeqCst);
    let (job, mut rx) = h.start();
    h.started().await;
    h.logout().await;
    assert!(bounded(rx.recv()).await.is_none());
    assert!(h.commit(&job, false).await.is_err());
    assert_eq!(h.source.calls.load(SeqCst), 1);
}
#[tokio::test]
async fn lib_b08_one_job_per_session() {
    let h = Harness::new().await;
    let (job, _) = h.preview().await;
    let tx = tokio::sync::mpsc::unbounded_channel().0;
    assert_eq!(
        h.service
            .preview(&h.sid, vec!["w".into()], h.ports.queue.clone(), tx),
        Err(DomainError::RequestConflict)
    );
    h.service.cancel(&h.sid, &job);
    h.preview().await;
}
#[tokio::test]
async fn lib_b09_steps_persist_and_resume_after_restart() {
    let h = Harness::new().await;
    h.cloud().rename_fail = true;
    let op = h.fail().await;
    assert_eq!(op.step, WriteOpStep::Rename);
    let reopened = Arc::new(mypikpak_storage_sqlite::SqliteTransferStore::open(&h.path()).unwrap());
    let service = LibraryService::new(h.session.clone(), reopened.clone());
    service
        .write_retry(&h.sid, &op.op_id, &h.ports)
        .await
        .unwrap();
    assert!(service.write_ops_list(&h.sid).unwrap().is_empty());
    assert_eq!(reopened.work_metadata("a", "w").unwrap().title, "one");
    assert_eq!(h.cloud().requests.len(), 1);
}
#[tokio::test]
async fn lib_b09_retry_new_grant_no_conflict_no_duplicate() {
    let h = Harness::new().await;
    h.cloud().quota = true;
    let op = h.fail().await;
    h.retry(&op).await;
    let cloud = h.cloud();
    assert_eq!(cloud.grants.len(), 2);
    assert_ne!(cloud.requests[0], cloud.requests[1]);
    assert_eq!(cloud.count("movie.nfo"), 1);
    assert!(cloud.requests.iter().all(|r| r.is_ascii() && r.len() <= 64));
}
#[tokio::test]
async fn lib_b09_temp_name_independent_of_same_name_policy() {
    let h = Harness::new().await;
    h.cloud().lost = true;
    let op = h.fail().await;
    assert_eq!(h.cloud().grants[0], ".movie.nfo.mpk-aaaaaaaaaaaa.tmp");
    h.retry(&op).await;
    assert_eq!(h.cloud().requests.len(), 1);
    assert_eq!(h.cloud().count("movie.nfo"), 1);
}
#[tokio::test]
async fn lib_b09_replace_moves_old_to_trash_never_delete() {
    let h = Harness::new().await;
    h.cloud().add("w", "old", "movie.nfo", false);
    h.write(false).await;
    assert_eq!(
        h.cloud().calls,
        ["enqueue", "trash old", "rename movie.nfo"]
    );
}
#[tokio::test]
async fn lib_b09_cover_kept_unless_opted() {
    let h = Harness::new().await;
    h.source.cover.store(true, SeqCst);
    h.cloud().add("w", "old", "fanart.jpg", false);
    h.write(false).await;
    assert!(!h.cloud().calls.contains(&"trash old".into()));
    h.write(true).await;
    assert!(h.cloud().calls.contains(&"trash old".into()));
    assert_eq!(h.cloud().count("fanart.jpg"), 1);
}
#[tokio::test]
async fn lib_b09_loose_video_reuses_existing_code_folder() {
    let h = Harness::new().await;
    h.loose();
    h.cloud().add("w", "target", "ABC-123", true);
    h.write(false).await;
    assert!(h.cloud().calls.contains(&"move target".into()));
    assert!(!h.cloud().calls.iter().any(|s| s.starts_with("create")));
    assert_eq!(h.store.work_metadata("a", "target").unwrap().title, "one");
}
#[tokio::test]
async fn lib_b09_move_ok_upload_fail_then_retry() {
    let h = Harness::new().await;
    h.loose();
    h.cloud().quota = true;
    let op = h.fail().await;
    assert_eq!(op.step, WriteOpStep::Upload);
    h.retry(&op).await;
    assert_eq!(
        h.cloud()
            .calls
            .iter()
            .filter(|s| s.starts_with("move"))
            .count(),
        1
    );
}
#[tokio::test]
async fn lib_b09_failure_keeps_local_state() {
    let h = Harness::new().await;
    h.cloud().rename_fail = true;
    let before = h.metadata();
    h.fail().await;
    assert!(before == h.metadata());
}
#[tokio::test]
async fn lib_b09_quota_error_surfaces_and_retries() {
    let h = Harness::new().await;
    h.cloud().quota = true;
    let op = h.fail().await;
    assert_eq!(op.error_code.as_deref(), Some("quota_exceeded"));
    h.retry(&op).await;
    assert!(h.ops().is_empty());
}
#[tokio::test]
async fn lib_b09_session_switch_mid_write_no_commit() {
    let h = Harness::new().await;
    h.cloud().logout = Some(h.session.clone());
    let (job, _) = h.preview().await;
    assert!(h.commit(&job, false).await.is_err());
    assert!(h.metadata().title.is_empty());
    assert_eq!(h.store.list_incomplete("a").unwrap().len(), 1);
}
#[tokio::test]
async fn lib_b11_avatar_uploaded_once_and_reused() {
    let h = Harness::new().await;
    h.source.avatar.store(true, SeqCst);
    h.cloud().add("r", "dir", ".actors", true);
    h.cloud().add("dir", "existing", "B.jpg", false);
    h.write(false).await;
    h.write(false).await;
    assert_eq!(
        h.cloud()
            .grants
            .iter()
            .filter(|s| s.contains(".jpg"))
            .count(),
        1
    );
    assert_eq!(
        h.store.find_actor_avatar("a", "B").unwrap().as_deref(),
        Some("existing")
    );
    assert!(h.store.find_actor_avatar("a", "A").unwrap().is_some());
}
#[tokio::test]
async fn lib_b19_non_dmm_title_writes_no_cover() {
    let h = Harness::new().await;
    h.write(true).await;
    assert_eq!(h.cloud().count("fanart.jpg"), 0);
    assert_eq!(h.cloud().requests.len(), 1);
}
#[tokio::test]
async fn lib_b19_learned_label_prefix_reused() {
    let h = Harness::new().await;
    h.store.put_dmm_prefix("START", "1", 1).unwrap();
    let learned = h.store.get_dmm_prefix("start").unwrap();
    assert_eq!(cid::candidates("START-100", learned.as_deref())[0].0, "1");
}
#[tokio::test]
async fn lib_b12_dmm_primary_javdb_fallback_only() {
    let h = Harness::new().await;
    h.source.cover.store(true, SeqCst);
    h.preview().await;
    assert_eq!(h.fallback.calls.load(SeqCst), 0);
    h.source.miss.store(true, SeqCst);
    let q = &h.ports.queue;
    let hits = q.sources.lookup(q.http.as_ref(), "ABC-123").await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(h.fallback.calls.load(SeqCst), 1);
}

#[tokio::test]
async fn lib_b09_discard_trashes_only_verified_temporary_uploads() {
    let h = Harness::new().await;
    h.cloud().rename_fail = true;
    let op = h.fail().await;
    h.cloud().add("w", "other", "movie.nfo", false);
    assert!(
        h.store
            .library_staging_hashes()
            .unwrap()
            .contains(&op.payload.files[0].sha1)
    );
    h.service
        .write_discard(&h.sid, &op.op_id, h.ports.cloud.as_ref())
        .await
        .unwrap();
    assert!(h.ops().is_empty());
    assert!(h.store.library_staging_hashes().unwrap().is_empty());
    assert_eq!(h.cloud().count("movie.nfo"), 1);
    assert_eq!(h.cloud().calls, ["enqueue", "trash 1"]);
}

#[tokio::test]
async fn fb20_stale_staging_entry_removed_inflight_one_kept() {
    let h = Harness::new().await;
    h.cloud()
        .add("w", "stale", ".stale.nfo.mpk-bbbbbbbbbbbb.tmp", false);
    h.cloud().rename_fail = true;
    let op = h.fail().await;
    {
        let cloud = h.cloud();
        assert_eq!(
            cloud.count(".stale.nfo.mpk-bbbbbbbbbbbb.tmp"),
            0,
            "a stale staging entry not owned by an incomplete write is trashed"
        );
        assert_eq!(
            cloud.count(".movie.nfo.mpk-aaaaaaaaaaaa.tmp"),
            1,
            "the in-flight write's temporary upload stays for resume"
        );
    }
    h.retry(&op).await;
    assert_eq!(h.cloud().count("movie.nfo"), 1);
}

#[tokio::test]
async fn fb05_preview_reports_metadata_then_cover_stage() {
    let h = Harness::new().await;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (stage_tx, mut stage_rx) = tokio::sync::mpsc::unbounded_channel();
    let job = h
        .service
        .preview_with_stage(
            &h.sid,
            vec!["w".into()],
            h.ports.queue.clone(),
            tx,
            stage_tx,
        )
        .unwrap();
    let event = bounded(rx.recv()).await.unwrap();
    assert_eq!(event.job_id, job);
    let mut stages = vec![];
    while let Ok(stage) = stage_rx.try_recv() {
        if stage.folder_id == "w" {
            stages.push(stage.stage);
        }
    }
    assert_eq!(stages, vec![ScrapeStage::Metadata, ScrapeStage::Cover]);
    h.service.cancel(&h.sid, &job);
}
