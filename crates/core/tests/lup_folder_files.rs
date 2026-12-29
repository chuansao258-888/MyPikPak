#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    clippy::disallowed_macros
)]
#[path = "lup_common/mod.rs"]
mod lup_common;

use mypikpak_core::transfers::*;

fn source(names: &[&str]) -> Vec<FolderFileSource> {
    names
        .iter()
        .map(|name| FolderFileSource {
            path: (*name).into(),
            size_bytes: 10,
        })
        .collect()
}

fn running(path: &str) -> FolderFileOpen {
    FolderFileOpen {
        path: path.into(),
        size_bytes: 10,
        running: true,
        bytes_done: 4,
        speed_bps: 2,
    }
}

#[test]
fn lc106_every_file_of_a_running_folder_has_its_state() {
    let list = source(&["a", "b", "c", "d", "e", "f", "g", "h"]);
    let snapshot = FolderFilesSnapshot {
        cursor: Some("f".into()),
        open: vec![running("c"), running("d"), running("e")],
    };
    let failures = vec![FolderFileFailure {
        path: "f".into(),
        reason: Some("failed".into()),
    }];
    let page = folder_files_window(
        Some(&list),
        &snapshot,
        &failures,
        FolderFileFilter::All,
        0,
        20,
    )
    .unwrap();
    assert_eq!(
        (
            page.counts.sending,
            page.counts.failed,
            page.counts.waiting,
            page.counts.done
        ),
        (3, 1, 2, 2)
    );
    assert_eq!(
        page.items
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        vec!["c", "d", "e", "f", "g", "h", "b", "a"]
    );
    assert_eq!(page.items[0].bytes_done, 4);
}

#[test]
fn lc106_windows_follow_each_other_without_gap_or_double() {
    let list = source(&["a", "b", "c", "d", "e"]);
    let snapshot = FolderFilesSnapshot {
        cursor: Some("c".into()),
        open: vec![running("b")],
    };
    let full =
        folder_files_window(Some(&list), &snapshot, &[], FolderFileFilter::All, 0, 20).unwrap();
    let mut joined = Vec::new();
    for offset in [0, 2, 4] {
        joined.extend(
            folder_files_window(
                Some(&list),
                &snapshot,
                &[],
                FolderFileFilter::All,
                offset,
                2,
            )
            .unwrap()
            .items,
        );
    }
    assert_eq!(joined, full.items);
    assert!(folder_files_window(Some(&list), &snapshot, &[], FolderFileFilter::All, 0, 0).is_err());
    assert!(
        folder_files_window(Some(&list), &snapshot, &[], FolderFileFilter::All, 0, 201).is_err()
    );
}

#[test]
fn lc106_subfolders_keep_the_order_of_the_walk() {
    let list = source(&["a.b", "a/x", "a0", "\u{10000}"]);
    let page = folder_files_window(
        Some(&list),
        &FolderFilesSnapshot::default(),
        &[],
        FolderFileFilter::Waiting,
        0,
        10,
    )
    .unwrap();
    assert_eq!(
        page.items
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        vec!["a.b", "a/x", "a0", "\u{10000}"]
    );
}

#[test]
fn lc106_an_unreadable_source_shows_open_and_failed_files() {
    let snapshot = FolderFilesSnapshot {
        cursor: None,
        open: vec![running("gone/a")],
    };
    let failures = vec![FolderFileFailure {
        path: "gone/b".into(),
        reason: Some("failed".into()),
    }];
    let page =
        folder_files_window(None, &snapshot, &failures, FolderFileFilter::All, 0, 10).unwrap();
    assert!(!page.source_readable);
    assert_eq!(
        page.items
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        vec!["gone/a", "gone/b"]
    );
}

#[test]
fn lc106_the_answer_has_no_absolute_path() {
    let list = source(&["folder/a.txt", "folder/b.txt"]);
    let snapshot = FolderFilesSnapshot {
        cursor: Some("folder/a.txt".into()),
        open: vec![running("folder/a.txt")],
    };
    let failures = vec![FolderFileFailure {
        path: "folder/b.txt".into(),
        reason: Some("failed".into()),
    }];
    let page = folder_files_window(
        Some(&list),
        &snapshot,
        &failures,
        FolderFileFilter::All,
        0,
        10,
    )
    .unwrap();
    assert_eq!(page.items.len(), 2);
    for row in page.items {
        assert!(!std::path::Path::new(&row.path).is_absolute());
        assert!(!row.path.contains(':'));
        assert!(!row.path.starts_with('\\'));
    }
}

#[test]
fn lc106_window_of_a_hundred_thousand_files_under_50ms() {
    let list: Vec<_> = (0..100_000)
        .map(|i| FolderFileSource {
            path: format!("{i:06}"),
            size_bytes: 1,
        })
        .collect();
    let snapshot = FolderFilesSnapshot {
        cursor: Some("050000".into()),
        open: vec![running("040000")],
    };
    let start = std::time::Instant::now();
    let page = folder_files_window(
        Some(&list),
        &snapshot,
        &[],
        FolderFileFilter::All,
        50_000,
        100,
    )
    .unwrap();
    assert_eq!(page.items.len(), 100);
    assert!(start.elapsed() < std::time::Duration::from_millis(50));
}

