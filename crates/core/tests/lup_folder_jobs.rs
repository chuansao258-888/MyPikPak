#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! LUP L1 behaviour rules (LUP-B10..B1A) over the in-memory upload store and
//! a counting fake provider. The crash test (B13) drops and rebuilds the
//! engine from the store at each step.

#[path = "lup_common/mod.rs"]
mod lup_common;

use lup_common::{JobFile, LupFixture, TestClock, flat_files};
use mypikpak_core::transfers::{
    FolderControlAction, TransferEvent, UploadFolderJobViewState,
    ports::{Clock, TransferStore},
    state::MISSING_AFTER_RETRY,
};
use mypikpak_domain::{error::DomainError, settings::NotificationKind};

fn job_of(
    view: &mypikpak_core::transfers::UploadFoldersView,
    index: usize,
) -> &mypikpak_core::transfers::UploadFolderJobView {
    &view.jobs[index]
}

#[tokio::test(start_paused = true)]
async fn lup_b11_at_most_300_job_tasks() {
    let mut fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(320));
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_done, 320);
    // The store takes the peak at every write, so no sample can miss it.
    let peak = fx
        .store
        .peak_job_tasks
        .load(std::sync::atomic::Ordering::Relaxed);
    assert!((1..=300).contains(&peak), "peak open tasks {peak}");
    fx.reopen();
}

#[tokio::test(start_paused = true)]
async fn lup_b12_completed_file_counts_once_and_leaves_no_row() {
    let mut fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(5));
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.files_done, 5);
    assert_eq!(job.bytes_done, 30);
    assert_eq!(job.files_failed, 0);
    // No open or failed task rows remain for the finished job.
    assert!(
        fx.store
            .load_upload_folder_job_tasks("synthetic-a")
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        fx.store
            .count_upload_folder_failures("synthetic-a", &job.job_id)
            .unwrap(),
        0
    );
    assert_eq!(fx.peer.puts.load(std::sync::atomic::Ordering::Relaxed), 5);
    fx.reopen();
}

#[tokio::test(start_paused = true)]
async fn lup_b13_restart_at_every_step_never_duplicates_or_drops_a_file() {
    let mut fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(320));
    fx.admit("req-1", &["g1"]).await.unwrap();
    // Drop and rebuild the engine repeatedly while the job progresses.
    for _ in 0..8 {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        fx.reopen();
        // Touch the engine so the restored session resumes the running job.
        let _ = fx.folders().await;
    }
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_done, 320);
    // Every file was PUT exactly once across all the restarts.
    assert_eq!(fx.peer.puts.load(std::sync::atomic::Ordering::Relaxed), 320);
    let tree = fx.peer.tree.lock().unwrap();
    assert_eq!(tree.get("pics").map(Vec::len), Some(320));
}

#[tokio::test(start_paused = true)]
async fn lup_b13_paused_job_stays_paused_across_restart() {
    let mut fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(400));
    fx.admit("req-1", &["g1"]).await.unwrap();
    fx.control(FolderControlAction::Pause, &[]).await;
    let puts_before = fx.peer.puts.load(std::sync::atomic::Ordering::Relaxed);
    fx.reopen();
    let view = fx.folders().await;
    assert_eq!(job_of(&view, 0).state, UploadFolderJobViewState::Paused);
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    // A paused job sends nothing new after a restart.
    assert_eq!(
        fx.peer.puts.load(std::sync::atomic::Ordering::Relaxed),
        puts_before
    );
    fx.control(FolderControlAction::Resume, &[]).await;
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_done, 400);
}

/// Rebuild the engine as an app without a window does, and look at the queue.
async fn look_without_a_window(fx: &mut LupFixture) -> UploadFolderJobViewState {
    fx.reopen();
    fx.service.hold_restored_folders(true);
    let state = job_of(&fx.folders().await, 0).state;
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    state
}

fn puts(fx: &LupFixture) -> usize {
    fx.peer.puts.load(std::sync::atomic::Ordering::Relaxed)
}

/// A folder upload that was running when the app ended.
async fn interrupted_job() -> LupFixture {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(400));
    fx.admit("req-1", &["g1"]).await.unwrap();
    fx
}

#[tokio::test(start_paused = true)]
async fn cli_r16_a_look_sends_nothing_until_the_windows_open() {
    let mut fx = interrupted_job().await;
    let sent = puts(&fx);
    assert_eq!(
        look_without_a_window(&mut fx).await,
        UploadFolderJobViewState::Paused
    );
    assert_eq!(puts(&fx), sent);
    assert!(!fx.service.busy());
    assert_eq!(fx.service.local_transfer_count(), 0);

    fx.service.hold_restored_folders(false);
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_done, 400);
    let tree = fx.peer.tree.lock().unwrap();
    assert_eq!(tree.get("pics").map(Vec::len), Some(400));
}

#[tokio::test(start_paused = true)]
async fn cli_r16_a_look_leaves_the_job_to_the_next_normal_start() {
    let mut fx = interrupted_job().await;
    let before = fx.store.load_upload_folder_jobs("synthetic-a").unwrap();
    look_without_a_window(&mut fx).await;
    let after = fx.store.load_upload_folder_jobs("synthetic-a").unwrap();
    assert_eq!(before[0].state, after[0].state);
    assert_eq!(before[0].reason, after[0].reason);
    fx.reopen();
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_done, 400);
}

#[tokio::test(start_paused = true)]
async fn cli_r16_explicit_resume_works_without_a_window() {
    let mut fx = interrupted_job().await;
    look_without_a_window(&mut fx).await;
    fx.control(FolderControlAction::Resume, &[]).await;
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_done, 400);
}

#[tokio::test(start_paused = true)]
async fn cli_r16_a_pause_by_the_user_stays_when_the_windows_open() {
    let mut fx = interrupted_job().await;
    look_without_a_window(&mut fx).await;
    fx.control(FolderControlAction::Pause, &[]).await;
    fx.service.hold_restored_folders(false);
    assert_eq!(
        job_of(&fx.folders().await, 0).state,
        UploadFolderJobViewState::Paused
    );
    fx.reopen();
    assert_eq!(
        job_of(&fx.folders().await, 0).state,
        UploadFolderJobViewState::Paused
    );
}

/// A new upload of this run is no restored one.
#[tokio::test(start_paused = true)]
async fn cli_r16_an_upload_of_this_run_goes_on_beside_a_held_one() {
    let mut fx = interrupted_job().await;
    look_without_a_window(&mut fx).await;
    fx.source.add_folder("g2", "docs", flat_files(5));
    fx.admit("req-2", &["g2"]).await.unwrap();
    let view = fx
        .wait_folders(|v| {
            v.jobs
                .iter()
                .any(|job| job.name == "docs" && job.state == UploadFolderJobViewState::Done)
        })
        .await;
    let old = view.jobs.iter().find(|job| job.name == "pics").unwrap();
    assert_eq!(old.state, UploadFolderJobViewState::Paused);
}

#[tokio::test(start_paused = true)]
async fn lc104_paused_transfers_are_not_busy() {
    let fx = LupFixture::new().await;
    assert!(!fx.service.busy());
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    *fx.source.portion_gate.lock().unwrap() = Some((entered_tx, release_rx));
    fx.source.add_folder("g1", "pics", flat_files(5));
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered_rx.await.unwrap();
    assert!(fx.service.busy());
    let view = fx.folders().await;
    assert_eq!(job_of(&view, 0).state, UploadFolderJobViewState::Running);

    fx.control(FolderControlAction::Pause, &[]).await;
    assert!(!fx.service.busy());
    let _ = release_tx.send(());
}

#[tokio::test]
async fn lupb2_12_lupb2_28_crash_at_each_write_and_provider_call() {
    use lup_common::upload_common::CrashCuts;
    use std::{sync::Arc, time::Duration};

    async fn fixture(cuts: Arc<CrashCuts>) -> LupFixture {
        let mut fx = LupFixture::new().await;
        let mut files = flat_files(3);
        files[2].rel_dir = "nested".into();
        fx.instrument_crash_cuts(cuts, files[0].name.clone());
        fx.service.set_max_concurrent(1).await.unwrap();
        fx.source.add_folder("g1", "pics", files);
        fx
    }

    let baseline = Arc::new(CrashCuts::default());
    let fx = fixture(baseline.clone()).await;
    fx.admit("req-1", &["g1"]).await.unwrap();
    fx.wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    let trace = baseline.trace.lock().unwrap().clone();
    for required in [
        "admit folders",
        "write portion",
        "save upload",
        "create",
        "read create references",
        "put",
        "commit instant",
        "complete file",
        "list destination",
        "finish comparison",
    ] {
        assert!(trace.contains(&required), "missing barrier: {required}");
    }
    for (offset, label) in trace.iter().enumerate() {
        let cuts = Arc::new(CrashCuts::default());
        let mut fx = fixture(cuts.clone()).await;
        let (ready, release) = cuts.arm(offset + 1);
        {
            let drive = async {
                fx.admit("req-1", &["g1"]).await.unwrap();
                std::future::pending::<()>().await;
            };
            tokio::select! {
                reached = ready => reached.unwrap(),
                () = drive => unreachable!(),
                () = tokio::time::sleep(Duration::from_secs(60)) => panic!("barrier {offset}: {label}"),
            }
        }
        fx.reopen_after_crash();
        let _ = release.send(());
        let view = fx
            .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
            .await;
        let job = job_of(&view, 0);
        assert_eq!(job.files_total, Some(3), "barrier {offset}: {label}");
        assert_eq!(job.files_done + job.files_failed, 3);
        assert_eq!(job.files_failed, 0);
        assert!(
            fx.store
                .load_upload_folder_job_tasks("synthetic-a")
                .unwrap()
                .is_empty()
        );
        let tree = fx.peer.tree.lock().unwrap();
        assert_eq!(tree.get("pics").map(Vec::len), Some(2));
        assert_eq!(tree.get("pics/nested").map(Vec::len), Some(1));
        let expected = flat_files(3);
        for (dir, index) in [("pics", 0), ("pics", 1), ("pics/nested", 2)] {
            assert_eq!(
                tree[dir]
                    .iter()
                    .filter(|(name, _)| name == &expected[index].name)
                    .count(),
                1,
                "barrier {offset}: {label}, file {index}"
            );
        }
    }
}

#[tokio::test]
async fn lupb2_12_single_upload_checks_the_landed_create_without_references() {
    use lup_common::upload_common::CrashCuts;
    use mypikpak_core::transfers::ControlAction;
    use mypikpak_domain::transfers::TransferState;
    use std::{sync::Arc, time::Duration};

    let cuts = Arc::new(CrashCuts::default());
    let mut fx = LupFixture::new().await;
    fx.instrument_crash_cuts(cuts.clone(), "loose.bin".into());
    let (ready, release) = cuts.arm(3);
    {
        let drive = async {
            fx.admit("req-loose", &["loose"]).await.unwrap();
            std::future::pending::<()>().await;
        };
        tokio::select! {
            reached = ready => reached.unwrap(),
            () = drive => unreachable!(),
            () = tokio::time::sleep(Duration::from_secs(60)) => panic!("single create barrier"),
        }
    }
    assert_eq!(
        cuts.trace.lock().unwrap().as_slice(),
        ["save upload", "save upload", "create"]
    );
    let row = fx.store.load_uploads("synthetic-a").unwrap().remove(0);
    assert!(row.create_issued);
    assert!(row.remote_file_id.is_none());
    fx.reopen_after_crash();
    let _ = release.send(());
    fx.service
        .control(&fx.sid, ControlAction::Resume, vec![row.transfer_id])
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if fx.store.load_uploads("synthetic-a").unwrap()[0].state == TransferState::Completed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(fx.peer.probes.load(std::sync::atomic::Ordering::Relaxed), 0);
    assert_eq!(fx.peer.tree.lock().unwrap().get("").map(Vec::len), Some(1));
}

#[tokio::test(start_paused = true)]
async fn lup_b14_preexisting_same_name_and_size_is_skipped_and_counted() {
    let fx = LupFixture::new().await;
    let files = flat_files(6);
    // Three of them already exist in the target with the same size.
    fx.peer.seed_dir(
        "pics",
        files[..3]
            .iter()
            .map(|f| (f.name.clone(), f.size))
            .collect(),
    );
    fx.source.add_folder("g1", "pics", files);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.files_skipped, 3);
    assert_eq!(job.files_done, 6); // done includes skipped
    // Only the three absent files were actually sent.
    assert_eq!(fx.peer.puts.load(std::sync::atomic::Ordering::Relaxed), 3);
}

