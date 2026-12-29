#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[allow(dead_code)]
mod library_support;
#[path = "../../core/tests/session_common/mod.rs"]
#[allow(dead_code, unused_imports)]
mod session_common;
use library_support::*;
use mypikpak_core::library::{
    LibraryService, LibraryStore, ScrapePlacement, ScrapeStage, cover::cid,
};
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
async fn library_preview_retries_only_failed_rows_and_commits_both_matches() {
    let h = Harness::new().await;
    h.source.miss_second.store(true, SeqCst);
    h.fallback.miss_second.store(true, SeqCst);
    h.source.ambiguous.store(true, SeqCst);
    let (job, mut rx) = h.start();
    let first = bounded(rx.recv()).await.unwrap();
    assert_eq!(first.folder_id, "w");
    assert!(matches!(first.outcome, ScrapeOutcome::Ambiguous(_)));
    h.service.choose(&h.sid, &job, "w", "two").unwrap();
    let second = bounded(rx.recv()).await.unwrap();
    assert_eq!(second.folder_id, "z");
    assert!(matches!(second.outcome, ScrapeOutcome::NotFound));
    assert_eq!(
        h.service
            .retry_preview(&h.sid, &job, vec!["z".into(), "w".into()]),
        Err(DomainError::InvalidInput)
    );
    assert_eq!(
        h.service
            .retry_preview(&h.sid, &job, vec!["unknown".into()]),
        Err(DomainError::InvalidInput)
    );
    h.source.miss_second.store(false, SeqCst);
    h.fallback.miss_second.store(false, SeqCst);
    h.source.ambiguous.store(false, SeqCst);
    h.service
        .retry_preview(&h.sid, &job, vec!["z".into()])
        .unwrap();
    let retried = bounded(rx.recv()).await.unwrap();
    assert_eq!(retried.job_id, job);
    assert_eq!(retried.folder_id, "z");
    assert!(matches!(retried.outcome, ScrapeOutcome::Matched(_)));
    assert_eq!(h.source.calls.load(SeqCst), 3);
    let ops = bounded(h.service.commit(
        &h.sid,
        &job,
        &["w".into(), "z".into()],
        false,
        false,
        &h.ports,
    ))
    .await
    .unwrap();
    assert_eq!(ops.len(), 2);
    assert_eq!(h.metadata().title, "two");
    assert_eq!(h.store.work_metadata("a", "z").unwrap().title, "one");
    assert_eq!(
        h.service.retry_preview(&h.sid, &job, vec!["z".into()]),
        Err(DomainError::OperationNotFound)
    );
    let (cancelled, _) = h.preview().await;
    h.service.cancel(&h.sid, &cancelled);
    assert_eq!(
        h.service
            .retry_preview(&h.sid, &cancelled, vec!["z".into()]),
        Err(DomainError::OperationNotFound)
    );
}

/// LC-60: the row names the site that turned the lookup down, and only then.
#[tokio::test]
async fn lc60_a_refused_lookup_names_its_source() {
    let h = Harness::new().await;
    h.source.miss_second.store(true, SeqCst);
    h.fallback.refuses.store(true, SeqCst);
    let (_, mut rx) = h.start();
    let matched = bounded(rx.recv()).await.unwrap();
    assert!(matches!(matched.outcome, ScrapeOutcome::Matched(_)));
    assert_eq!(matched.refused_by, None);
    let refused = bounded(rx.recv()).await.unwrap();
    assert!(
        matches!(&refused.outcome, ScrapeOutcome::Failed(code) if code == "scrape_source_unavailable")
    );
    assert_eq!(refused.refused_by, Some(ScrapeSourceKind::JavDb));
}

/// LC-63: the preview lists a cover as an addition only while the folder has none.
#[tokio::test]
async fn lc63_a_preview_adds_a_cover_only_to_a_folder_without_one() {
    let h = Harness::new().await;
    h.source.cover.store(true, SeqCst);
    let cover = |outcome| match outcome {
        ScrapeOutcome::Matched(hit) => hit.diff.additions.fanart,
        _ => panic!("the work matches"),
    };
    let (job, outcome) = h.preview().await;
    assert!(!cover(outcome).is_empty());
    h.service.cancel(&h.sid, &job);
    h.sql("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,modified_at) VALUES('a',1,'c','w','Fanart.jpg','fanart.jpg','file','image',100,1);");
    let (_, outcome) = h.preview().await;
    assert!(cover(outcome).is_empty());
}