#[tokio::test]
async fn lc106_a_foreign_job_answers_empty() {
    let fx = lup_common::LupFixture::new().await;
    fx.source
        .add_folder("g1", "pics", lup_common::flat_files(2));
    fx.admit("request", &["g1"]).await.unwrap();
    let job_id = fx.folders().await.jobs[0].job_id.clone();
    fx.fixture.logout(&fx.sid).await;
    let other_session = fx.fixture.login("synthetic-b").await;
    let page = fx
        .service
        .folder_files(
            &other_session,
            FolderFilesQuery {
                job_id,
                filter: FolderFileFilter::All,
                offset: 0,
                limit: 20,
                fresh: true,
            },
        )
        .await
        .unwrap();
    assert!(page.items.is_empty());
    assert_eq!(page.counts, FolderFileCounts::default());
    let unknown = fx
        .service
        .folder_files(
            &other_session,
            FolderFilesQuery {
                job_id: "unknown-job".into(),
                filter: FolderFileFilter::All,
                offset: 0,
                limit: 20,
                fresh: true,
            },
        )
        .await
        .unwrap();
    assert!(unknown.items.is_empty());
    assert_eq!(unknown.counts, FolderFileCounts::default());
}

#[tokio::test]
async fn lc106_service_reads_source_and_returns_relative_paths() {
    let fx = lup_common::LupFixture::new().await;
    fx.source
        .add_folder("g1", "pics", lup_common::flat_files(3));
    fx.admit("request", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| {
            v.jobs
                .first()
                .is_some_and(|job| job.state == UploadFolderJobViewState::Done)
        })
        .await;
    let page = fx
        .service
        .folder_files(
            &fx.sid,
            FolderFilesQuery {
                job_id: view.jobs[0].job_id.clone(),
                filter: FolderFileFilter::All,
                offset: 0,
                limit: 20,
                fresh: true,
            },
        )
        .await
        .unwrap();
    assert!(page.source_readable);
    assert_eq!(page.counts.done, 3);
    assert_eq!(page.items.len(), 3);
    assert!(page.items.iter().all(|row| !row.path.contains("private/")));
    fx.source.folders.lock().unwrap().clear();
    let missing = fx
        .service
        .folder_files(
            &fx.sid,
            FolderFilesQuery {
                job_id: view.jobs[0].job_id.clone(),
                filter: FolderFileFilter::All,
                offset: 0,
                limit: 20,
                fresh: true,
            },
        )
        .await
        .unwrap();
    assert!(!missing.source_readable);
}

#[tokio::test]
async fn lc106_the_source_is_read_once_per_visit() {
    let fx = lup_common::LupFixture::new().await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source
        .add_folder("g1", "pics", lup_common::flat_files(320));
    let (entered, release) = fx.peer.gate_put(1);
    fx.admit("request", &["g1"]).await.unwrap();
    entered.await.unwrap();
    let view = fx
        .wait_folders(|v| {
            v.jobs
                .first()
                .is_some_and(|j| j.state == UploadFolderJobViewState::Running)
        })
        .await;
    let query = |fresh, offset| FolderFilesQuery {
        job_id: view.jobs[0].job_id.clone(),
        filter: FolderFileFilter::All,
        offset,
        limit: 20,
        fresh,
    };
    let calls = fx
        .source
        .folder_dirs_calls
        .load(std::sync::atomic::Ordering::SeqCst);
    let first = fx
        .service
        .folder_files(&fx.sid, query(true, 0))
        .await
        .unwrap();
    assert_eq!(
        fx.source
            .folder_dirs_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        calls + 1
    );
    assert!(first.source_readable);
    assert_eq!(first.items.len(), 20);
    drop(release);
    fx.wait_folders(|v| {
        v.jobs
            .first()
            .is_some_and(|j| j.state == UploadFolderJobViewState::Done)
    })
    .await;
    let after_cursor_moved = fx
        .source
        .folder_dirs_calls
        .load(std::sync::atomic::Ordering::SeqCst);
    fx.source.folders.lock().unwrap().clear();
    for _ in 0..10 {
        let page = fx
            .service
            .folder_files(&fx.sid, query(false, 0))
            .await
            .unwrap();
        assert!(page.source_readable);
        assert_eq!(page.counts.done, 320);
        assert_eq!(page.items.len(), 20);
    }
    assert_eq!(
        fx.source
            .folder_dirs_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        after_cursor_moved
    );
    let refreshed = fx
        .service
        .folder_files(&fx.sid, query(true, 0))
        .await
        .unwrap();
    assert_eq!(
        fx.source
            .folder_dirs_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        after_cursor_moved + 1
    );
    assert!(!refreshed.source_readable);
}