#[tokio::test(start_paused = true)]
async fn lup_b15_failed_files_counted_from_rows_and_queued_while_retrying() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(4));
    // A definite (non-transient) failure is final immediately.
    *fx.peer.fail_whole.lock().unwrap() = Some(mypikpak_domain::error::DomainError::FileFailed);
    // The end check turns the failed row into a path row: look before it ends.
    let (_checking, finish_check) = fx.peer.gate_list(2);
    fx.admit("req-1", &["g1"]).await.unwrap();
    // fail_whole is take-once, so only the first file fails; the rest succeed.
    let view = fx
        .wait_folders(|v| job_of(v, 0).files_failed >= 1 && job_of(v, 0).files_done >= 3)
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.files_failed, 1);
    assert_eq!(
        fx.store
            .count_upload_folder_failures("synthetic-a", &job.job_id)
            .unwrap(),
        1
    );
    // The failed row is in the store, not in the engine snapshot.
    let failed = fx
        .store
        .load_upload_folder_failed_tasks("synthetic-a", &job.job_id)
        .unwrap();
    assert_eq!(failed.len(), 1);
    assert!(failed[0].item_key.starts_with(&format!("{}:", job.job_id)));
    let page = fx
        .store
        .read_upload_folder_failures("synthetic-a", &job.job_id, None, 10)
        .unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].relative_path, failed[0].name);
    let _ = finish_check.send(());
}

#[tokio::test(start_paused = true)]
async fn lup_b15_failure_streak_stops_the_job() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(120));
    // Every PUT fails for good: the streak reaches 100 and stops the job.
    refuse(&fx, flat_files(120));
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| {
            matches!(
                job_of(v, 0).state,
                UploadFolderJobViewState::Stopped | UploadFolderJobViewState::Done
            ) && job_of(v, 0).files_failed >= 100
        })
        .await;
    let job = job_of(&view, 0);
    assert!(job.files_failed >= 100);
    assert_eq!(job.state, UploadFolderJobViewState::Stopped);
    assert!(
        job.reason
            .as_deref()
            .unwrap_or("")
            .starts_with("failure_limit")
    );
    assert_eq!(job.reason.as_deref(), Some("failure_limit:file_failed"));
}

fn refuse(fx: &LupFixture, files: impl IntoIterator<Item = JobFile>) {
    fx.peer
        .refused
        .lock()
        .unwrap()
        .extend(files.into_iter().map(|file| file.name));
}

fn open_folder_tasks(fx: &LupFixture) -> usize {
    fx.store
        .load_upload_folder_job_tasks("synthetic-a")
        .unwrap()
        .len()
}

async fn wait_for_open_folder_tasks(fx: &LupFixture, at_least: usize) {
    for _ in 0..10_000 {
        if open_folder_tasks(fx) >= at_least {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("only {} folder tasks opened", open_folder_tasks(fx));
}

fn assert_names_created_once(fx: &LupFixture, dir: &str, expected: usize) {
    let tree = fx.peer.tree.lock().unwrap();
    let names = tree.get(dir).unwrap_or_else(|| panic!("missing {dir}"));
    assert_eq!(names.len(), expected);
    assert_eq!(
        names
            .iter()
            .map(|(name, _)| name)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        expected
    );
}

/// LC-108: tasks of a paused folder do not fill the feeder window for the next one.
#[tokio::test(start_paused = true)]
async fn lc108_pausing_a_folder_lets_the_next_one_start() {
    let clock = TestClock::manual();
    let fx = LupFixture::with_clock(clock.clone()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "first", flat_files(400));
    fx.source.add_folder("g2", "second", flat_files(1));

    let (first_put, release_first) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    first_put.await.unwrap();
    assert!(open_folder_tasks(&fx) >= 150);

    // Let one file end so the first folder reaches two portions. The next PUT
    // stays at the gate while the job is paused.
    let (next_put, release_next) = fx.peer.gate_put(2);
    release_first.send(()).unwrap();
    wait_for_open_folder_tasks(&fx, 200).await;
    next_put.await.unwrap();
    let paused = fx.control(FolderControlAction::Pause, &[]).await;
    assert_eq!(job_of(&paused, 0).state, UploadFolderJobViewState::Paused);
    assert!(open_folder_tasks(&fx) >= 150);

    let before = clock.now_ms();
    fx.admit("req-2", &["g2"]).await.unwrap();
    release_next.send(()).unwrap();
    let finished = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        fx.wait_folders(|view| {
            view.jobs
                .iter()
                .any(|job| job.name == "second" && job.state == UploadFolderJobViewState::Done)
        }),
    )
    .await
    .expect("the second folder did not start while the first stayed paused");
    assert_eq!(clock.now_ms(), before);
    assert_eq!(
        finished
            .jobs
            .iter()
            .find(|job| job.name == "first")
            .map(|job| job.state),
        Some(UploadFolderJobViewState::Paused)
    );
    assert_names_created_once(&fx, "second", 1);
}

/// LC-108: resuming after another folder ran sends every file of both once.
#[tokio::test(start_paused = true)]
async fn lc108_a_resumed_folder_sends_each_file_once() {
    let fx = LupFixture::with_clock(TestClock::manual()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "first", flat_files(400));
    fx.source.add_folder("g2", "second", flat_files(12));

    let (first_put, release_first) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    first_put.await.unwrap();
    let paused = fx.control(FolderControlAction::Pause, &[]).await;
    let first_id = job_of(&paused, 0).job_id.clone();
    fx.admit("req-2", &["g2"]).await.unwrap();
    release_first.send(()).unwrap();

    let while_paused = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        fx.wait_folders(|view| {
            view.jobs
                .iter()
                .any(|job| job.name == "second" && job.state == UploadFolderJobViewState::Done)
        }),
    )
    .await
    .expect("the second folder did not run before the first resumed");
    assert_eq!(
        while_paused
            .jobs
            .iter()
            .find(|job| job.job_id == first_id)
            .map(|job| job.state),
        Some(UploadFolderJobViewState::Paused)
    );

    fx.control(FolderControlAction::Resume, &[&first_id]).await;
    let finished = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        fx.wait_folders(|view| {
            view.jobs
                .iter()
                .all(|job| job.state == UploadFolderJobViewState::Done)
        }),
    )
    .await
    .expect("both folders did not finish after resume");
    assert_eq!(finished.jobs.len(), 2);
    assert_names_created_once(&fx, "first", 400);
    assert_names_created_once(&fx, "second", 12);
}

/// LC-118: resuming the first folder while the second's next portion is being
/// read must not stop the second folder when the combined open tasks exceed 300.
#[tokio::test(start_paused = true)]
async fn lc118_resuming_the_first_folder_does_not_stop_the_next_one() {
    let fx = LupFixture::with_clock(TestClock::manual()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "first", flat_files(400));
    fx.source.add_folder("g2", "second", flat_files(400));

    let (first_put, release_first) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    first_put.await.unwrap();
    wait_for_open_folder_tasks(&fx, 150).await;

    let admitted = fx.folders().await;
    let first_id = job_of(&admitted, 0).job_id.clone();
    let second_id = job_of(&admitted, 1).job_id.clone();

    let paused = fx.control(FolderControlAction::Pause, &[&first_id]).await;
    assert_eq!(
        paused
            .jobs
            .iter()
            .find(|job| job.job_id == first_id)
            .map(|job| job.state),
        Some(UploadFolderJobViewState::Paused)
    );
    // Let the second folder receive its first portion while the first is paused.
    wait_for_open_folder_tasks(&fx, 300).await;

    // Hold the second folder's next portion read at the fixture gate.
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    *fx.source.portion_gate.lock().unwrap() = Some((entered_tx, release_rx));
    release_first.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), entered_rx)
        .await
        .expect("second folder next portion did not reach the gate")
        .unwrap();

    // Resuming the first folder brings the combined open tasks close to the cap.
    let mut events = fx.service.subscribe(&fx.sid).await.unwrap();
    fx.control(FolderControlAction::Resume, &[&first_id]).await;
    release_tx.send(()).unwrap();

    let second_id_for_wait = second_id.clone();
    let mut saw_stopped = None;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    let finished = loop {
        let view = fx.folders().await;
        if let Some(second) = view
            .jobs
            .iter()
            .find(|job| job.job_id == second_id_for_wait)
            && second.state == UploadFolderJobViewState::Stopped
        {
            saw_stopped = second.reason.clone();
            break view;
        }
        if view
            .jobs
            .iter()
            .all(|job| job.state == UploadFolderJobViewState::Done)
        {
            break view;
        }
        while let Ok(event) = events.try_recv() {
            if let TransferEvent::Folders { changed, .. } = event
                && let Some(second) = changed.iter().find(|job| job.job_id == second_id_for_wait)
                && second.state == UploadFolderJobViewState::Stopped
            {
                saw_stopped = second.reason.clone();
            }
        }
        if saw_stopped.is_some() {
            break view;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for both folders to finish"
        );
        tokio::task::yield_now().await;
    };
    assert_eq!(
        saw_stopped, None,
        "second folder was stopped with reason {saw_stopped:?}"
    );
    assert!(
        finished
            .jobs
            .iter()
            .all(|job| job.state == UploadFolderJobViewState::Done)
    );
    assert_names_created_once(&fx, "first", 400);
    assert_names_created_once(&fx, "second", 400);
}

/// LUP-B15: 1 000 final failures in all stop the job, however many files
/// between them succeed.
#[tokio::test(start_paused = true)]
async fn lupb3_2_a_thousand_failures_with_successes_between_stop_the_job() {
    let fx = LupFixture::new().await;
    fx.service.set_max_concurrent(1).await.unwrap();
    let files = flat_files(1_200);
    let failing = files.iter().enumerate();
    let failing = failing.filter(|(index, _)| index % 10 != 9);
    refuse(&fx, failing.map(|(_, file)| file.clone()));
    fx.source.add_folder("g1", "pics", files);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|view| {
            matches!(
                job_of(view, 0).state,
                UploadFolderJobViewState::Stopped | UploadFolderJobViewState::Done
            )
        })
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.state, UploadFolderJobViewState::Stopped);
    assert_eq!(job.reason.as_deref(), Some("failure_limit:file_failed"));
    assert_eq!(job.files_failed, 1_000);
    assert_eq!(job.files_done, 111, "every tenth file before the stop");
}

/// LUP-B15: 99 in a row do not stop the job, and a success starts the row again.
#[tokio::test(start_paused = true)]
async fn lupb3_2_ninety_nine_failures_in_a_row_do_not_stop_the_job() {
    let fx = LupFixture::new().await;
    fx.service.set_max_concurrent(1).await.unwrap();
    let files = flat_files(199);
    let failing = files.iter().enumerate();
    let failing = failing.filter(|(index, _)| *index != 99);
    refuse(&fx, failing.map(|(_, file)| file.clone()));
    fx.source.add_folder("g1", "pics", files);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|view| {
            matches!(
                job_of(view, 0).state,
                UploadFolderJobViewState::Stopped | UploadFolderJobViewState::Done
            )
        })
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.state, UploadFolderJobViewState::Done);
    assert_eq!((job.files_done, job.files_failed), (1, 198));
}

#[tokio::test(start_paused = true)]
async fn lup_b16_pause_lets_running_files_end_and_cancel_removes_waiting() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(400));
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx.control(FolderControlAction::Pause, &[]).await;
    assert_eq!(job_of(&view, 0).state, UploadFolderJobViewState::Paused);
    fx.control(FolderControlAction::Cancel, &[]).await;
    let view = fx.wait_folders(|view| view.jobs.is_empty()).await;
    assert!(view.jobs.is_empty(), "cancelled job removed");
    assert!(
        fx.store
            .load_upload_folder_jobs("synthetic-a")
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn lup_b17_job_files_send_no_task_events_only_folders() {
    let fx = LupFixture::new().await;
    let mut events = fx.service.subscribe(&fx.sid).await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(20));
    fx.admit("req-1", &["g1"]).await.unwrap();
    fx.wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    wait_folder_flush().await;
    let mut saw_folders = false;
    let mut task_deltas = 0;
    while let Ok(event) = events.try_recv() {
        match event {
            TransferEvent::Folders { .. } => saw_folders = true,
            TransferEvent::Delta { .. } => task_deltas += 1,
            _ => {}
        }
    }
    assert!(saw_folders, "a folders event was emitted");
    assert_eq!(task_deltas, 0, "no per-file task delta for job files");
}

#[tokio::test(start_paused = true)]
async fn lup_b18_800_files_stay_within_the_request_budget() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(800));
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_done, 800);
    let requests = fx.peer.requests();
    let lists = fx.peer.lists.load(std::sync::atomic::Ordering::Relaxed);
    assert!(requests <= 1700, "requests {requests}");
    assert!(lists <= 5, "lists {lists}");
}