/// LC-80: the cover that the wall shows counts, whatever its name is.
#[tokio::test]
async fn lc80_a_preview_adds_no_cover_beside_one_of_any_name() {
    let choose_s2 = "INSERT INTO local_work_covers VALUES('a','w','p1',1);";
    for (pictures, sql, cover) in [
        (vec!["s1.jpg", "Some Film.jpg"], "", "Some Film.jpg"),
        (vec!["s1.jpg", "poster.png"], "", "poster.png"),
        (vec!["s1.jpg"], "", "s1.jpg"),
        (vec!["s1.jpg", "s2.jpg"], choose_s2, "s2.jpg"),
        (vec!["s1.jpg", "s2.jpg"], "", ""),
    ] {
        let h = Harness::new().await;
        h.source.cover.store(true, SeqCst);
        h.sql("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category) VALUES('a',1,'w','r','Some Film','some film','folder','folder');");
        for (i, name) in pictures.iter().enumerate() {
            h.sql(&format!("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category) VALUES('a',1,'p{i}','w','{name}','{name}','file','image');"));
        }
        h.sql(sql);
        assert_eq!(h.metadata().fanart, cover, "{pictures:?}");
        let (_, outcome) = h.preview().await;
        let ScrapeOutcome::Matched(hit) = outcome else {
            panic!("the work matches");
        };
        let adds = !hit.diff.additions.fanart.is_empty();
        assert_eq!(adds, cover.is_empty(), "{pictures:?}");
    }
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
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lib_b33_stop_answers_while_a_look_up_is_open() {
    let h = Harness::new().await;
    h.source.block.store(true, SeqCst);
    let (job, mut rx) = h.start();
    h.started().await;
    h.service.cancel(&h.sid, &job);
    bounded(async {
        while h.source.lookups_dropped.load(SeqCst) == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await;
    assert!(bounded(rx.recv()).await.is_none());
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
            .preview(&h.sid, vec!["w".into()], h.ports.queue.clone(), tx)
            .unwrap(),
        job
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
async fn library_retry_resumes_replace_with_both_uploaded_entry_ids() {
    let h = Harness::new().await;
    h.source.cover.store(true, SeqCst);
    h.cloud().rename_fail = true;
    let op = h.fail().await;
    assert_eq!(op.step, WriteOpStep::Rename);
    assert_eq!(op.payload.files.len(), 2);
    assert!(op.payload.files.iter().all(|file| file.entry_id.is_some()));
    h.sql("UPDATE library_write_ops SET step='replace'");
    let op = h.ops().remove(0);
    assert_eq!(op.step, WriteOpStep::Replace);
    h.retry(&op).await;
    assert!(h.ops().is_empty());
    assert_eq!(h.metadata().title, "one");
    let cloud = h.cloud();
    assert_eq!(cloud.requests.len(), 2);
    assert_eq!(cloud.count("movie.nfo"), 1);
    assert_eq!(cloud.count("fanart.jpg"), 1);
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
async fn lc45_javdb_clean_cover_network_failure_fails_step_and_retry_fetches_again() {
    let h = Harness::new().await;
    h.source.javdb_clean.store(true, SeqCst);
    *h.source.image_error.lock().unwrap() = Some(DomainError::NetworkFailed);
    let (job, _) = h.preview().await;
    assert_eq!(h.commit(&job, false).await, Err(DomainError::NetworkFailed));
    let ops = h.ops();
    assert_eq!(ops.len(), 1);
    assert!(
        !ops[0].payload.prepared,
        "a failed cover fetch must leave the op unprepared so retry fetches the cover again"
    );
    assert_eq!(ops[0].error_code.as_deref(), Some("network_failed"));
    assert_eq!(h.cloud().count("fanart.jpg"), 0);
    assert_eq!(h.cloud().count("movie.nfo"), 0);
    *h.source.image_error.lock().unwrap() = None;
    h.retry(&ops[0]).await;
    assert!(h.ops().is_empty());
    assert_eq!(h.cloud().count("fanart.jpg"), 1);
    assert_eq!(h.cloud().count("movie.nfo"), 1);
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
    assert_eq!(op.error_code.as_deref(), Some("drive_space_full"));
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
    use mypikpak_core::library::ScrapeJobEvent;
    let h = Harness::new().await;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let job = h
        .service
        .preview_ordered(&h.sid, vec!["w".into()], h.ports.queue.clone(), tx)
        .unwrap();
    let mut stages = vec![];
    loop {
        match bounded(rx.recv()).await.unwrap() {
            ScrapeJobEvent::Stage(stage) => {
                assert_eq!(stage.folder_id, "w");
                stages.push(stage.stage);
            }
            ScrapeJobEvent::Outcome(event) => {
                assert_eq!(event.job_id, job);
                break;
            }
        }
    }
    assert_eq!(stages, vec![ScrapeStage::Metadata, ScrapeStage::Cover]);
    h.service.cancel(&h.sid, &job);
}

#[tokio::test(start_paused = true)]
async fn lib_b33_the_job_outlives_the_panel() {
    let h = Harness::new().await;
    h.source.block.store(true, SeqCst);
    let (job, rx) = h.start();
    h.started().await;
    drop(rx);
    h.source.block.store(false, SeqCst);
    h.source.resume.notify_one();
    let mut done = false;
    for _ in 0..64 {
        let status = h.service.preview_status(&h.sid, Some(&job)).unwrap();
        if status.done == 2 {
            assert_eq!((status.total, status.matched, status.waiting), (2, 2, 0));
            done = true;
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(done);
    let first = h.service.preview_results(&h.sid, &job, None, 1).unwrap();
    assert_eq!(first.rows.len(), 1);
    let second = h
        .service
        .preview_results(&h.sid, &job, first.next_cursor.as_deref(), 1)
        .unwrap();
    assert_ne!(first.rows[0].folder_id, second.rows[0].folder_id);
    assert!(second.next_cursor.is_none());
    h.service.cancel(&h.sid, &job);
    assert!(h.service.preview_status(&h.sid, Some(&job)).is_err());
}

#[tokio::test(start_paused = true)]
async fn lib_b33_portions_follow_by_themselves() {
    let h = Harness::new().await;
    let count = 501;
    let folders: Vec<String> = (0..count).map(|i| format!("absent-{i}")).collect();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let job = h
        .service
        .preview(&h.sid, folders, h.ports.queue.clone(), tx)
        .unwrap();
    for _ in 0..count {
        assert_eq!(bounded(rx.recv()).await.unwrap().job_id, job);
    }
    assert_eq!(
        h.service.preview_status(&h.sid, None).unwrap().done as usize,
        count
    );
}

#[tokio::test(start_paused = true)]
async fn lib_b33_a_partial_write_keeps_the_rest() {
    let h = Harness::new().await;
    let (job, _) = h.preview().await;
    let ops = h.commit(&job, false).await.unwrap();
    assert_eq!(ops.len(), 1);
    let page = h.service.preview_results(&h.sid, &job, None, 2).unwrap();
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.rows[0].folder_id, "z");
    assert!(matches!(page.rows[0].outcome, ScrapeOutcome::Matched(_)));
}

#[tokio::test(start_paused = true)]
async fn lib_b33b_a_named_work_is_next_in_a_running_job() {
    let h = Harness::new().await;
    h.sql("INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES('a','n','r','unscraped',1,'ABC-999',1,1);");
    h.source.block.store(true, SeqCst);
    let mut folders = vec!["w".to_owned()];
    folders.extend((0..500).map(|index| format!("absent-{index}")));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let started = h
        .service
        .preview_placed(
            &h.sid,
            "start",
            folders,
            ScrapePlacement::Back,
            h.ports.queue.clone(),
            tx,
        )
        .unwrap();
    assert!(started.created);
    let job = started.job_id;
    h.started().await;
    let open = h
        .service
        .preview_placed(
            &h.sid,
            "open",
            vec!["w".into()],
            ScrapePlacement::Front,
            h.ports.queue.clone(),
            tokio::sync::mpsc::unbounded_channel().0,
        )
        .unwrap();
    assert_eq!(open.job_id, job);
    assert!(!open.created);
    let joined = h
        .service
        .preview_placed(
            &h.sid,
            "named",
            vec!["absent-0".into(), "n".into()],
            ScrapePlacement::Front,
            h.ports.queue.clone(),
            tokio::sync::mpsc::unbounded_channel().0,
        )
        .unwrap();
    assert_eq!(joined.job_id, job);
    assert!(!joined.created);
    h.source.block.store(false, SeqCst);
    h.source.resume.notify_one();
    let mut events = Vec::new();
    for _ in 0..3 {
        events.push(bounded(rx.recv()).await.unwrap());
    }
    assert_eq!(events[0].folder_id, "w");
    assert_eq!(events[0].attempt, 1);
    assert_eq!(events[1].folder_id, "absent-0");
    assert_eq!(events[2].folder_id, "n");
    assert!(matches!(events[2].outcome, ScrapeOutcome::Matched(_)));
    assert_eq!(h.source.calls.load(SeqCst), 2);
    h.service.cancel(&h.sid, &job);
}

#[tokio::test(start_paused = true)]
async fn lib_b33b_a_new_request_keeps_the_results() {
    let h = Harness::new().await;
    h.sql("INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES('a','n','r','unscraped',1,'ABC-999',1,1);");
    let (job, mut rx) = h.start();
    assert_eq!(bounded(rx.recv()).await.unwrap().folder_id, "w");
    assert_eq!(bounded(rx.recv()).await.unwrap().folder_id, "z");
    let before = h.source.calls.load(SeqCst);
    let joined = h
        .service
        .preview_placed(
            &h.sid,
            "new",
            vec!["n".into()],
            ScrapePlacement::Front,
            h.ports.queue.clone(),
            tokio::sync::mpsc::unbounded_channel().0,
        )
        .unwrap();
    assert_eq!(joined.job_id, job);
    assert!(!joined.created);
    let added = bounded(rx.recv()).await.unwrap();
    assert_eq!((added.folder_id.as_str(), added.attempt), ("n", 1));
    let page = h.service.preview_results(&h.sid, &job, None, 10).unwrap();
    assert_eq!(page.rows.len(), 3);
    assert!(
        page.rows
            .iter()
            .all(|row| matches!(row.outcome, ScrapeOutcome::Matched(_)))
    );
    assert_eq!(h.source.calls.load(SeqCst), before + 1);
    let redone = h
        .service
        .preview_placed(
            &h.sid,
            "again",
            vec!["w".into()],
            ScrapePlacement::Front,
            h.ports.queue.clone(),
            tokio::sync::mpsc::unbounded_channel().0,
        )
        .unwrap();
    assert_eq!(redone.job_id, job);
    assert!(!redone.created);
    let again = bounded(rx.recv()).await.unwrap();
    assert_eq!((again.folder_id.as_str(), again.attempt), ("w", 2));
    let page = h.service.preview_results(&h.sid, &job, None, 10).unwrap();
    assert_eq!(page.rows.len(), 3);
    assert!(page.rows.iter().any(|row| row.folder_id == "w"
        && row.attempt == 2
        && matches!(row.outcome, ScrapeOutcome::Matched(_))));
    h.service.cancel(&h.sid, &job);
}

#[tokio::test(start_paused = true)]
async fn lib_b33b_scrape_all_adds_only_what_is_missing() {
    let h = Harness::new().await;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let job = h
        .service
        .preview(&h.sid, vec!["w".into()], h.ports.queue.clone(), tx)
        .unwrap();
    assert_eq!(bounded(rx.recv()).await.unwrap().folder_id, "w");
    assert_eq!(h.source.calls.load(SeqCst), 1);
    let joined = h
        .service
        .preview_placed(
            &h.sid,
            "all",
            vec!["w".into(), "z".into()],
            ScrapePlacement::Back,
            h.ports.queue.clone(),
            tokio::sync::mpsc::unbounded_channel().0,
        )
        .unwrap();
    assert_eq!(joined.job_id, job);
    assert!(!joined.created);
    let added = bounded(rx.recv()).await.unwrap();
    assert_eq!((added.folder_id.as_str(), added.attempt), ("z", 1));
    assert_eq!(h.source.calls.load(SeqCst), 2);
    let page = h.service.preview_results(&h.sid, &job, None, 10).unwrap();
    assert_eq!(page.rows.len(), 2);
    h.service.cancel(&h.sid, &job);
}

#[tokio::test(start_paused = true)]
async fn lib_b33b_a_request_id_keeps_its_answer() {
    let h = Harness::new().await;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let first = h
        .service
        .preview_placed(
            &h.sid,
            "same",
            vec!["w".into()],
            ScrapePlacement::Front,
            h.ports.queue.clone(),
            tx,
        )
        .unwrap();
    assert!(first.created);
    assert_eq!(bounded(rx.recv()).await.unwrap().folder_id, "w");
    assert_eq!(h.source.calls.load(SeqCst), 1);
    let again = h
        .service
        .preview_placed(
            &h.sid,
            "same",
            vec!["w".into()],
            ScrapePlacement::Front,
            h.ports.queue.clone(),
            tokio::sync::mpsc::unbounded_channel().0,
        )
        .unwrap();
    assert_eq!(again.job_id, first.job_id);
    assert!(!again.created);
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert_eq!(h.source.calls.load(SeqCst), 1);
    assert!(rx.try_recv().is_err());
    h.service.cancel(&h.sid, &first.job_id);
}

#[tokio::test(start_paused = true)]
async fn lib_b33b_retry_is_admitted_next() {
    let h = Harness::new().await;
    h.source.miss.store(true, SeqCst);
    h.fallback.miss.store(true, SeqCst);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let started = h
        .service
        .preview_placed(
            &h.sid,
            "retry-start",
            vec!["w".into()],
            ScrapePlacement::Back,
            h.ports.queue.clone(),
            tx,
        )
        .unwrap();
    let job = started.job_id;
    let first = bounded(rx.recv()).await.unwrap();
    assert_eq!(first.folder_id, "w");
    assert!(matches!(first.outcome, ScrapeOutcome::NotFound));
    h.started().await;
    let mut sql = String::from(
        "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES",
    );
    for index in 0..500 {
        if index > 0 {
            sql.push(',');
        }
        sql.push_str(&format!(
            "('a','back-{index}','r','unscraped',1,'ABC-{index:03}',1,1)"
        ));
    }
    sql.push(';');
    h.sql(&sql);
    h.source.miss.store(false, SeqCst);
    h.fallback.miss.store(false, SeqCst);
    h.source.block.store(true, SeqCst);
    let folders: Vec<String> = (0..500).map(|index| format!("back-{index}")).collect();
    let joined = h
        .service
        .preview_placed(
            &h.sid,
            "retry-all",
            folders,
            ScrapePlacement::Back,
            h.ports.queue.clone(),
            tokio::sync::mpsc::unbounded_channel().0,
        )
        .unwrap();
    assert_eq!(joined.job_id, job);
    h.started().await;
    assert!(h.source.calls.load(SeqCst) >= 2);
    h.service
        .retry_preview(&h.sid, &job, vec!["w".into()])
        .unwrap();
    h.source.block.store(false, SeqCst);
    h.source.resume.notify_one();
    let mut retried = None;
    let mut later = None;
    for index in 0..4 {
        let event = bounded(rx.recv()).await.unwrap();
        if event.folder_id == "w" && event.attempt == 2 && retried.is_none() {
            retried = Some(index);
        }
        if event.folder_id == "back-1" && later.is_none() {
            later = Some(index);
        }
    }
    assert_eq!(retried, Some(1));
    assert_eq!(later, Some(2));
    h.service.cancel(&h.sid, &job);
}

#[tokio::test(start_paused = true)]
async fn lib_b29_the_first_detail_is_sent_before_fill_and_cover() {
    use mypikpak_core::library::ScrapeJobEvent;
    let h = Harness::new().await;
    h.fallback.block.store(true, SeqCst);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let job = h
        .service
        .preview_ordered(&h.sid, vec!["w".into()], h.ports.queue.clone(), tx)
        .unwrap();
    assert!(
        matches!(bounded(rx.recv()).await, Some(ScrapeJobEvent::Stage(stage)) if stage.stage == ScrapeStage::Metadata)
    );
    let Some(ScrapeJobEvent::Stage(stage)) = bounded(rx.recv()).await else {
        panic!("expected detail")
    };
    assert_eq!(stage.attempt, 1);
    assert_eq!(stage.stage, ScrapeStage::Cover);
    let detail = stage.detail.unwrap();
    assert_eq!(
        (
            detail.title.as_str(),
            detail.code.as_str(),
            detail.release_date.as_str()
        ),
        ("one", "ABC-123", "2020-01-01")
    );
    assert_eq!(detail.performers, ["A", "B"]);
    assert!(rx.try_recv().is_err());
    assert_eq!(h.commit(&job, false).await, Err(DomainError::InvalidInput));
    h.fallback.resume.notify_one();
    assert!(
        matches!(bounded(rx.recv()).await, Some(ScrapeJobEvent::Outcome(event)) if event.attempt == 1)
    );
}

async fn cache_preview(h: &Harness) -> (String, ScrapeOutcome) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let job = h
        .service
        .preview(&h.sid, vec!["w".into()], h.ports.queue.clone(), tx)
        .unwrap();
    let event = bounded(rx.recv()).await.unwrap();
    (job, event.outcome)
}

#[tokio::test(start_paused = true)]
async fn lib_b32_second_look_up_sends_no_request() {
    let h = Harness::new().await;
    h.source.cacheable_source.store(true, SeqCst);
    h.source.cover.store(true, SeqCst);
    let (first, outcome) = cache_preview(&h).await;
    assert!(matches!(outcome, ScrapeOutcome::Matched(_)));
    h.service.cancel(&h.sid, &first);
    assert!(matches!(
        cache_preview(&h).await.1,
        ScrapeOutcome::Matched(_)
    ));
    assert_eq!(h.source.requests.load(SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn lib_b32_a_refusal_is_not_kept() {
    let h = Harness::new().await;
    h.source.cacheable_source.store(true, SeqCst);
    h.source.cover.store(true, SeqCst);
    h.source.refuses.store(true, SeqCst);
    let (job, outcome) = cache_preview(&h).await;
    assert!(matches!(outcome, ScrapeOutcome::Failed(code) if code == "scrape_source_unavailable"));
    h.service.cancel(&h.sid, &job);
    h.source.refuses.store(false, SeqCst);
    assert!(matches!(
        cache_preview(&h).await.1,
        ScrapeOutcome::Matched(_)
    ));
    assert_eq!(h.source.requests.load(SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn lib_b32_additions_follow_the_present_data() {
    let h = Harness::new().await;
    h.source.cacheable_source.store(true, SeqCst);
    h.source.cover.store(true, SeqCst);
    let (job, outcome) = cache_preview(&h).await;
    assert!(
        matches!(outcome, ScrapeOutcome::Matched(hit) if !hit.diff.additions.fanart.is_empty())
    );
    h.service.cancel(&h.sid, &job);
    h.sql("UPDATE library_works SET title='kept' WHERE folder_id='w';
        INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,modified_at)
        VALUES('a',1,'c','w','Fanart.jpg','fanart.jpg','file','image',100,1);");
    assert!(
        matches!(cache_preview(&h).await.1, ScrapeOutcome::Matched(hit)
        if hit.diff.additions.title.is_empty() && hit.diff.additions.fanart.is_empty())
    );
    assert_eq!(h.source.requests.load(SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn lib_b32_retry_asks_the_site_even_after_metadata_was_cached() {
    let h = Harness::new().await;
    h.source.cacheable_source.store(true, SeqCst);
    h.source.cover.store(true, SeqCst);
    h.source.cover_fails.store(true, SeqCst);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let job = h
        .service
        .preview(&h.sid, vec!["w".into()], h.ports.queue.clone(), tx)
        .unwrap();
    assert!(matches!(
        bounded(rx.recv()).await.unwrap().outcome,
        ScrapeOutcome::Failed(_)
    ));
    h.source.cover_fails.store(false, SeqCst);
    h.service
        .retry_preview(&h.sid, &job, vec!["w".into()])
        .unwrap();
    let row = bounded(rx.recv()).await.unwrap();
    assert_eq!(row.attempt, 2);
    assert!(matches!(row.outcome, ScrapeOutcome::Matched(_)));
    assert_eq!(h.source.requests.load(SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn lib_b33b_a_new_look_up_of_a_finished_work_asks_the_site() {
    let h = Harness::new().await;
    h.source.cacheable_source.store(true, SeqCst);
    h.source.cover.store(true, SeqCst);
    let (job, mut rx) = h.start();
    let first = bounded(rx.recv()).await.unwrap();
    let second = bounded(rx.recv()).await.unwrap();
    assert_eq!(first.folder_id, "w");
    assert_eq!(second.folder_id, "z");
    assert!(matches!(first.outcome, ScrapeOutcome::Matched(_)));
    assert!(matches!(second.outcome, ScrapeOutcome::Matched(_)));
    assert_eq!(h.source.requests.load(SeqCst), 2);
    let again = h
        .service
        .preview_placed(
            &h.sid,
            "again",
            vec!["w".into()],
            ScrapePlacement::Front,
            h.ports.queue.clone(),
            tokio::sync::mpsc::unbounded_channel().0,
        )
        .unwrap();
    assert_eq!(again.job_id, job);
    assert!(!again.created);
    let redone = bounded(rx.recv()).await.unwrap();
    assert_eq!((redone.folder_id.as_str(), redone.attempt), ("w", 2));
    assert!(matches!(redone.outcome, ScrapeOutcome::Matched(_)));
    assert_eq!(h.source.requests.load(SeqCst), 3);
    h.service.cancel(&h.sid, &job);
    let (next, mut next_rx) = h.start();
    bounded(next_rx.recv()).await.unwrap();
    bounded(next_rx.recv()).await.unwrap();
    assert_eq!(h.source.requests.load(SeqCst), 3);
    h.service.cancel(&h.sid, &next);
}

#[tokio::test(start_paused = true)]
async fn lib_b32_an_incomplete_fill_is_asked_for_again() {
    let h = Harness::new().await;
    h.source.cacheable_source.store(true, SeqCst);
    let (job, outcome) = cache_preview(&h).await;
    assert!(matches!(outcome, ScrapeOutcome::Matched(_)));
    h.service.cancel(&h.sid, &job);
    assert!(matches!(
        cache_preview(&h).await.1,
        ScrapeOutcome::Matched(_)
    ));
    assert_eq!(h.source.requests.load(SeqCst), 2);
    assert_eq!(h.fallback.calls.load(SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn lib_b33_a_failed_write_preflight_keeps_the_result() {
    let h = Harness::new().await;
    let (job, _) = h.preview().await;
    h.sql("UPDATE library_works SET code='ABC-999' WHERE folder_id='z';");
    assert_eq!(
        bounded(h.service.commit(
            &h.sid,
            &job,
            &["w".into(), "z".into()],
            false,
            false,
            &h.ports,
        ))
        .await,
        Err(DomainError::SourceChanged)
    );
    assert!(h.ops().is_empty());
    assert!(h.cloud().calls.is_empty());
    assert!(h.metadata().title.is_empty());
    let page = h.service.preview_results(&h.sid, &job, None, 2).unwrap();
    assert_eq!(page.rows.len(), 2);
    for folder in ["w", "z"] {
        assert!(page.rows.iter().any(
            |row| row.folder_id == folder && matches!(&row.outcome, ScrapeOutcome::Matched(_))
        ));
    }
}

#[tokio::test]
async fn lc88_r3_removal_only_is_offered_and_written() {
    let h = Harness::new().await;
    h.write(false).await;
    h.sql("INSERT INTO library_entities(account_scope,kind,name,folded_name) VALUES ('a','actor','Removed Man','removedman'); INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) SELECT 'a','w',entity_id,'actor',2 FROM library_entities WHERE account_scope='a' AND kind='actor' AND folded_name='removedman';");
    let (job, outcome) = h.preview().await;
    let ScrapeOutcome::Matched(hit) = outcome else {
        panic!("expected match")
    };
    assert_eq!(hit.diff.removed_actors, ["Removed Man"]);
    assert!(hit.diff.additions == NfoMetadata::default());
    h.commit(&job, false).await.unwrap();
    assert_eq!(h.metadata().actors, ["A", "B"]);
    let nfo = h.cloud().staged_text("movie.nfo");
    assert!(!nfo.contains("Removed Man"));
    assert!(nfo.contains("<name>A</name>"));
}

#[tokio::test]
async fn lc104_a_written_look_up_reports_once() {
    let h = Harness::new().await;
    let mut reports = h.service.observe_terminal();
    let (job, _) = h.preview().await;
    h.commit(&job, false).await.unwrap();
    let report = reports.try_recv().unwrap();
    assert_eq!(
        report.source,
        mypikpak_domain::settings::TerminalSource::LibraryWrite {
            written: 1,
            failed: 0
        }
    );
    assert!(reports.try_recv().is_err());
}