#[tokio::test(start_paused = true)]
async fn lup_b18_missing_file_is_resent_once_then_counts_as_failed() {
    let fx = LupFixture::new().await;
    let files = flat_files(5);
    // Two names never land on the server.
    fx.peer
        .missing
        .lock()
        .unwrap()
        .insert(files[0].name.clone());
    fx.peer
        .missing
        .lock()
        .unwrap()
        .insert(files[1].name.clone());
    fx.source.add_folder("g1", "pics", files);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| {
            job_of(v, 0).state == UploadFolderJobViewState::Done && job_of(v, 0).files_failed == 2
        })
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.files_failed, 2);
    assert_eq!(job.files_done, 3); // 5 - 2 failed
    assert_eq!(
        fx.store
            .count_upload_folder_failures("synthetic-a", &job.job_id)
            .unwrap(),
        2
    );
    let failures = fx
        .store
        .read_upload_folder_failures("synthetic-a", &job.job_id, None, 10)
        .unwrap();
    assert!(
        failures
            .iter()
            .all(|failure| failure.reason.as_deref() == Some(MISSING_AFTER_RETRY))
    );
    // Each missing file was sent twice (original + one re-send).
    assert_eq!(
        fx.peer.puts.load(std::sync::atomic::Ordering::Relaxed),
        5 + 2
    );
}

#[tokio::test(start_paused = true)]
async fn lupb2_29_lup_b19_same_root_and_target_reuses_the_job_and_replay_answers_from_jobs() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(3));
    fx.source.set_count_done("g1", false);
    // LUPB3-3: a job can end without its count; hold it open.
    let (_entered, _release) = fx.peer.gate_put(1);
    let first = fx.admit("req-1", &["g1"]).await.unwrap();
    assert_eq!(first.items.len(), 1);
    fx.source.alias_folder("g1", "g2");
    let duplicate = fx.admit("req-2", &["g2"]).await.unwrap();
    assert_eq!(
        duplicate.items[0].error_code.as_deref(),
        Some("folder_job_exists")
    );
    let replay = fx.admit("req-2", &["g2"]).await.unwrap();
    assert_eq!(replay.request_id, "req-2");
    assert_eq!(replay.items[0].candidate.source_grant_id.0, "g2");
    assert_eq!(
        replay.items[0].error_code.as_deref(),
        Some("folder_job_exists")
    );
    let original = fx
        .store
        .replay_upload_folder_jobs("synthetic-a", "req-1")
        .unwrap();
    let alias = fx
        .store
        .replay_upload_folder_jobs("synthetic-a", "req-2")
        .unwrap();
    assert_eq!(original[0].job_id, alias[0].job_id);
    let jobs = fx
        .store
        .replay_upload_folder_jobs("synthetic-a", "req-1")
        .unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].display_name, "pics");
}

#[tokio::test(start_paused = true)]
async fn lup_b1a_deleted_target_stops_the_job_and_resume_recreates_it() {
    let fx = LupFixture::new().await;
    fx.drive.add("target-1", "cloud", None);
    fx.source.add_folder("g1", "pics", flat_files(40));
    fx.service
        .enqueue_upload(
            &fx.sid,
            mypikpak_core::transfers::UploadInput {
                request_id: "req-1".into(),
                grants: vec![mypikpak_domain::transfers::SourceGrantId("g1".into())],
                target: Some(mypikpak_domain::drive::EntryId("target-1".into())),
            },
        )
        .await
        .unwrap();
    // The target disappears mid-upload: every later create answers not-found.
    fx.peer
        .target_gone
        .store(true, std::sync::atomic::Ordering::Relaxed);
    fx.drive.deleted.lock().unwrap().insert("target-1".into());
    let view = fx
        .wait_folders(|v| job_of(v, 0).reason.as_deref() == Some("target_deleted"))
        .await;
    assert_eq!(job_of(&view, 0).state, UploadFolderJobViewState::Stopped);
    let job_id = job_of(&view, 0).job_id.clone();
    // 「继续」 recreates the folder under its recorded parent (root here).
    fx.peer
        .target_gone
        .store(false, std::sync::atomic::Ordering::Relaxed);
    fx.control(FolderControlAction::Resume, &[&job_id]).await;
    let view = fx
        .wait_folders(|view| job_of(view, 0).reason.as_deref() != Some("target_deleted"))
        .await;
    let resumed = view.jobs.iter().find(|j| j.job_id == job_id).unwrap();
    assert_ne!(resumed.reason.as_deref(), Some("target_deleted"));
    let view = fx
        .wait_folders(|v| {
            v.jobs
                .iter()
                .any(|j| j.job_id == job_id && j.state == UploadFolderJobViewState::Done)
        })
        .await;
    let done = view.jobs.iter().find(|j| j.job_id == job_id).unwrap();
    assert_eq!(done.files_done, 40);
}

/// F1: a final failure ends its task; the job still reaches Done.
#[tokio::test(start_paused = true)]
async fn lup_f1_one_final_failure_still_reaches_done() {
    let mut fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(4));
    *fx.peer.fail_whole.lock().unwrap() = Some(DomainError::FileFailed);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.files_failed, 1);
    assert_eq!(job.files_done, 3);
    fx.reopen();
}

/// F1: a cancel whose running file fails still removes the job row.
#[tokio::test(start_paused = true)]
async fn lup_f1_cancel_whose_running_file_fails_removes_the_job() {
    let mut fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(1));
    // Hold the one PUT so the file is running when the cancel arrives.
    let (entered, release) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered.await.unwrap();
    let view = fx.folders().await;
    let job_id = job_of(&view, 0).job_id.clone();
    // The running file fails definitively while the cancel is pending.
    *fx.peer.fail_whole.lock().unwrap() = Some(DomainError::FileFailed);
    fx.control(FolderControlAction::Cancel, &[&job_id]).await;
    let _ = release.send(());
    let view = fx.wait_folders(|v| v.jobs.is_empty()).await;
    assert!(view.jobs.is_empty(), "cancelled job removed");
    assert!(
        fx.store
            .load_upload_folder_jobs("synthetic-a")
            .unwrap()
            .is_empty()
    );
    fx.reopen();
}

/// F3: an unknown/expired grant rejects its own item; the rest are admitted.
#[tokio::test(start_paused = true)]
async fn lup_f3_bad_grant_rejects_only_its_item() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(2));
    let admission = fx.admit("req-1", &["g1", "denied-1"]).await.unwrap();
    assert!(
        admission.items.iter().any(|item| {
            item.candidate.source_grant_id.0 == "denied-1"
                && item.error_code.as_deref() == Some("source_unreadable")
        }),
        "the bad grant is a rejected item"
    );
    let view = fx.folders().await;
    assert_eq!(view.jobs.len(), 1);
    assert_eq!(view.jobs[0].name, "pics");
}

/// F4b: a user retry counts as done when it lands and moves the job to waiting.
#[tokio::test(start_paused = true)]
async fn lupb2_5_lupb2_32_lup_f4b_user_retry_counts_done_and_moves_to_waiting() {
    let mut fx = LupFixture::new().await;
    let files = flat_files(3);
    fx.peer
        .missing
        .lock()
        .unwrap()
        .insert(files[0].name.clone());
    fx.source.add_folder("g1", "pics", files);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| {
            job_of(v, 0).state == UploadFolderJobViewState::Done && job_of(v, 0).files_failed == 1
        })
        .await;
    let job_id = job_of(&view, 0).job_id.clone();
    assert_eq!(job_of(&view, 0).files_done, 2);
    // The retried file now lands.
    fx.peer.missing.lock().unwrap().clear();
    let view = fx
        .control(FolderControlAction::RetryFailed, &[&job_id])
        .await;
    let job = view.jobs.iter().find(|j| j.job_id == job_id).unwrap();
    assert_eq!(job.files_failed, 0);
    assert_eq!(job.state, UploadFolderJobViewState::Waiting);
    let view = fx
        .wait_folders(|v| {
            v.jobs.iter().any(|j| {
                j.job_id == job_id
                    && j.state == UploadFolderJobViewState::Done
                    && j.files_done == 3
                    && j.files_failed == 0
            })
        })
        .await;
    let job = view.jobs.iter().find(|j| j.job_id == job_id).unwrap();
    assert_eq!(job.files_done, 3);
    fx.reopen();
}

/// F5: a sister file's server-renamed name is not taken for a missing file.
#[tokio::test(start_paused = true)]
async fn lup_f5_renamed_sister_is_not_a_missing_file_landing() {
    let fx = LupFixture::new().await;
    let files = vec![
        JobFile {
            rel_dir: String::new(),
            name: "a.jpg".into(),
            size: 6,
        },
        JobFile {
            rel_dir: String::new(),
            name: "a(1).jpg".into(),
            size: 6,
        },
    ];
    // a.jpg never lands; a(1).jpg does. a.jpg must not match a(1).jpg.
    fx.peer.missing.lock().unwrap().insert("a.jpg".into());
    fx.source.add_folder("g1", "pics", files);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.files_failed, 1, "a.jpg is missing");
    assert_eq!(job.files_done, 1, "only a(1).jpg landed");
}

/// F9: one list throttle per (account, target) across all jobs of a drop.
#[tokio::test(start_paused = true)]
async fn lup_f9_one_list_throttle_per_target_across_jobs() {
    // A manual clock keeps `now` fixed, so only the first notify of the shared
    // target passes; a per-job throttle would notify once per job instead.
    let fx = LupFixture::with_clock(TestClock::manual()).await;
    fx.source.add_folder("g1", "pics", flat_files(20));
    fx.source.add_folder("g2", "docs", flat_files(20));
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    fx.wait_folders(|v| {
        v.jobs
            .iter()
            .all(|j| j.state == UploadFolderJobViewState::Done)
    })
    .await;
    assert_eq!(
        fx.notifies.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "both jobs share one target throttle"
    );
}

/// F10: empty ids filter by action — cancel keeps ended jobs, remove keeps
/// jobs with failed files.
#[tokio::test(start_paused = true)]
async fn lup_f10_empty_ids_filter_by_action() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(2));
    fx.source.add_folder("g2", "docs", flat_files(400));
    // One upload at a time, and the first file of docs is held: pics ends, docs cannot.
    fx.service.set_max_concurrent(1).await.unwrap();
    let (_entered, _release) = fx.peer.gate_put(3);
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    fx.wait_folders(|v| {
        v.jobs
            .iter()
            .any(|j| j.name == "pics" && j.state == UploadFolderJobViewState::Done)
            && v.jobs
                .iter()
                .any(|j| j.name == "docs" && j.state != UploadFolderJobViewState::Done)
    })
    .await;
    // Cancel with empty ids acts on the not-ended job only; Done survives.
    let view = fx.control(FolderControlAction::Cancel, &[]).await;
    assert!(
        view.jobs
            .iter()
            .any(|j| j.name == "pics" && j.state == UploadFolderJobViewState::Done),
        "a Done job is not cancelled by empty ids"
    );

    // Remove with empty ids acts on ended jobs without failed files only.
    let fx2 = LupFixture::new().await;
    fx2.source.add_folder("g1", "pics", flat_files(2));
    let mut files = flat_files(2);
    files[0].name = "missing-only-from-docs.jpg".into();
    fx2.peer
        .missing
        .lock()
        .unwrap()
        .insert(files[0].name.clone());
    fx2.source.add_folder("g2", "docs", files);
    fx2.admit("req-1", &["g1", "g2"]).await.unwrap();
    fx2.wait_folders(|v| {
        v.jobs
            .iter()
            .all(|j| j.state == UploadFolderJobViewState::Done)
    })
    .await;
    let view = fx2.control(FolderControlAction::Remove, &[]).await;
    assert!(
        view.jobs.iter().any(|j| j.name == "docs"),
        "failed job stays"
    );
    assert!(
        !view.jobs.iter().any(|j| j.name == "pics"),
        "clean Done removed"
    );
}

/// F11a: a job stopped with target_parent_deleted can only be cancelled.
#[tokio::test(start_paused = true)]
async fn lup_f11a_parent_deleted_resume_only_cancel() {
    let fx = LupFixture::new().await;
    fx.drive.add("parent-1", "cloud", None);
    fx.drive.add("target-1", "pics", Some("parent-1"));
    fx.source.add_folder("g1", "pics", flat_files(40));
    fx.service
        .enqueue_upload(
            &fx.sid,
            mypikpak_core::transfers::UploadInput {
                request_id: "req-1".into(),
                grants: vec![mypikpak_domain::transfers::SourceGrantId("g1".into())],
                target: Some(mypikpak_domain::drive::EntryId("target-1".into())),
            },
        )
        .await
        .unwrap();
    fx.peer
        .target_gone
        .store(true, std::sync::atomic::Ordering::Relaxed);
    fx.drive.deleted.lock().unwrap().insert("target-1".into());
    let view = fx
        .wait_folders(|v| job_of(v, 0).reason.as_deref() == Some("target_deleted"))
        .await;
    let job_id = job_of(&view, 0).job_id.clone();
    // The parent is gone too: recreate fails and only cancel is left.
    fx.drive.deleted.lock().unwrap().insert("parent-1".into());
    fx.peer
        .target_gone
        .store(false, std::sync::atomic::Ordering::Relaxed);
    fx.control(FolderControlAction::Resume, &[&job_id]).await;
    let view = fx
        .wait_folders(|view| job_of(view, 0).reason.as_deref() == Some("target_parent_deleted"))
        .await;
    let job = view.jobs.iter().find(|j| j.job_id == job_id).unwrap();
    assert_eq!(job.reason.as_deref(), Some("target_parent_deleted"));
    assert_eq!(job.state, UploadFolderJobViewState::Stopped);
    // A second resume does nothing (the parent is still gone).
    let view = fx.control(FolderControlAction::Resume, &[&job_id]).await;
    let job = view.jobs.iter().find(|j| j.job_id == job_id).unwrap();
    assert_eq!(job.reason.as_deref(), Some("target_parent_deleted"));
    assert_eq!(job.state, UploadFolderJobViewState::Stopped);
}

/// F13: a count that finishes before its job registers is not lost.
#[tokio::test(start_paused = true)]
async fn lup_f13_count_finished_before_register_is_not_lost() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(5));
    fx.source.set_count_done("g1", false);
    // The platform count finishes before admission registers the job.
    fx.service.folder_scan_progress("g1".into(), 5, 30, true);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.files_total, Some(5));
    assert_eq!(job.files_done, 5);
}

/// F15: one end event for the whole drop through the terminal path.
#[tokio::test(start_paused = true)]
async fn lup_f15_one_drop_end_event() {
    let fx = LupFixture::new().await;
    let (_baseline, mut rx) = fx.service.observe_terminal().await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(3));
    fx.admit("req-1", &["g1"]).await.unwrap();
    fx.wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(event);
    }
    assert_eq!(events.len(), 1, "one notification for the whole drop");
    assert_eq!(events[0].task_id, "req-1");
    assert_eq!(events[0].kind, NotificationKind::TaskCompleted);
}

/// F17: a stop reason outside the wire list maps to failure_limit:<code>.
#[tokio::test(start_paused = true)]
async fn lup_f17_unknown_stop_reason_maps_to_failure_limit() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(3));
    *fx.source.portion_error.lock().unwrap() = Some(DomainError::DriveInvalidResponse);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Stopped)
        .await;
    assert_eq!(
        job_of(&view, 0).reason.as_deref(),
        Some("failure_limit:drive_invalid_response")
    );
}

/// F21: a file whose settle could not be stored is checked against the cloud
/// before it is sent again (no duplicate PUT).
#[tokio::test(start_paused = true)]
async fn lup_f21_failed_settle_reprobes_before_resend() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(3));
    fx.store.fail_next_folder_complete();
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|v| {
            job_of(v, 0).state == UploadFolderJobViewState::Stopped
                && job_of(v, 0).reason.as_deref() == Some("storage_failed")
        })
        .await;
    let job_id = job_of(&view, 0).job_id.clone();
    fx.control(FolderControlAction::Resume, &[&job_id]).await;
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_done, 3);
    // Each file is PUT exactly once; the landed file is reconciled, not re-PUT.
    assert_eq!(fx.peer.puts.load(std::sync::atomic::Ordering::Relaxed), 3);
}

/// F23: a panic in a portion task does not stall the feeder for every job.
#[tokio::test(start_paused = true)]
async fn lup_f23_portion_panic_does_not_stall_the_feeder() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(3));
    fx.source.add_folder("g2", "docs", flat_files(3));
    fx.source
        .panic_portion_once
        .store(true, std::sync::atomic::Ordering::Relaxed);
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    let stopped = fx
        .wait_folders(|view| {
            view.jobs
                .iter()
                .any(|job| job.name == "pics" && job.state == UploadFolderJobViewState::Stopped)
                && view
                    .jobs
                    .iter()
                    .any(|job| job.name == "docs" && job.state == UploadFolderJobViewState::Done)
        })
        .await;
    let pics = stopped.jobs.iter().find(|job| job.name == "pics").unwrap();
    fx.control(FolderControlAction::Resume, &[&pics.job_id])
        .await;
    let view = fx
        .wait_folders(|v| {
            v.jobs
                .iter()
                .all(|j| j.state == UploadFolderJobViewState::Done)
        })
        .await;
    assert_eq!(view.jobs.len(), 2);
}

/// F24: a failed restore leaves no committed session; the next start retries.
#[tokio::test(start_paused = true)]
async fn lup_f24_restore_failure_retries_on_next_session() {
    let mut fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(30));
    fx.admit("req-1", &["g1"]).await.unwrap();
    fx.control(FolderControlAction::Pause, &[]).await;
    fx.store.fail_folder_failure_counts(true);
    fx.reopen();
    assert!(fx.service.upload_folders(&fx.sid).await.is_err());
    fx.store.fail_folder_failure_counts(false);
    let view = fx.folders().await;
    assert_eq!(view.jobs.len(), 1, "the job is restored on the retry");
    assert_eq!(view.jobs[0].state, UploadFolderJobViewState::Paused);
}

/// F6: after a restart with `resent` set the end check only compares; the
/// missing file is not sent a second time beyond its one re-send.
#[tokio::test(start_paused = true)]
async fn lup_f6_restart_after_resend_only_compares() {
    let mut fx = LupFixture::new().await;
    let files = flat_files(3);
    fx.peer
        .missing
        .lock()
        .unwrap()
        .insert(files[0].name.clone());
    fx.source.add_folder("g1", "pics", files);
    // 3 originals + 1 re-send: hold the re-send (the 4th PUT).
    let (entered, release) = fx.peer.gate_put(4);
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered.await.unwrap();
    fx.reopen();
    let view = fx
        .wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.files_failed, 1);
    assert_eq!(job.files_done, 2);
    assert_eq!(
        fx.peer.puts.load(std::sync::atomic::Ordering::Relaxed),
        4,
        "originals 3 + one re-send"
    );
    let _ = release.send(());
}

/// LUP-B36: one revision counter per engine session on the folders stream and
/// in every `UploadFolders` answer (snapshot and control).
#[tokio::test(start_paused = true)]
async fn lupb2_30_lup_b36_folders_revision_is_one_consecutive_counter() {
    let fx = LupFixture::new().await;
    let mut events = fx.service.subscribe(&fx.sid).await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(3));
    fx.admit("req-1", &["g1"]).await.unwrap();
    fx.wait_folders(|v| job_of(v, 0).state == UploadFolderJobViewState::Done)
        .await;
    wait_folder_flush().await;
    let view = fx.folders().await;
    let mut revisions = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let TransferEvent::Folders { revision, .. } = event {
            revisions.push(revision);
        }
    }
    assert!(!revisions.is_empty(), "folders events were sent");
    assert_eq!(
        revisions,
        (1..=revisions.len() as u64).collect::<Vec<_>>(),
        "every sent folders change adds exactly one"
    );
    let last = *revisions.last().unwrap();
    // Snapshot after the events carries the last sent revision.
    assert_eq!(fx.folders().await.revision, last);
    assert_eq!(view.revision, last);
    // A control answer carries the revision of the event it caused.
    fx.source.add_folder("g2", "docs", flat_files(400));
    fx.admit("req-2", &["g2"]).await.unwrap();
    fx.wait_folders(|v| {
        v.jobs
            .iter()
            .any(|j| j.name == "docs" && j.state != UploadFolderJobViewState::Done)
    })
    .await;
    let paused = fx.control(FolderControlAction::Pause, &[]).await;
    let mut after = Vec::new();
    let mut saw_pause = false;
    while let Ok(event) = events.try_recv() {
        if let TransferEvent::Folders {
            revision, changed, ..
        } = event
        {
            saw_pause |= changed
                .iter()
                .any(|job| job.name == "docs" && job.state == UploadFolderJobViewState::Paused);
            after.push(revision);
        }
    }
    assert!(saw_pause, "the control emitted the paused job");
    let snapshot = fx.folders().await;
    assert_eq!(paused.revision, snapshot.revision);
    assert!(
        after.iter().all(|revision| *revision <= paused.revision),
        "no event is newer than the control answer"
    );
    assert!(
        after.first().is_some_and(|first| *first == last + 1),
        "the pause is sent as the next revision"
    );
}

/// A little longer than the flush (500 ms): two timers of the same millisecond have no order.
async fn wait_folder_flush() {
    let delay = 550;
    tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
}

#[tokio::test(start_paused = true)]
async fn lupb2_1_prelist_is_reused_for_all_portions() {
    let fx = LupFixture::new().await;
    let files = flat_files(800);
    fx.peer.seed_dir(
        "pics",
        files
            .iter()
            .map(|file| (file.name.clone(), file.size))
            .collect(),
    );
    fx.source.add_folder("g1", "pics", files);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_skipped, 800);
    assert_eq!(fx.peer.probes.load(std::sync::atomic::Ordering::Relaxed), 0);
    assert_eq!(fx.peer.lists.load(std::sync::atomic::Ordering::Relaxed), 2);
}

#[tokio::test(start_paused = true)]
async fn lupb2_11_lupb2_31_resend_and_retry_share_the_task_window() {
    let fx = LupFixture::new().await;
    let files = flat_files(320);
    fx.peer
        .missing
        .lock()
        .unwrap()
        .extend(files.iter().map(|file| file.name.clone()));
    fx.source.add_folder("g1", "pics", files);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let done = fx
        .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&done, 0).files_failed, 320);
    assert_eq!(fx.peer.puts.load(std::sync::atomic::Ordering::Relaxed), 640);
    fx.peer.missing.lock().unwrap().clear();
    let job_id = &job_of(&done, 0).job_id;
    fx.control(FolderControlAction::RetryFailed, &[job_id])
        .await;
    let done = fx
        .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&done, 0).files_done, 320);
    let peak = fx
        .store
        .peak_job_tasks
        .load(std::sync::atomic::Ordering::Relaxed);
    assert!((1..=300).contains(&peak), "store task peak: {peak}");
    let keys = fx.store.observed_job_keys.lock().unwrap();
    assert_eq!(keys.len(), 320);
    assert!(keys.values().all(|per_path| per_path.len() == 1));
    let distinct: std::collections::HashSet<_> = keys.values().flatten().collect();
    assert_eq!(distinct.len(), 320);
    assert!(distinct.iter().all(|key| key.starts_with(job_id.as_str())));
}

#[tokio::test(start_paused = true)]
async fn lupb2_3_lupb2_4_lupb2_17_final_walk_reconciles_source_changes() {
    let fx = LupFixture::new().await;
    let mut files = flat_files(3);
    files[2].rel_dir = "removed".into();
    fx.source.add_folder("g1", "pics", files.clone());
    let (entered, release) = fx.peer.gate_put(3);
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered.await.unwrap();
    let mut changed = files[..2].to_vec();
    changed.push(JobFile {
        rel_dir: String::new(),
        name: "added-behind-cursor.jpg".into(),
        size: 6,
    });
    fx.peer
        .missing
        .lock()
        .unwrap()
        .insert(changed[2].name.clone());
    fx.source.add_folder("g1", "pics", changed);
    release.send(()).unwrap();
    let view = fx
        .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.files_total, Some(3));
    assert_eq!(job.bytes_total, Some(18));
    assert_eq!(
        (job.files_done, job.files_failed, job.bytes_done),
        (2, 1, 12)
    );
    let failed = fx
        .store
        .read_upload_folder_failures("synthetic-a", &job.job_id, None, 10)
        .unwrap();
    assert_eq!(failed[0].relative_path, "added-behind-cursor.jpg");
}

#[tokio::test(start_paused = true)]
async fn lupb2_3_a_definitive_resend_failure_replaces_the_earlier_success() {
    let fx = LupFixture::new().await;
    let files = flat_files(3);
    let missing = files[0].name.clone();
    fx.peer.missing.lock().unwrap().insert(missing.clone());
    fx.source.add_folder("g1", "pics", files);
    let (entered, release) = fx.peer.gate_put(4);
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered.await.unwrap();
    *fx.peer.fail_whole.lock().unwrap() = Some(DomainError::FileFailed);
    release.send(()).unwrap();
    let view = fx
        .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    let job = job_of(&view, 0);
    assert_eq!(
        (job.files_done, job.files_failed, job.bytes_done),
        (2, 1, 12)
    );
    let failed = fx
        .store
        .read_upload_folder_failures("synthetic-a", &job.job_id, None, 10)
        .unwrap();
    assert_eq!(failed[0].relative_path, missing);
    assert_eq!(failed[0].reason.as_deref(), Some("file_failed"));
}

#[tokio::test(start_paused = true)]
async fn lupb2_10_lupb2_23_paused_reader_releases_the_next_job() {
    let fx = LupFixture::new().await;
    let (signal, entered) = tokio::sync::oneshot::channel();
    let (release, wait) = tokio::sync::oneshot::channel();
    *fx.source.portion_gate.lock().unwrap() = Some((signal, wait));
    fx.source.add_folder("g1", "pics", flat_files(1));
    fx.source.add_folder("g2", "docs", flat_files(1));
    let (put_started, finish_put) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    entered.await.unwrap();
    let view = fx.folders().await;
    let first = job_of(&view, 0);
    assert_eq!(first.state, UploadFolderJobViewState::Running);
    assert_eq!(job_of(&view, 1).state, UploadFolderJobViewState::Waiting);
    fx.control(FolderControlAction::Pause, &[&first.job_id])
        .await;
    put_started.await.unwrap();
    let view = fx.folders().await;
    assert_eq!(job_of(&view, 0).state, UploadFolderJobViewState::Paused);
    assert_eq!(job_of(&view, 1).state, UploadFolderJobViewState::Running);
    let _ = release.send(());
    finish_put.send(()).unwrap();
    let view = fx
        .wait_folders(|view| job_of(view, 1).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_done, 0);
    assert_eq!(job_of(&view, 1).files_done, 1);
}

#[tokio::test(start_paused = true)]
async fn lupb2_7_lupb2_16_restarted_source_unavailable_stops_and_resumes_durably() {
    use std::sync::atomic::Ordering::Relaxed;
    let mut fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(1));
    let (entered, release) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered.await.unwrap();
    fx.source.fingerprint_unreadable.store(true, Relaxed);
    fx.reopen_after_crash();
    let _ = release.send(());
    let stopped = fx
        .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Stopped)
        .await;
    assert_eq!(
        job_of(&stopped, 0).reason.as_deref(),
        Some("source_unreadable")
    );
    assert_eq!(job_of(&stopped, 0).files_failed, 0);
    fx.source.fingerprint_unreadable.store(false, Relaxed);
    fx.control(FolderControlAction::Resume, &[]).await;
    let saved = fx.store.load_upload_folder_jobs("synthetic-a").unwrap();
    assert_ne!(
        saved[0].state,
        mypikpak_domain::transfers::UploadFolderJobState::Stopped
    );
    let done = fx
        .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&done, 0).files_done, 1);
}

#[tokio::test(start_paused = true)]
async fn lupb2_18_lupb2_19_cancel_all_removes_stopped_and_recovers_a_running_cancel() {
    let mut fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(1));
    fx.source.add_folder("g2", "docs", flat_files(3));
    *fx.source.portion_error.lock().unwrap() = Some(DomainError::SourceUnreadable);
    let (entered, release) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    entered.await.unwrap();
    let waiting = fx.folders().await;
    assert_eq!(job_of(&waiting, 0).state, UploadFolderJobViewState::Stopped);
    fx.control(FolderControlAction::Cancel, &[]).await;
    let jobs = fx.store.load_upload_folder_jobs("synthetic-a").unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].reason.as_deref(), Some("cancelled"));
    fx.reopen_after_crash();
    let _ = release.send(());
    fx.wait_folders(|view| view.jobs.is_empty()).await;
    assert!(
        fx.store
            .load_upload_folder_job_tasks("synthetic-a")
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn lupb2_26_deferred_file_limit_is_shared_by_the_drop() {
    let fx = LupFixture::new().await;
    fx.service.set_max_concurrent(1).await.unwrap();
    let limit = mypikpak_domain::limits::UPLOAD_JOB_MAX_FILES as u64;
    for (grant, name) in [("g1", "pics"), ("g2", "docs")] {
        fx.source.add_folder(grant, name, flat_files(1));
        fx.source.set_count_done(grant, false);
    }
    let (entered, release) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    entered.await.unwrap();
    fx.service.folder_scan_progress("g2".into(), 2, 12, true);
    fx.wait_folders(|view| job_of(view, 1).files_total == Some(2))
        .await;
    fx.service
        .folder_scan_progress("g1".into(), limit - 1, 6, true);
    let view = fx
        .wait_folders(|view| job_of(view, 1).state == UploadFolderJobViewState::Stopped)
        .await;
    assert_eq!(job_of(&view, 1).reason.as_deref(), Some("folder_too_large"));
    assert_eq!(job_of(&view, 0).files_total, Some(limit - 1));
    let _ = release.send(());
}

#[tokio::test(start_paused = true)]
async fn lupb2_8_failed_settle_survives_a_second_storage_failure() {
    use std::sync::atomic::Ordering::Relaxed;
    let fx = LupFixture::new().await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(1));
    let (entered, release) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered.await.unwrap();
    fx.store.fail_next_folder_complete();
    fx.store.fail_upload_saves(true);
    release.send(()).unwrap();
    let view = fx
        .wait_folders(|view| job_of(view, 0).reason.as_deref() == Some("storage_failed"))
        .await;
    assert_eq!(job_of(&view, 0).files_done, 0);
    assert_eq!(
        fx.store
            .load_upload_folder_job_tasks("synthetic-a")
            .unwrap()
            .len(),
        1
    );
    fx.store.fail_upload_saves(false);
    fx.control(FolderControlAction::Resume, &[]).await;
    let view = fx
        .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_done, 1);
    assert_eq!(fx.peer.puts.load(Relaxed), 1);
    assert!(
        fx.store
            .load_upload_folder_job_tasks("synthetic-a")
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn lupb2_9_lupb2_20_lupb2_22_target_stop_parks_queue_and_recreation_leaves_actor_free() {
    use std::sync::atomic::Ordering::Relaxed;
    let fx = LupFixture::new().await;
    fx.service.set_max_concurrent(1).await.unwrap();
    let (_baseline, mut terminal) = fx.service.observe_terminal().await.unwrap();
    fx.drive.add("old", "cloud", None);
    fx.source.add_folder("g1", "pics", flat_files(8));
    fx.peer.target_gone.store(true, Relaxed);
    fx.service
        .enqueue_upload(
            &fx.sid,
            mypikpak_core::transfers::UploadInput {
                request_id: "req-1".into(),
                grants: vec![mypikpak_domain::transfers::SourceGrantId("g1".into())],
                target: Some(mypikpak_domain::drive::EntryId("old".into())),
            },
        )
        .await
        .unwrap();
    let stopped = fx
        .wait_folders(|view| job_of(view, 0).reason.as_deref() == Some("target_deleted"))
        .await;
    assert_eq!(fx.peer.probes.load(Relaxed), 1);
    let waiting = terminal.try_recv().unwrap();
    assert_eq!(waiting.task_id, "req-1");
    assert_eq!(waiting.kind, NotificationKind::TaskFailed);
    assert!(
        terminal.try_recv().is_err(),
        "one report until the user continues"
    );
    let (signal, entered) = tokio::sync::oneshot::channel();
    let (release, wait) = tokio::sync::oneshot::channel();
    *fx.drive.create_gate.lock().unwrap() = Some((signal, wait));
    fx.peer.target_gone.store(false, Relaxed);
    fx.control(FolderControlAction::Resume, &[&job_of(&stopped, 0).job_id])
        .await;
    entered.await.unwrap();
    assert_eq!(
        job_of(&fx.folders().await, 0).state,
        UploadFolderJobViewState::Stopped
    );
    assert_eq!(fx.peer.probes.load(Relaxed), 1);
    release.send(()).unwrap();
    let done = fx
        .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&done, 0).files_done, 8);
    assert_eq!(
        terminal.try_recv().unwrap().kind,
        NotificationKind::TaskCompleted
    );
    assert!(terminal.try_recv().is_err());
    assert_eq!(job_of(&done, 0).files_failed, 0);
}

/// LUPB2-20: everything left has stopped is reported once per waiting, again
/// after the user continued, and the end of the drop once.
#[tokio::test(start_paused = true)]
async fn lupb2_20_a_waiting_drop_is_reported_again_after_the_user_continued() {
    let fx = LupFixture::new().await;
    let (_baseline, mut terminal) = fx.service.observe_terminal().await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(2));
    *fx.source.portion_error.lock().unwrap() = Some(DomainError::SourceUnreadable);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let mut last_revision = 0;
    for again in [true, false] {
        fx.wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Stopped)
            .await;
        let event = terminal.try_recv().unwrap();
        assert_eq!(event.task_id, "req-1");
        assert_eq!(event.kind, NotificationKind::TaskFailed);
        assert!(event.revision > last_revision);
        last_revision = event.revision;
        assert!(terminal.try_recv().is_err(), "once per waiting");
        if again {
            *fx.source.portion_error.lock().unwrap() = Some(DomainError::SourceUnreadable);
        }
        fx.control(FolderControlAction::Resume, &[]).await;
    }
    fx.wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    let event = terminal.try_recv().unwrap();
    assert_eq!(event.task_id, "req-1");
    assert_eq!(event.kind, NotificationKind::TaskCompleted);
    assert!(event.revision > last_revision);
    assert!(terminal.try_recv().is_err(), "once per drop");
}

#[tokio::test(start_paused = true)]
async fn lupb2_15_lupb2_24_replay_reports_real_failures_and_parent_deleted_rejects_retry() {
    use mypikpak_domain::transfers::{SourceGrantId, UploadFolderJobState};
    let mut fx = LupFixture::new().await;
    let files = flat_files(2);
    fx.peer
        .missing
        .lock()
        .unwrap()
        .insert(files[0].name.clone());
    fx.source.add_folder("g1", "pics", files);
    fx.admit("req-1", &["g1"]).await.unwrap();
    let view = fx
        .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    let job_id = job_of(&view, 0).job_id.clone();
    let replay = fx
        .service
        .enqueue_upload_with_folders(
            &fx.sid,
            mypikpak_core::transfers::UploadInput {
                request_id: "req-1".into(),
                grants: vec![SourceGrantId("g1".into())],
                target: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(replay.folders[0].files_failed, 1);
    assert_eq!(replay.admission.items[0].candidate.source_grant_id.0, "g1");
    fx.store
        .set_upload_folder_job_state(
            "synthetic-a",
            &job_id,
            UploadFolderJobState::Stopped,
            Some("target_parent_deleted"),
            None,
        )
        .unwrap();
    fx.reopen();
    let after = fx
        .control(FolderControlAction::RetryFailed, &[&job_id])
        .await;
    assert_eq!(
        job_of(&after, 0).reason.as_deref(),
        Some("target_parent_deleted")
    );
    assert_eq!(job_of(&after, 0).files_failed, 1);
    assert!(
        fx.store
            .load_upload_folder_pending("synthetic-a", &job_id, 150)
            .unwrap()
            .is_empty()
    );
}

/// LUPB3-1: the end check that was running when the user pressed 「重试」 knows
/// nothing of the marked file.
#[tokio::test(start_paused = true)]
async fn lupb3_1_retry_during_the_end_check_sends_every_marked_file() {
    use std::sync::atomic::Ordering::Relaxed;
    // With and without a file which that check wants to send again.
    for (lost, puts) in [(false, 4), (true, 5)] {
        let fx = LupFixture::new().await;
        let files = flat_files(3);
        refuse(&fx, [files[0].clone()]);
        if lost {
            fx.peer
                .missing
                .lock()
                .unwrap()
                .insert(files[1].name.clone());
        }
        fx.source.add_folder("g1", "pics", files);
        let (checking, finish_check) = fx.peer.gate_list(2);
        fx.admit("req-1", &["g1"]).await.unwrap();
        checking.await.unwrap();
        let view = fx.folders().await;
        let job = job_of(&view, 0);
        assert_eq!((job.files_done, job.files_failed), (2, 1));
        fx.peer.refused.lock().unwrap().clear();
        fx.peer.missing.lock().unwrap().clear();
        fx.control(FolderControlAction::RetryFailed, &[&job.job_id])
            .await;
        let _ = finish_check.send(());
        let view = fx
            .wait_folders(|view| {
                matches!(
                    job_of(view, 0).state,
                    UploadFolderJobViewState::Stopped | UploadFolderJobViewState::Done
                )
            })
            .await;
        let job = job_of(&view, 0);
        assert_eq!(job.state, UploadFolderJobViewState::Done, "lost {lost}");
        assert_eq!(
            (job.files_done, job.files_failed, job.bytes_done),
            (3, 0, 18)
        );
        assert_eq!(fx.peer.puts.load(Relaxed), puts);
        assert_eq!(fx.peer.tree.lock().unwrap()["pics"].len(), 3);
    }
}

/// LUPB3-1: the last portion found no marked file, then the user pressed
/// 「重试」. In real time: the gate holds a store thread, which stops a paused clock.
#[tokio::test]
async fn lupb3_1_retry_during_the_last_portion_sends_every_marked_file() {
    let fx = LupFixture::new().await;
    let files = flat_files(2);
    refuse(&fx, [files[0].clone()]);
    fx.source.add_folder("g1", "pics", files);
    let (reading, finish_read) = fx.store.gate_pending_read();
    fx.admit("req-1", &["g1"]).await.unwrap();
    reading.await.unwrap();
    let view = fx
        .wait_folders(|view| {
            let job = job_of(view, 0);
            (job.files_done, job.files_failed) == (1, 1)
        })
        .await;
    fx.peer.refused.lock().unwrap().clear();
    fx.control(
        FolderControlAction::RetryFailed,
        &[&job_of(&view, 0).job_id],
    )
    .await;
    finish_read.send(()).unwrap();
    let view = fx
        .wait_folders(|view| {
            matches!(
                job_of(view, 0).state,
                UploadFolderJobViewState::Stopped | UploadFolderJobViewState::Done
            )
        })
        .await;
    let job = job_of(&view, 0);
    assert_eq!(job.state, UploadFolderJobViewState::Done);
    assert_eq!((job.files_done, job.files_failed), (2, 0));
    assert_eq!(fx.peer.puts.load(std::sync::atomic::Ordering::Relaxed), 3);
    assert_eq!(fx.peer.tree.lock().unwrap()["pics"].len(), 2);
}

/// LUPB3-3: a count that failed leaves the job counting without a total. The
/// feeder names the reason, or the comparison at the end brings the totals.
#[tokio::test(start_paused = true)]
async fn lupb3_3_a_failed_count_is_no_total() {
    for readable in [false, true] {
        let fx = LupFixture::new().await;
        fx.source.add_folder("g1", "pics", flat_files(3));
        fx.source.set_count_done("g1", false);
        if !readable {
            *fx.source.portion_error.lock().unwrap() = Some(DomainError::SourceUnreadable);
        }
        let (_entered, release) = fx.peer.gate_put(1);
        fx.admit("req-1", &["g1"]).await.unwrap();
        // The count saw one file, then failed: no `done` follows.
        fx.service.folder_scan_progress("g1".into(), 1, 6, false);
        assert_eq!(job_of(&fx.folders().await, 0).files_total, None);
        let _ = release.send(());
        let view = fx
            .wait_folders(|view| {
                matches!(
                    job_of(view, 0).state,
                    UploadFolderJobViewState::Stopped | UploadFolderJobViewState::Done
                )
            })
            .await;
        let job = job_of(&view, 0);
        if readable {
            assert_eq!(job.state, UploadFolderJobViewState::Done);
            assert_eq!((job.files_total, job.bytes_total), (Some(3), Some(18)));
            assert_eq!(job.files_done, 3);
        } else {
            assert_eq!(job.reason.as_deref(), Some("source_unreadable"));
            assert_eq!((job.files_total, job.bytes_total), (None, None));
        }
    }
}

/// LUPB3-3: the comparison ended the job before its count failed; it stays done.
#[tokio::test(start_paused = true)]
async fn lupb3_3_a_count_that_fails_after_the_end_changes_nothing() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(2));
    fx.source.set_count_done("g1", false);
    let (_entered, finish_put) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    // 「继续」 of a job without a total counts again in core.
    fx.control(FolderControlAction::Pause, &[]).await;
    let (signal, counting) = tokio::sync::oneshot::channel();
    let (fail_count, wait) = tokio::sync::oneshot::channel();
    *fx.source.count_gate.lock().unwrap() = Some((signal, wait));
    fx.control(FolderControlAction::Resume, &[]).await;
    counting.await.unwrap();
    let _ = finish_put.send(());
    fx.wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    fail_count.send(()).unwrap();
    wait_folder_flush().await;
    let view = fx.folders().await;
    let job = job_of(&view, 0);
    assert_eq!(job.state, UploadFolderJobViewState::Done);
    assert_eq!((job.files_done, job.files_total), (2, Some(2)));
}

/// LUP-B17: the filling folder is listed at most every 10 s while files land
/// and once more after the last of them; no file asks the drive anything.
#[tokio::test(start_paused = true)]
async fn lupb2_33_a_filling_folder_costs_one_list_per_ten_seconds_and_no_drive_request() {
    use std::sync::atomic::Ordering::Relaxed;
    let clock = TestClock::manual();
    let fx = LupFixture::with_clock(clock.clone()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.drive.add("parent-1", "cloud", None);
    fx.drive.add("target-1", "holiday", Some("parent-1"));
    fx.source.add_folder("g1", "pics", flat_files(4));
    let (second, release_second) = fx.peer.gate_put(2);
    fx.service
        .enqueue_upload(
            &fx.sid,
            mypikpak_core::transfers::UploadInput {
                request_id: "req-1".into(),
                grants: vec![mypikpak_domain::transfers::SourceGrantId("g1".into())],
                target: Some(mypikpak_domain::drive::EntryId("target-1".into())),
            },
        )
        .await
        .unwrap();
    let admission = fx.drive.requests.load(Relaxed);
    assert_eq!(admission, 2, "the label and the parent of the target");
    second.await.unwrap();
    assert_eq!(fx.notifies.load(Relaxed), 1, "the first file");
    let (third, release_third) = fx.peer.gate_put(3);
    release_second.send(()).unwrap();
    third.await.unwrap();
    assert_eq!(fx.notifies.load(Relaxed), 1, "within the 10 s");
    clock.advance(10_000);
    let (fourth, release_fourth) = fx.peer.gate_put(4);
    release_third.send(()).unwrap();
    fourth.await.unwrap();
    assert_eq!(fx.notifies.load(Relaxed), 2, "10 s later");
    release_fourth.send(()).unwrap();
    fx.wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(fx.notifies.load(Relaxed), 2, "the end waits for its 10 s");
    clock.advance(10_000);
    let wait = std::time::Duration::from_secs(11);
    tokio::time::sleep(wait).await;
    assert_eq!(fx.notifies.load(Relaxed), 3, "the last file is listed");
    tokio::time::sleep(wait).await;
    assert_eq!(fx.notifies.load(Relaxed), 3);
    assert_eq!(fx.drive.requests.load(Relaxed), admission);
}

/// 「重试」 on a job that stopped because a result could not be stored saves that
/// result first; the landed file is not sent again.
#[tokio::test(start_paused = true)]
async fn lupb3_retry_saves_a_result_that_could_not_be_stored() {
    use std::sync::atomic::Ordering::Relaxed;
    let fx = LupFixture::new().await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(2));
    *fx.peer.fail_whole.lock().unwrap() = Some(mypikpak_domain::error::DomainError::FileFailed);
    let (entered, release) = fx.peer.gate_put(2);
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered.await.unwrap();
    fx.store.fail_next_folder_complete();
    fx.store.fail_upload_saves(true);
    release.send(()).unwrap();
    let view = fx
        .wait_folders(|view| job_of(view, 0).reason.as_deref() == Some("storage_failed"))
        .await;
    assert_eq!(job_of(&view, 0).files_failed, 1);
    fx.store.fail_upload_saves(false);
    let job_id = job_of(&view, 0).job_id.clone();
    fx.control(FolderControlAction::RetryFailed, &[&job_id])
        .await;
    let view = fx
        .wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(job_of(&view, 0).files_done, 2);
    assert_eq!(job_of(&view, 0).files_failed, 0);
    // One failed, one landed, and only the failed one again.
    assert_eq!(fx.peer.puts.load(Relaxed), 3);
}

/// LUPB4-1: cancelling a drop before completion emits no terminal event.
#[tokio::test(start_paused = true)]
async fn lupb4_1_cancel_before_end_emits_no_terminal_event() {
    let fx = LupFixture::new().await;
    let (_baseline, mut terminal) = fx.service.observe_terminal().await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(2));
    let (entered, release) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered.await.unwrap();
    fx.control(FolderControlAction::Cancel, &[]).await;
    let _ = release.send(());
    fx.wait_folders(|view| view.jobs.is_empty()).await;
    assert!(
        terminal.try_recv().is_err(),
        "cancelled drop emits no terminal event"
    );
}

/// LUPB4-1: a finished drop restored after restart is not reported again on remove.
#[tokio::test(start_paused = true)]
async fn lupb4_1_reopened_finished_drop_remove_emits_no_terminal_event() {
    let mut fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(2));
    fx.admit("req-1", &["g1"]).await.unwrap();
    fx.wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    fx.reopen();
    let (_baseline, mut terminal) = fx.service.observe_terminal().await.unwrap();
    let view = fx.folders().await;
    assert_eq!(job_of(&view, 0).state, UploadFolderJobViewState::Done);
    fx.control(FolderControlAction::Remove, &[]).await;
    fx.wait_folders(|view| view.jobs.is_empty()).await;
    assert!(
        terminal.try_recv().is_err(),
        "removing a restored finished drop emits no terminal event"
    );
}

/// LUPB4-1: a drop with one done job and one cancelled job emits completed once.
#[tokio::test(start_paused = true)]
async fn lupb4_1_two_jobs_one_done_and_one_cancelled_emits_completed_once() {
    let fx = LupFixture::new().await;
    fx.service.set_max_concurrent(1).await.unwrap();
    let (_baseline, mut terminal) = fx.service.observe_terminal().await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(2));
    fx.source.add_folder("g2", "docs", flat_files(2));
    let (entered, release) = fx.peer.gate_put(3);
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    entered.await.unwrap();
    let view = fx
        .wait_folders(|view| {
            view.jobs
                .iter()
                .any(|job| job.name == "pics" && job.state == UploadFolderJobViewState::Done)
                && view
                    .jobs
                    .iter()
                    .any(|job| job.name == "docs" && job.state != UploadFolderJobViewState::Done)
        })
        .await;
    assert!(
        terminal.try_recv().is_err(),
        "drop has not ended while the second job is still running"
    );
    let docs_id = view
        .jobs
        .iter()
        .find(|job| job.name == "docs")
        .unwrap()
        .job_id
        .clone();
    fx.control(FolderControlAction::Cancel, &[&docs_id]).await;
    let _ = release.send(());
    fx.wait_folders(|view| view.jobs.len() == 1).await;
    let event = terminal.try_recv().unwrap();
    assert_eq!(event.task_id, "req-1");
    assert_eq!(event.kind, NotificationKind::TaskCompleted);
    assert!(terminal.try_recv().is_err(), "completed emitted once");
}

/// LUPB4-2: resuming `folder_too_large` re-arms the waiting-drop notice when it exceeds the limit again.
#[tokio::test(start_paused = true)]
async fn lupb4_2_folder_too_large_resume_notifies_again() {
    let fx = LupFixture::new().await;
    let (_baseline, mut terminal) = fx.service.observe_terminal().await.unwrap();
    let limit = mypikpak_domain::limits::UPLOAD_JOB_MAX_FILES as u64;
    let (signal, entered) = tokio::sync::oneshot::channel();
    let (release, wait) = tokio::sync::oneshot::channel();
    *fx.source.portion_gate.lock().unwrap() = Some((signal, wait));
    fx.source.add_folder("g1", "pics", flat_files(1));
    fx.source.set_count_done("g1", false);
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered.await.unwrap();
    fx.service
        .folder_scan_progress("g1".into(), limit + 1, 6, true);
    let stopped = fx
        .wait_folders(|view| {
            job_of(view, 0).state == UploadFolderJobViewState::Stopped
                && job_of(view, 0).reason.as_deref() == Some("folder_too_large")
        })
        .await;
    let _ = release.send(());
    let first = terminal.try_recv().unwrap();
    assert_eq!(first.task_id, "req-1");
    assert_eq!(first.kind, NotificationKind::TaskFailed);
    assert!(terminal.try_recv().is_err());

    let job_id = job_of(&stopped, 0).job_id.clone();
    *fx.source.count_override.lock().unwrap() = Some(limit + 1);
    fx.control(FolderControlAction::Resume, &[&job_id]).await;
    let second = tokio::time::timeout(std::time::Duration::from_secs(5), terminal.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second.task_id, "req-1");
    assert_eq!(second.kind, NotificationKind::TaskFailed);
    assert!(second.revision > first.revision);
    assert!(terminal.try_recv().is_err());
}

/// LUPB4-2: resuming `target_deleted` whose recreate fails notifies again.
#[tokio::test(start_paused = true)]
async fn lupb4_2_target_deleted_failed_recreate_notifies_again() {
    use std::sync::atomic::Ordering::Relaxed;
    let fx = LupFixture::new().await;
    fx.service.set_max_concurrent(1).await.unwrap();
    let (_baseline, mut terminal) = fx.service.observe_terminal().await.unwrap();
    fx.drive.add("old", "cloud", None);
    fx.source.add_folder("g1", "pics", flat_files(2));
    fx.peer.target_gone.store(true, Relaxed);
    fx.service
        .enqueue_upload(
            &fx.sid,
            mypikpak_core::transfers::UploadInput {
                request_id: "req-1".into(),
                grants: vec![mypikpak_domain::transfers::SourceGrantId("g1".into())],
                target: Some(mypikpak_domain::drive::EntryId("old".into())),
            },
        )
        .await
        .unwrap();
    let stopped = fx
        .wait_folders(|view| job_of(view, 0).reason.as_deref() == Some("target_deleted"))
        .await;
    let first = terminal.try_recv().unwrap();
    assert_eq!(first.task_id, "req-1");
    assert_eq!(first.kind, NotificationKind::TaskFailed);
    assert!(terminal.try_recv().is_err());

    let job_id = job_of(&stopped, 0).job_id.clone();
    *fx.drive.fail_create.lock().unwrap() = Some(DomainError::NetworkFailed);
    fx.control(FolderControlAction::Resume, &[&job_id]).await;
    let second = tokio::time::timeout(std::time::Duration::from_secs(5), terminal.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second.task_id, "req-1");
    assert_eq!(second.kind, NotificationKind::TaskFailed);
    assert!(second.revision > first.revision);
    assert!(terminal.try_recv().is_err());
    let view = fx.folders().await;
    assert_eq!(job_of(&view, 0).state, UploadFolderJobViewState::Stopped);
    assert_eq!(job_of(&view, 0).reason.as_deref(), Some("target_deleted"));
}

/// LUPB4-3: with a clock starting at 0, a job ending within 10 s notifies on
/// its first file and once more after its last file when the throttle expires.
#[tokio::test(start_paused = true)]
async fn lupb4_3_clock_at_zero_notifies_and_lists_after_last_file() {
    use std::sync::atomic::Ordering::Relaxed;
    let clock = TestClock::manual_at(0);
    let fx = LupFixture::with_clock(clock.clone()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(2));
    let (second, release_second) = fx.peer.gate_put(2);
    fx.admit("req-1", &["g1"]).await.unwrap();
    second.await.unwrap();
    assert_eq!(fx.notifies.load(Relaxed), 1, "first file notifies at t=0");
    clock.advance(2_000);
    release_second.send(()).unwrap();
    fx.wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    assert_eq!(
        fx.notifies.load(Relaxed),
        1,
        "within 10 s the end list waits for the remaining throttle"
    );
    clock.advance(8_000);
    tokio::time::sleep(std::time::Duration::from_secs(9)).await;
    assert_eq!(
        fx.notifies.load(Relaxed),
        2,
        "the end list fires after the last file"
    );
    clock.advance(11_000);
    tokio::time::sleep(std::time::Duration::from_secs(11)).await;
    assert_eq!(fx.notifies.load(Relaxed), 2);
    assert_eq!(fx.peer.lists.load(Relaxed), 2);
}

/// LUPB4-5: `RetryFailed` skips `target_deleted`, `target_parent_deleted` and `cancelled`.
#[tokio::test(start_paused = true)]
async fn lupb4_5_retry_failed_skips_target_deleted_parent_deleted_and_cancelled() {
    use std::sync::atomic::Ordering::Relaxed;
    let fx = LupFixture::new().await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.drive.add("parent-1", "root", None);
    fx.drive.add("target-1", "cloud", Some("parent-1"));
    let files = flat_files(3);
    refuse(&fx, [files[0].clone()]);
    fx.source.add_folder("g1", "pics", files);
    let (first_put, release_first) = fx.peer.gate_put(1);
    fx.service
        .enqueue_upload(
            &fx.sid,
            mypikpak_core::transfers::UploadInput {
                request_id: "req-1".into(),
                grants: vec![mypikpak_domain::transfers::SourceGrantId("g1".into())],
                target: Some(mypikpak_domain::drive::EntryId("target-1".into())),
            },
        )
        .await
        .unwrap();
    first_put.await.unwrap();
    fx.peer.target_gone.store(true, Relaxed);
    fx.drive.deleted.lock().unwrap().insert("target-1".into());
    release_first.send(()).unwrap();
    let stopped = fx
        .wait_folders(|view| {
            job_of(view, 0).state == UploadFolderJobViewState::Stopped
                && job_of(view, 0).reason.as_deref() == Some("target_deleted")
        })
        .await;
    let job_id = job_of(&stopped, 0).job_id.clone();
    assert_eq!(job_of(&stopped, 0).files_failed, 1);

    let probes_before = fx.peer.probes.load(Relaxed);
    fx.control(FolderControlAction::RetryFailed, &[&job_id])
        .await;
    fx.control(FolderControlAction::RetryFailed, &[]).await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let view = fx.folders().await;
    assert_eq!(job_of(&view, 0).state, UploadFolderJobViewState::Stopped);
    assert_eq!(job_of(&view, 0).reason.as_deref(), Some("target_deleted"));
    assert_eq!(job_of(&view, 0).files_failed, 1);
    assert_eq!(fx.peer.probes.load(Relaxed), probes_before);
    assert!(
        fx.store
            .load_upload_folder_pending("synthetic-a", &job_id, 150)
            .unwrap()
            .is_empty()
    );

    // Move the same job to `target_parent_deleted` and verify `RetryFailed` leaves it untouched.
    fx.drive.deleted.lock().unwrap().insert("parent-1".into());
    fx.peer.target_gone.store(false, Relaxed);
    fx.control(FolderControlAction::Resume, &[&job_id]).await;
    fx.wait_folders(|view| job_of(view, 0).reason.as_deref() == Some("target_parent_deleted"))
        .await;
    let probes_before = fx.peer.probes.load(Relaxed);
    fx.control(FolderControlAction::RetryFailed, &[&job_id])
        .await;
    fx.control(FolderControlAction::RetryFailed, &[]).await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let view = fx.folders().await;
    assert_eq!(job_of(&view, 0).state, UploadFolderJobViewState::Stopped);
    assert_eq!(
        job_of(&view, 0).reason.as_deref(),
        Some("target_parent_deleted")
    );
    assert_eq!(job_of(&view, 0).files_failed, 1);
    assert_eq!(fx.peer.probes.load(Relaxed), probes_before);
    assert!(
        fx.store
            .load_upload_folder_pending("synthetic-a", &job_id, 150)
            .unwrap()
            .is_empty()
    );

    // A `cancelled` job with a failed file and a draining running file also ignores `RetryFailed`.
    let fx2 = LupFixture::new().await;
    fx2.service.set_max_concurrent(1).await.unwrap();
    let files = flat_files(2);
    refuse(&fx2, [files[0].clone()]);
    fx2.source.add_folder("g1", "pics", files);
    let (second_put, release_second) = fx2.peer.gate_put(2);
    fx2.admit("req-2", &["g1"]).await.unwrap();
    second_put.await.unwrap();
    let view = fx2.folders().await;
    let job_id = job_of(&view, 0).job_id.clone();
    assert_eq!(job_of(&view, 0).files_failed, 1);
    fx2.control(FolderControlAction::Cancel, &[&job_id]).await;
    let probes_before = fx2.peer.probes.load(Relaxed);
    fx2.control(FolderControlAction::RetryFailed, &[&job_id])
        .await;
    fx2.control(FolderControlAction::RetryFailed, &[]).await;
    let saved = fx2.store.load_upload_folder_jobs("synthetic-a").unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].reason.as_deref(), Some("cancelled"));
    assert_eq!(fx2.peer.probes.load(Relaxed), probes_before);
    assert!(
        fx2.store
            .load_upload_folder_pending("synthetic-a", &job_id, 150)
            .unwrap()
            .is_empty()
    );
    let _ = release_second.send(());
    fx2.wait_folders(|view| view.jobs.is_empty()).await;
}

/// LUPB4-4: a list that waits for its 10 s is dropped when the user signs out.
#[tokio::test(start_paused = true)]
async fn lupb4_4_a_waiting_list_ends_with_the_session() {
    use std::sync::atomic::Ordering::Relaxed;
    let clock = TestClock::manual();
    let fx = LupFixture::with_clock(clock.clone()).await;
    fx.source.add_folder("g1", "pics", flat_files(2));
    fx.admit("req-1", &["g1"]).await.unwrap();
    fx.wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    let listed = fx.notifies.load(Relaxed);
    assert_eq!(listed, 1, "the end waits for its 10 s");
    fx.fixture.logout(&fx.sid).await;
    clock.advance(10_000);
    tokio::time::sleep(std::time::Duration::from_secs(11)).await;
    assert_eq!(fx.notifies.load(Relaxed), listed);
}

/// LUPUI2-2: explicit `Remove` deletes a finished job with failed files and its
/// stored failure paths, while empty-ids `Remove` still keeps failed jobs.
#[tokio::test(start_paused = true)]
async fn lupui2_2_remove_with_explicit_id_deletes_failed_done_job_and_paths() {
    let fx = LupFixture::new().await;
    fx.source.add_folder("g1", "pics", flat_files(2));
    let mut files = flat_files(2);
    files[0].name = "missing-from-docs.jpg".into();
    fx.peer
        .missing
        .lock()
        .unwrap()
        .insert(files[0].name.clone());
    fx.source.add_folder("g2", "docs", files);
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    let done = fx
        .wait_folders(|view| {
            view.jobs
                .iter()
                .all(|job| job.state == UploadFolderJobViewState::Done)
        })
        .await;
    let docs_id = done
        .jobs
        .iter()
        .find(|job| job.name == "docs")
        .unwrap()
        .job_id
        .clone();
    assert_eq!(
        fx.store
            .count_upload_folder_failures("synthetic-a", &docs_id)
            .unwrap(),
        1
    );
    assert!(
        !fx.store
            .read_upload_folder_failures("synthetic-a", &docs_id, None, 10)
            .unwrap()
            .is_empty()
    );

    let after_all = fx.control(FolderControlAction::Remove, &[]).await;
    assert_eq!(after_all.jobs.len(), 1);
    assert_eq!(after_all.jobs[0].job_id, docs_id);

    let after_one = fx.control(FolderControlAction::Remove, &[&docs_id]).await;
    assert!(after_one.jobs.is_empty());
    assert_eq!(
        fx.store
            .count_upload_folder_failures("synthetic-a", &docs_id)
            .unwrap(),
        0
    );
    assert!(
        fx.store
            .read_upload_folder_failures("synthetic-a", &docs_id, None, 10)
            .unwrap()
            .is_empty()
    );
}

/// LUPUI2-4: `folder_scan` events do not advance the task revision, so task
/// deltas before and after scans remain contiguous.
#[tokio::test(start_paused = true)]
async fn lupui2_4_folder_scan_leaves_task_revision_unchanged() {
    let fx = LupFixture::new().await;
    let mut rx = fx.service.subscribe(&fx.sid).await.unwrap();
    let r0 = match rx.recv().await.unwrap() {
        TransferEvent::Snapshot(snapshot) => snapshot.revision,
        other => panic!("expected initial snapshot, got {other:?}"),
    };
    fx.service.folder_scan_progress("g1".into(), 10, 60, false);
    fx.service.folder_scan_progress("g1".into(), 20, 120, true);
    for expected in [(10, 60, false), (20, 120, true)] {
        match rx.recv().await.unwrap() {
            TransferEvent::FolderScan {
                revision,
                grant_id,
                files,
                bytes,
                done,
                ..
            } => {
                assert_eq!(revision, r0);
                assert_eq!(grant_id, "g1");
                assert_eq!((files, bytes, done), expected);
            }
            other => panic!("expected folder_scan, got {other:?}"),
        }
    }
    assert_eq!(fx.service.snapshot(&fx.sid).await.unwrap().revision, r0);
    fx.admit("req-loose", &["loose-1"]).await.unwrap();
    loop {
        match rx.recv().await.unwrap() {
            TransferEvent::Delta { revision, .. } => {
                assert_eq!(revision, r0 + 1);
                break;
            }
            TransferEvent::Folders { .. } | TransferEvent::Pace { .. } => {}
            other => panic!("unexpected event before task delta: {other:?}"),
        }
    }
}

fn set_files(dirs: impl IntoIterator<Item = String>) -> Vec<JobFile> {
    dirs.into_iter()
        .map(|rel_dir| JobFile {
            name: format!("{rel_dir}.jpg"),
            rel_dir,
            size: 6,
        })
        .collect()
}

/// LIB-B68: the end check gives each complete list to the index, the folder of
/// the job first, and asks the server for none of them twice.
#[tokio::test(start_paused = true)]
async fn lib_b68_the_end_check_hands_over_each_folder_without_another_list() {
    use std::sync::atomic::Ordering::Relaxed;
    let clock = TestClock::manual_at(0);
    let fx = LupFixture::with_clock(clock.clone()).await;
    let mut files = flat_files(2);
    files.extend(set_files((0..300).map(|index| format!("set-{index:03}"))));
    fx.source.add_folder("g1", "pics", files);
    fx.admit("req-1", &["g1"]).await.unwrap();
    fx.wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    let listings = fx.index.listings.lock().unwrap().clone();
    assert_eq!(listings.len(), 301);
    assert_eq!(
        listings[0],
        ("pics".to_owned(), 2),
        "the parent comes first"
    );
    assert!(
        listings[1..]
            .iter()
            .all(|(dir, rows)| dir.starts_with("pics/set-") && *rows == 1)
    );
    // 301 lists before the first file of a folder, 301 at the end.
    assert!(fx.peer.lists.load(Relaxed) <= 602);
    clock.advance(11_000);
    tokio::time::sleep(std::time::Duration::from_secs(11)).await;
    assert_eq!(
        fx.index.job_ends.load(Relaxed),
        1,
        "the target is listed for the row of the job's folder"
    );
}

/// LIB-B68: a folder that is not there is no listing, nor is a failed list.
#[tokio::test(start_paused = true)]
async fn lib_b68_a_missing_or_failed_list_is_not_handed_over() {
    use std::sync::atomic::Ordering::Relaxed;
    let fx = LupFixture::new().await;
    fx.peer.missing.lock().unwrap().insert("gone.jpg".into());
    let mut files = flat_files(1);
    files.extend(set_files(["gone".to_owned()]));
    fx.source.add_folder("g1", "pics", files);
    fx.admit("req-1", &["g1"]).await.unwrap();
    fx.wait_folders(|view| job_of(view, 0).state == UploadFolderJobViewState::Done)
        .await;
    let given = |fx: &LupFixture| -> Vec<String> {
        let listings = fx.index.listings.lock().unwrap();
        let mut dirs: Vec<String> = listings.iter().map(|(dir, _)| dir.clone()).collect();
        dirs.dedup();
        dirs
    };
    assert_eq!(given(&fx), ["pics"]);

    // The clock stands still: the failed list is asked again only after 30 s.
    let fx = LupFixture::with_clock(TestClock::manual()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    let mut files = flat_files(1);
    files.extend(set_files(["bad".to_owned()]));
    fx.source.add_folder("g1", "pics", files);
    let (last, release) = fx.peer.gate_put(2);
    fx.admit("req-1", &["g1"]).await.unwrap();
    last.await.unwrap();
    let before = fx.peer.lists.load(Relaxed);
    fx.peer.unreadable.lock().unwrap().insert("pics/bad".into());
    release.send(()).unwrap();
    fx.wait_folders(|_| fx.peer.lists.load(Relaxed) >= before + 2)
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    assert_eq!(given(&fx), ["pics"]);
}

fn big_files(count: usize) -> Vec<JobFile> {
    let mut files = flat_files(count);
    for file in &mut files {
        file.size = 600_000;
    }
    files
}

/// Two flushes of the page, so the one due has run.
async fn wait_speed_sample() {
    wait_folder_flush().await;
    wait_folder_flush().await;
}

/// LC-68: speed and time left count only the time in which files are sent.
#[tokio::test(start_paused = true)]
async fn lc68_time_left_needs_a_minute_of_sending_and_starts_anew_after_a_pause() {
    let clock = TestClock::manual();
    let fx = LupFixture::with_clock(clock.clone()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "pics", big_files(5));
    let (first, release_first) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    first.await.unwrap();
    wait_speed_sample().await;
    let (second, release_second) = fx.peer.gate_put(2);
    release_first.send(()).unwrap();
    second.await.unwrap();
    clock.advance(30_000);
    wait_speed_sample().await;
    let total = fx.folders().await.total;
    assert_eq!((total.speed_bps, total.seconds_left), (20_000, None));
    let (third, release_third) = fx.peer.gate_put(3);
    release_second.send(()).unwrap();
    third.await.unwrap();
    clock.advance(30_000);
    wait_speed_sample().await;
    let total = fx.folders().await.total;
    assert_eq!((total.speed_bps, total.seconds_left), (20_000, Some(90)));
    let paused = fx.control(FolderControlAction::Pause, &[]).await.total;
    assert_eq!((paused.speed_bps, paused.seconds_left), (0, None));
    clock.advance(100_000);
    let resumed = fx.control(FolderControlAction::Resume, &[]).await.total;
    assert_eq!((resumed.speed_bps, resumed.seconds_left), (0, None));
    let (fourth, _release_fourth) = fx.peer.gate_put(4);
    release_third.send(()).unwrap();
    fourth.await.unwrap();
    clock.advance(30_000);
    wait_speed_sample().await;
    let total = fx.folders().await.total;
    assert_eq!((total.speed_bps, total.seconds_left), (20_000, None));
}

/// LC-68: the engine takes the samples itself, also when no row changes.
#[tokio::test(start_paused = true)]
async fn lc68_the_total_is_sent_once_a_second_while_a_file_is_sent() {
    let clock = TestClock::manual();
    let fx = LupFixture::with_clock(clock.clone()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "pics", big_files(2));
    let (first, _release) = fx.peer.gate_put(1);
    let mut events = fx.service.subscribe(&fx.sid).await.unwrap();
    fx.admit("req-1", &["g1"]).await.unwrap();
    first.await.unwrap();
    wait_speed_sample().await;
    while events.try_recv().is_ok() {}
    for _ in 0..3 {
        clock.advance(1_000);
        wait_speed_sample().await;
        let mut sent = 0;
        while let Ok(event) = events.try_recv() {
            if let TransferEvent::Folders { changed, .. } = event {
                assert!(changed.is_empty(), "no row changed");
                sent += 1;
            }
        }
        assert_eq!(sent, 1);
    }
}

/// LC-70: a folder job is one transfer and its files are none.
#[tokio::test(start_paused = true)]
async fn lc70_a_folder_job_counts_as_one_transfer() {
    let fx = LupFixture::new().await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(20));
    let (entered, release) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered.await.unwrap();
    let (queued, active) = fx.service.queue_counts();
    assert!(queued + active > 1, "the files of the job are tasks");
    assert_eq!(fx.service.local_transfer_count(), 1);
    // B-R2: the file on its way would be cut off.
    let paused = fx.control(FolderControlAction::Pause, &[]).await;
    assert!(paused.jobs[0].sending);
    assert_eq!(fx.service.local_transfer_count(), 1);
    release.send(()).unwrap();
    wait_folder_flush().await;
    assert!(!fx.folders().await.jobs[0].sending);
    assert_eq!(fx.service.local_transfer_count(), 0);
    fx.control(FolderControlAction::Resume, &[]).await;
    assert_eq!(fx.service.local_transfer_count(), 1);
    fx.control(FolderControlAction::Cancel, &[]).await;
    assert_eq!(fx.service.local_transfer_count(), 0);
}

/// B-R3: the distance between two files is time of sending, a pause is not.
#[tokio::test(start_paused = true)]
async fn b_r3_a_gap_between_files_keeps_the_samples_and_a_pause_does_not() {
    let clock = TestClock::manual();
    let fx = LupFixture::with_clock(clock.clone()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "pics", big_files(2));
    let (first, release_first) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    first.await.unwrap();
    wait_speed_sample().await;
    let (second, release_second) = fx.peer.gate_put(2);
    release_first.send(()).unwrap();
    second.await.unwrap();
    clock.advance(30_000);
    wait_speed_sample().await;
    // The second file fails once; nothing is sent until its retry.
    *fx.peer.fail_whole.lock().unwrap() = Some(DomainError::OutcomeUnknown);
    let (third, _release_third) = fx.peer.gate_put(3);
    release_second.send(()).unwrap();
    clock.advance(4_000);
    wait_speed_sample().await;
    assert_eq!(fx.folders().await.total.speed_bps, 17_647);
    third.await.unwrap();
    clock.advance(30_000);
    wait_speed_sample().await;
    let total = fx.folders().await.total;
    assert_eq!((total.speed_bps, total.seconds_left), (9_375, Some(64)));
    let paused = fx.control(FolderControlAction::Pause, &[]).await.total;
    assert_eq!((paused.speed_bps, paused.seconds_left), (0, None));
    clock.advance(5_000);
    let resumed = fx.control(FolderControlAction::Resume, &[]).await.total;
    assert_eq!((resumed.speed_bps, resumed.seconds_left), (0, None));
}

/// LC-75: each drop numbers its folders from 0; the later drop waits behind
/// every folder of the earlier one.
#[tokio::test(start_paused = true)]
async fn lc75_two_drops_go_one_after_the_other() {
    let clock = TestClock::manual();
    let fx = LupFixture::with_clock(clock.clone()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    // More than one portion: the folder after it is chosen with both drops there.
    fx.source.add_folder("g1", "first-1", flat_files(160));
    for (grant, name) in [("g2", "first-2"), ("g3", "second-1"), ("g4", "second-2")] {
        fx.source.add_folder(grant, name, flat_files(1));
    }
    let (first, release_first) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    first.await.unwrap();
    clock.advance(1);
    fx.admit("req-2", &["g3", "g4"]).await.unwrap();
    let (last, _release_last) = fx.peer.gate_put(162);
    release_first.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(600), last)
        .await
        .expect("162 files were not sent")
        .unwrap();
    let view = fx.folders().await;
    let rows: Vec<_> = view
        .jobs
        .iter()
        .map(|job| (job.name.as_str(), job.files_done))
        .collect();
    assert_eq!(
        rows,
        [
            ("first-1", 160),
            ("first-2", 1),
            ("second-1", 0),
            ("second-2", 0)
        ]
    );
}

/// UI-84 h: drops of one millisecond go in the order in which the page shows them.
#[tokio::test(start_paused = true)]
async fn lc75_drops_of_one_moment_go_in_the_shown_order() {
    let clock = TestClock::manual();
    let fx = LupFixture::with_clock(clock.clone()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g0", "first", flat_files(160));
    let (first, release_first) = fx.peer.gate_put(1);
    fx.admit("req-0", &["g0"]).await.unwrap();
    first.await.unwrap();
    clock.advance(1);
    for n in 1..=6 {
        let grant = format!("g{n}");
        fx.source
            .add_folder(&grant, &format!("drop-{n}"), flat_files(1));
        fx.admit(&format!("req-{n}"), &[&grant]).await.unwrap();
    }
    let (fourth, _release_fourth) = fx.peer.gate_put(164);
    release_first.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(600), fourth)
        .await
        .expect("164 files were not sent")
        .unwrap();
    let view = fx.folders().await;
    let done: Vec<_> = view.jobs.iter().map(|job| job.files_done).collect();
    assert_eq!(done, [160, 1, 1, 1, 0, 0, 0]);
}

/// B-R4: files the cloud already has are not sent bytes.
#[tokio::test(start_paused = true)]
async fn b_r4_skipped_files_do_not_raise_the_speed() {
    let clock = TestClock::manual();
    let fx = LupFixture::with_clock(clock.clone()).await;
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "pics", big_files(3));
    fx.source.add_folder("g2", "more", big_files(2));
    fx.peer.seed_dir(
        "more",
        big_files(2)
            .iter()
            .map(|file| (file.name.clone(), file.size))
            .collect(),
    );
    let (first, release_first) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    first.await.unwrap();
    wait_speed_sample().await;
    let (second, _release_second) = fx.peer.gate_put(2);
    release_first.send(()).unwrap();
    second.await.unwrap();
    clock.advance(60_000);
    wait_speed_sample().await;
    let total = fx.folders().await.total;
    assert_eq!((total.speed_bps, total.seconds_left), (10_000, Some(120)));
    fx.admit("req-2", &["g2"]).await.unwrap();
    fx.wait_folders(|view| job_of(view, 1).state == UploadFolderJobViewState::Done)
        .await;
    clock.advance(1_000);
    wait_speed_sample().await;
    let total = fx.folders().await.total;
    assert_eq!((total.speed_bps, total.seconds_left), (9_836, Some(122)));
}

/// B-R4: an instant upload sends nothing either.
#[tokio::test(start_paused = true)]
async fn b_r4_an_instant_upload_does_not_raise_the_speed() {
    let clock = TestClock::manual();
    let mut fx = LupFixture::with_clock(clock.clone()).await;
    fx.instrument_crash_cuts(Default::default(), "img-00001.jpg".into());
    fx.service.set_max_concurrent(1).await.unwrap();
    fx.source.add_folder("g1", "pics", big_files(3));
    let (first, release_first) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    first.await.unwrap();
    wait_speed_sample().await;
    let (second, _release_second) = fx.peer.gate_put(2);
    release_first.send(()).unwrap();
    second.await.unwrap();
    clock.advance(60_000);
    wait_speed_sample().await;
    let total = fx.folders().await.total;
    assert_eq!((total.speed_bps, total.seconds_left), (10_000, Some(60)));
}

#[tokio::test(start_paused = true)]
async fn lc104_a_drop_tells_how_many_files() {
    let fx = LupFixture::new().await;
    let (_, mut terminal) = fx.service.observe_terminal().await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(2));
    fx.source.add_folder("g2", "docs", flat_files(3));
    fx.admit("req-count", &["g1", "g2"]).await.unwrap();
    let event = tokio::time::timeout(std::time::Duration::from_secs(5), terminal.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(event.task_id, "req-count");
    assert_eq!(event.files_done, 5);
    assert_eq!(event.files_failed, 0);
    assert!(terminal.try_recv().is_err());

    let fx = LupFixture::new().await;
    let (_, mut terminal) = fx.service.observe_terminal().await.unwrap();
    fx.source.add_folder("g1", "pics", flat_files(4));
    *fx.peer.fail_whole.lock().unwrap() = Some(DomainError::FileFailed);
    fx.admit("req-mixed", &["g1"]).await.unwrap();
    let event = tokio::time::timeout(std::time::Duration::from_secs(5), terminal.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(event.files_done, 3);
    assert_eq!(event.files_failed, 1);
    assert_eq!(event.kind, NotificationKind::TaskFailed);
}
