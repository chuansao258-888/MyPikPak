#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! LUP L2 (LUP-B20 to LUP-B28): one pace for all uploads, on the manual clock.
//! The first half asks the gate itself, the second half runs folder jobs over
//! a peer that takes its passes and reports its answers.

#[path = "lup_common/mod.rs"]
mod lup_common;

use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};

use lup_common::{LupFixture, TestClock, flat_files};
use mypikpak_core::transfers::{
    FolderControlAction, TransferEvent, UploadAnswer, UploadFolderJobViewState, UploadFoldersView,
    UploadPace, UploadPaceReason, UploadPaceState, UploadQuota,
    ports::{Clock, TransferStore},
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
    settings::TerminalSource,
    transfers::{OperationId, TransferState},
};

// The numbers of the plan; the limits module is private to the crate.
const UPLOAD_PACE_CLOSED_MS: u64 = 30_000;
const UPLOAD_PACE_CLOSED_MAX_MS: u64 = 600_000;
const UPLOAD_PACE_DISTANCE_MS: u64 = 1_000;
const UPLOAD_PACE_SHRINK_FILES: u32 = 200;
const UPLOAD_PACE_NETWORK_TEST_MS: u64 = 30_000;
const UPLOAD_PACE_DAILY_TEST_MS: u64 = 3_600_000;

const SLOWED: UploadAnswer = UploadAnswer::Slowed {
    retry_after_ms: None,
};

fn file(index: usize) -> OperationId {
    OperationId(format!("file-{index}"))
}

/// A gate whose first file has gone through.
fn open_gate(clock: &Arc<TestClock>) -> UploadPace {
    let pace = UploadPace::new(clock.clone());
    assert!(pace.admit(&file(0)));
    pace.report(&file(0), UploadAnswer::Stored);
    assert!(!pace.end(&file(0), true));
    pace
}

/// The time until the gate lets the next file start.
fn distance(pace: &UploadPace, clock: &TestClock, next: &OperationId) -> u64 {
    let from = clock.now_ms();
    while !pace.admit(next) {
        clock.advance(1);
        assert!(clock.now_ms() - from < 3_600_000, "the gate stays shut");
    }
    clock.now_ms() - from
}

#[tokio::test]
async fn lup_b21_there_is_no_distance_at_the_start() {
    let clock = TestClock::manual();
    let pace = open_gate(&clock);
    for index in 1..=50 {
        assert!(pace.admit(&file(index)));
        assert!(pace.pass(&file(index)).await.is_ok());
    }
}

/// The values of a recorded answer: 500 per 60 s, 490 are left.
#[tokio::test]
async fn lup_b21_the_rest_of_a_quota_is_spread_and_a_tenth_stays_free() {
    let clock = TestClock::manual();
    let pace = open_gate(&clock);
    pace.set_quotas(&[UploadQuota {
        limit: 500,
        rest: 490,
        left_ms: 60_000,
    }]);
    assert!(pace.admit(&file(1)));
    assert_eq!(distance(&pace, &clock, &file(2)), 60_000 / 440);
    // Only the free tenth is left: nothing more in this window.
    pace.set_quotas(&[UploadQuota {
        limit: 500,
        rest: 50,
        left_ms: 20_000,
    }]);
    assert!(pace.pass(&file(1)).await.is_ok());
    assert_eq!(distance(&pace, &clock, &file(3)), 20_000);
}

#[test]
fn lup_b22_after_a_refusal_the_distance_shrinks_with_200_good_files() {
    let clock = TestClock::manual();
    let pace = open_gate(&clock);
    assert!(pace.admit(&file(1)));
    pace.report(&file(1), SLOWED);
    assert!(pace.end(&file(1), false));
    clock.advance(UPLOAD_PACE_CLOSED_MS);
    let mut index = 2;
    let mut good = |pace: &UploadPace| {
        index += 1;
        let waited = distance(pace, &clock, &file(index));
        pace.end(&file(index), true);
        waited
    };
    good(&pace);
    good(&pace);
    for _ in 2..UPLOAD_PACE_SHRINK_FILES {
        assert_eq!(good(&pace), UPLOAD_PACE_DISTANCE_MS);
    }
    // The start before the 200th file has set the time of this one.
    good(&pace);
    assert_eq!(good(&pace), UPLOAD_PACE_DISTANCE_MS * 3 / 4);
}

#[test]
fn lup_b22_late_answers_of_one_refusal_do_not_count_twice() {
    let clock = TestClock::manual();
    let pace = open_gate(&clock);
    for index in 1..=3 {
        assert!(pace.admit(&file(index)));
    }
    pace.report(&file(1), SLOWED);
    pace.report(&file(2), SLOWED);
    let first = pace.view().resumes_at_ms.unwrap();
    assert_eq!(first, clock.unix_ms() + UPLOAD_PACE_CLOSED_MS);
    // A server that asks for more time gets it.
    pace.report(
        &file(3),
        UploadAnswer::Slowed {
            retry_after_ms: Some(90_000),
        },
    );
    assert_eq!(pace.view().resumes_at_ms, Some(clock.unix_ms() + 90_000));
    for index in 1..=3 {
        assert!(pace.end(&file(index), false), "it goes back to the queue");
    }
    // The next refusal is the second in a row, not the fourth.
    clock.advance(90_000);
    assert!(pace.admit(&file(4)));
    pace.report(&file(4), SLOWED);
    assert_eq!(
        pace.view().resumes_at_ms,
        Some(clock.unix_ms() + 2 * UPLOAD_PACE_CLOSED_MS)
    );
}

#[test]
fn lup_b24_only_failures_in_a_row_on_different_files_close_the_gate() {
    let clock = TestClock::manual();
    let pace = open_gate(&clock);
    for index in 1..=4 {
        assert!(pace.admit(&file(index)));
    }
    let open = |pace: &UploadPace| pace.view().state == UploadPaceState::Open;
    pace.report(&file(1), UploadAnswer::NoResponse);
    pace.report(&file(2), UploadAnswer::NoResponse);
    pace.report(&file(3), UploadAnswer::Answered);
    pace.report(&file(1), UploadAnswer::NoResponse);
    pace.report(&file(1), UploadAnswer::NoResponse);
    pace.report(&file(1), UploadAnswer::NoResponse);
    assert!(open(&pace), "one file alone does not speak for the network");
    pace.report(&file(2), UploadAnswer::NoResponse);
    assert!(open(&pace));
    pace.report(&file(3), UploadAnswer::NoResponse);
    let view = pace.view();
    assert_eq!(view.reason, Some(UploadPaceReason::Network));
    assert_eq!(view.resumes_at_ms, None, "the page shows no time");
}

/// LUP-B29: a file the server always fails on cannot hold back the others, and
/// a server in trouble is not asked file after file.
#[test]
fn lup_b29_a_server_error_on_different_files_counts_as_a_refusal() {
    let clock = TestClock::manual();
    let pace = open_gate(&clock);
    for index in 1..=4 {
        assert!(pace.admit(&file(index)));
    }
    for _ in 0..20 {
        pace.report(&file(1), UploadAnswer::Broken);
    }
    pace.report(&file(2), UploadAnswer::Broken);
    // An answer of another request says nothing; a stored file does.
    pace.report(&file(2), UploadAnswer::Answered);
    assert_eq!(pace.view().state, UploadPaceState::Open);
    pace.report(&file(3), UploadAnswer::Stored);
    pace.report(&file(1), UploadAnswer::Broken);
    pace.report(&file(2), UploadAnswer::Broken);
    assert_eq!(pace.view().state, UploadPaceState::Open);
    pace.report(&file(4), UploadAnswer::Broken);
    assert_eq!(pace.view().reason, Some(UploadPaceReason::Slowed));
    for index in 1..=4 {
        assert!(pace.end(&file(index), false), "no retry is used");
    }
    // The next closing waits twice as long.
    clock.advance(UPLOAD_PACE_CLOSED_MS);
    for index in 1..=3 {
        assert!(pace.admit(&file(index)), "one after the other");
        pace.report(&file(index), UploadAnswer::Broken);
        pace.end(&file(index), false);
    }
    assert!(!pace.admit(&file(4)));
    clock.advance(2 * UPLOAD_PACE_CLOSED_MS - 1);
    assert!(!pace.admit(&file(4)));
    clock.advance(1);
    assert!(pace.admit(&file(4)));
}

#[tokio::test]
async fn lup_b28_a_wait_for_a_pass_ends_at_once() {
    let clock = TestClock::manual();
    let pace = Arc::new(open_gate(&clock));
    let quota = UploadQuota {
        limit: 100,
        rest: 11,
        left_ms: 60_000,
    };
    // Paused or cancelled, closed for all, and another account.
    type End = fn(&UploadPace);
    let ends: [(End, DomainError); 3] = [
        (|pace| pace.cancel(&file(2)), DomainError::Cancelled),
        (
            |pace| pace.report(&file(1), SLOWED),
            DomainError::RateLimited,
        ),
        (UploadPace::reset, DomainError::Cancelled),
    ];
    for (end, expected) in ends {
        pace.reset();
        assert!(pace.admit(&file(0)));
        pace.end(&file(0), true);
        assert!(pace.admit(&file(1)) && pace.admit(&file(2)));
        pace.set_quotas(&[quota]);
        assert!(pace.pass(&file(1)).await.is_ok());
        let waiting = tokio::spawn({
            let pace = pace.clone();
            async move { pace.pass(&file(2)).await.err() }
        });
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());
        end(&pace);
        assert_eq!(waiting.await.unwrap(), Some(expected));
    }
}

#[test]
fn lup_b28_another_account_starts_with_a_new_gate() {
    let clock = TestClock::manual();
    let pace = open_gate(&clock);
    assert!(pace.admit(&file(9)));
    pace.report(&file(9), UploadAnswer::Quota(DomainError::DriveSpaceFull));
    assert_eq!(pace.view().reason, Some(UploadPaceReason::Space));
    pace.reset();
    assert_eq!(pace.view().state, UploadPaceState::Open);
    assert!(pace.admit(&file(1)));
    assert!(!pace.admit(&file(2)), "its first file goes alone");
}

/// PACE1-2: after `reset()`, stale answers and passes of an old file are ignored.
#[tokio::test]
async fn lup_b28_stale_answers_and_passes_after_reset_are_ignored() {
    let clock = TestClock::manual();
    let pace = UploadPace::new(clock.clone());
    assert!(pace.admit(&file(1)));
    pace.reset();
    pace.report(&file(1), SLOWED);
    assert_eq!(pace.view().state, UploadPaceState::Open);
    pace.report(&file(1), UploadAnswer::Quota(DomainError::DriveSpaceFull));
    assert_eq!(pace.view().state, UploadPaceState::Open);
    pace.report(&file(1), UploadAnswer::Stored);
    assert!(pace.admit(&file(2)));
    assert!(!pace.admit(&file(3)), "stale Stored must not open the gate");
    assert_eq!(
        pace.pass(&file(1)).await.err(),
        Some(DomainError::Cancelled)
    );
}

// --- folder jobs over a peer that asks the gate -----------------------------

/// Lets everything run that does not wait for the clock of the gate. The
/// retries of files and the flush of the page wait on the paused tokio clock.
async fn settle() {
    tokio::time::sleep(Duration::from_secs(120)).await;
}

async fn job(count: usize) -> LupFixture {
    let fx = LupFixture::paced().await;
    fx.source.add_folder("g1", "pics", flat_files(count));
    fx
}

fn creates(fx: &LupFixture) -> usize {
    fx.peer.probes.load(Relaxed)
}

/// The states of the gate that the page was told since the last call.
fn told(events: &mut tokio::sync::mpsc::Receiver<TransferEvent>) -> Vec<UploadPaceState> {
    let mut states = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let TransferEvent::Pace { pace, .. } = event {
            states.push(pace.state);
        }
    }
    states
}

fn done(view: &UploadFoldersView) -> bool {
    view.jobs
        .iter()
        .all(|job| job.state == UploadFolderJobViewState::Done)
}

/// Moves the clock of the gate until all jobs are done.
async fn finish(fx: &LupFixture) -> UploadFoldersView {
    for _ in 0..2_000 {
        settle().await;
        let view = fx.folders().await;
        if done(&view) {
            return view;
        }
        fx.fixture.clock.advance(UPLOAD_PACE_DISTANCE_MS);
    }
    panic!("the jobs do not end");
}

#[tokio::test(start_paused = true)]
async fn lup_b22_after_a_start_one_file_goes_alone() {
    let mut fx = job(8).await;
    for start in 0..2 {
        let (entered, release) = fx.peer.gate_put(1);
        if start == 0 {
            fx.admit("req-1", &["g1"]).await.unwrap();
        } else {
            fx.folders().await;
        }
        entered.await.unwrap();
        settle().await;
        assert_eq!(
            creates(&fx),
            start + 1,
            "nothing goes beside the first file"
        );
        assert_eq!(fx.folders().await.pace.state, UploadPaceState::Open);
        if start == 0 {
            // Nothing is stored: the next start begins the same way.
            fx.reopen();
            settle().await;
        }
        drop(release);
    }
    let view = finish(&fx).await;
    assert_eq!(view.jobs[0].files_done, 8);
    assert_eq!(view.jobs[0].files_failed, 0);
}

#[tokio::test(start_paused = true)]
async fn lup_b22_lup_b23_refusals_double_the_wait_and_use_no_retry() {
    let fx = job(6).await;
    let refused = 7;
    fx.peer.refusals.lock().unwrap().extend(std::iter::repeat_n(
        (SLOWED, DomainError::RateLimited),
        refused,
    ));
    fx.admit("req-1", &["g1"]).await.unwrap();
    let mut wait = UPLOAD_PACE_CLOSED_MS;
    for refusal in 1..=refused {
        settle().await;
        assert_eq!(creates(&fx), refusal, "one file, sent once");
        let pace = fx.folders().await.pace;
        assert_eq!(pace.reason, Some(UploadPaceReason::Slowed));
        assert_eq!(pace.resumes_at_ms, Some(fx.fixture.clock.unix_ms() + wait));
        // LUP-B23: queued, without an error, and no slot is held.
        let tasks = fx
            .store
            .load_upload_folder_job_tasks("synthetic-a")
            .unwrap();
        assert_eq!(tasks.len(), 6);
        assert!(
            tasks
                .iter()
                .all(|(_, task)| task.state == TransferState::Queued && task.error.is_none())
        );
        assert_eq!(fx.service.queue_counts(), (6, 0));
        fx.fixture.clock.advance(wait - 1);
        settle().await;
        assert_eq!(creates(&fx), refusal, "the gate is still closed");
        fx.fixture.clock.advance(1);
        wait = (wait * 2).min(UPLOAD_PACE_CLOSED_MAX_MS);
    }
    let view = finish(&fx).await;
    assert_eq!(view.jobs[0].files_done, 6);
    assert_eq!(view.jobs[0].files_failed, 0);
    assert_eq!(view.pace.state, UploadPaceState::Open);
    assert_eq!(creates(&fx), refused + 6);
}

#[tokio::test(start_paused = true)]
async fn lup_b22_retry_after_is_kept_and_the_others_follow_at_a_distance() {
    let fx = job(5).await;
    fx.peer.refusals.lock().unwrap().push_back((
        UploadAnswer::Slowed {
            retry_after_ms: Some(95_000),
        },
        DomainError::RateLimited,
    ));
    fx.admit("req-1", &["g1"]).await.unwrap();
    settle().await;
    fx.fixture.clock.advance(94_999);
    settle().await;
    assert_eq!(creates(&fx), 1);
    fx.fixture.clock.advance(1);
    for sent in 2..=6 {
        settle().await;
        assert_eq!(creates(&fx), sent);
        fx.fixture.clock.advance(UPLOAD_PACE_DISTANCE_MS - 1);
        settle().await;
        assert_eq!(creates(&fx), sent, "one create per distance");
        fx.fixture.clock.advance(1);
    }
    assert_eq!(finish(&fx).await.jobs[0].files_done, 5);
}

#[tokio::test(start_paused = true)]
async fn lup_b22_a_first_file_that_fails_for_itself_gives_way_to_the_next() {
    let fx = job(4).await;
    fx.peer
        .refused
        .lock()
        .unwrap()
        .insert(flat_files(1)[0].name.clone());
    fx.admit("req-1", &["g1"]).await.unwrap();
    // The time never moves: no closing, no wait.
    settle().await;
    let view = fx.folders().await;
    assert!(done(&view));
    assert_eq!((view.jobs[0].files_done, view.jobs[0].files_failed), (3, 1));
}

#[tokio::test(start_paused = true)]
async fn lup_b24_eight_hours_without_a_network_leave_no_failed_file() {
    let fx = job(40).await;
    fx.source.add_folder("g2", "more", flat_files(400));
    let mut events = fx.service.subscribe(&fx.sid).await.unwrap();
    let (entered, release) = fx.peer.gate_put(12);
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    // A single upload lives through the night as well.
    fx.admit("req-2", &["loose"]).await.unwrap();
    entered.await.unwrap();
    fx.peer.offline.store(true, Relaxed);
    drop(release);
    settle().await;
    let pace = fx.folders().await.pace;
    assert_eq!(pace.reason, Some(UploadPaceReason::Network));
    assert_eq!(pace.resumes_at_ms, None);

    // LUP-B32: the page hears of one closing, not of each test.
    let mut states = told(&mut events);
    let tests = 8 * 3_600_000 / UPLOAD_PACE_NETWORK_TEST_MS;
    let before = fx.peer.lost.load(Relaxed);
    for _ in 0..tests {
        fx.fixture.clock.advance(UPLOAD_PACE_NETWORK_TEST_MS);
        settle().await;
        states.extend(told(&mut events));
    }
    assert_eq!(states, [UploadPaceState::Closed]);
    let sent = fx.peer.lost.load(Relaxed) - before;
    assert!(
        sent as u64 <= 2 * tests,
        "one file and at most one list per test, not {sent}"
    );
    let view = fx.folders().await;
    assert!(
        view.jobs
            .iter()
            .all(|job| job.files_failed == 0 && job.reason.is_none()),
        "no job has stopped and no file has failed"
    );

    // It goes on by itself.
    fx.peer.offline.store(false, Relaxed);
    fx.fixture.clock.advance(UPLOAD_PACE_NETWORK_TEST_MS);
    let view = finish(&fx).await;
    assert_eq!(view.jobs.iter().map(|job| job.files_done).sum::<u64>(), 440);
    assert!(view.jobs.iter().all(|job| job.files_failed == 0));
    assert_eq!(told(&mut events), [UploadPaceState::Open]);
    let tasks = fx.service.snapshot(&fx.sid).await.unwrap().tasks;
    assert_eq!(tasks.len(), 1, "only the single upload has a row");
    assert_eq!(tasks[0].state, TransferState::Completed);
}

/// LUP-B29: the folder that cannot be read is the first of the drop; the other
/// one is sent all the same, and only the bad one stops.
#[tokio::test(start_paused = true)]
async fn lup_b29_a_folder_that_never_lists_stops_alone() {
    let fx = LupFixture::paced().await;
    fx.source.add_folder("g1", "bad", flat_files(4));
    fx.source.add_folder("g2", "good", flat_files(200));
    fx.peer.unreadable.lock().unwrap().insert("bad".into());
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    let mut view = fx.folders().await;
    for _ in 0..20 {
        fx.fixture.clock.advance(UPLOAD_PACE_NETWORK_TEST_MS);
        settle().await;
        view = fx.folders().await;
        if view
            .jobs
            .iter()
            .all(|job| job.reason.is_some() || job.state == UploadFolderJobViewState::Done)
        {
            break;
        }
    }
    let of = |name: &str| view.jobs.iter().find(|job| job.name == name).unwrap();
    assert_eq!(of("good").state, UploadFolderJobViewState::Done);
    assert_eq!((of("good").files_done, of("good").files_failed), (200, 0));
    assert!(of("bad").reason.is_some(), "it stopped with its reason");
    assert_eq!(of("bad").files_done, 0);
    assert!(
        fx.peer.lists.load(Relaxed) <= 12,
        "the bad folder is not asked again and again"
    );
}

#[tokio::test(start_paused = true)]
async fn lup_b25_a_full_drive_stops_all_jobs_until_the_user_goes_on() {
    let fx = job(5).await;
    fx.source.add_folder("g2", "more", flat_files(5));
    let (_, mut notices) = fx.service.observe_terminal().await.unwrap();
    fx.peer.refusals.lock().unwrap().push_back((
        UploadAnswer::Quota(DomainError::DriveSpaceFull),
        DomainError::DriveSpaceFull,
    ));
    fx.admit("req-1", &["g1", "g2"]).await.unwrap();
    settle().await;
    fx.fixture.clock.advance(24 * 3_600_000);
    settle().await;
    let view = fx.folders().await;
    assert_eq!(creates(&fx), 1, "nothing more is sent");
    for job in &view.jobs {
        assert_eq!(job.state, UploadFolderJobViewState::Stopped);
        assert_eq!(job.reason.as_deref(), Some("space"));
        assert_eq!(job.files_failed, 0);
    }
    assert_eq!(view.pace.reason, Some(UploadPaceReason::Space));
    assert_eq!(view.pace.resumes_at_ms, None);
    assert!(!*fx.service.observe_power().borrow());
    assert_eq!(notices.try_recv().unwrap().source, TerminalSource::Upload);
    assert!(notices.try_recv().is_err(), "one notice for all of them");

    fx.control(FolderControlAction::Resume, &[]).await;
    let view = finish(&fx).await;
    for job in &view.jobs {
        assert_eq!((job.files_done, job.files_failed), (5, 0));
    }
}

#[tokio::test(start_paused = true)]
async fn lup_b25_the_daily_number_is_tested_with_one_file_every_hour() {
    let fx = job(5).await;
    let refused = 3;
    let refusal = (
        UploadAnswer::Quota(DomainError::DailyTaskLimit),
        DomainError::DailyTaskLimit,
    );
    fx.peer
        .refusals
        .lock()
        .unwrap()
        .extend(std::iter::repeat_n(refusal, refused));
    fx.admit("req-1", &["g1"]).await.unwrap();
    for test in 1..=refused {
        settle().await;
        assert_eq!(creates(&fx), test);
        let view = fx.folders().await;
        assert_eq!(view.jobs[0].state, UploadFolderJobViewState::Stopped);
        assert_eq!(view.jobs[0].reason.as_deref(), Some("daily"));
        assert_eq!(
            view.pace.resumes_at_ms,
            Some(fx.fixture.clock.unix_ms() + UPLOAD_PACE_DAILY_TEST_MS)
        );
        fx.fixture.clock.advance(UPLOAD_PACE_DAILY_TEST_MS);
    }
    let view = finish(&fx).await;
    assert_eq!(view.jobs[0].files_done, 5);
    assert_eq!(view.jobs[0].files_failed, 0);
}

#[tokio::test(start_paused = true)]
async fn lup_b27_a_download_goes_on_while_the_uploads_wait() {
    let fx = job(5).await;
    fx.peer
        .refusals
        .lock()
        .unwrap()
        .push_back((SLOWED, DomainError::RateLimited));
    fx.admit("req-1", &["g1"]).await.unwrap();
    // A single upload waits at the same gate; its row is queued.
    fx.admit("req-2", &["loose"]).await.unwrap();
    settle().await;
    fx.fixture
        .remote
        .add_file("e1", "movie.mp4", EntryCategory::Video, 128);
    let download = fx
        .service
        .enqueue_download(
            &fx.sid,
            "req-3",
            vec![EntryId("e1".into())],
            fx.fixture.destination(),
        )
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    settle().await;
    assert_eq!(creates(&fx), 1);
    let tasks = fx.service.snapshot(&fx.sid).await.unwrap().tasks;
    let state = |own: bool| {
        tasks
            .iter()
            .find(|task| (task.transfer_id == download) == own)
            .map(|task| task.state)
    };
    assert_eq!(state(true), Some(TransferState::Completed));
    assert_eq!(state(false), Some(TransferState::Queued));
}

#[tokio::test(start_paused = true)]
async fn lup_b28_the_computer_stays_awake_while_a_job_waits_at_the_gate() {
    let fx = job(3).await;
    let power = fx.service.observe_power();
    fx.peer
        .refusals
        .lock()
        .unwrap()
        .push_back((SLOWED, DomainError::RateLimited));
    fx.admit("req-1", &["g1"]).await.unwrap();
    settle().await;
    assert_eq!(fx.service.queue_counts(), (3, 0), "nothing is running");
    assert!(*power.borrow());
    fx.control(FolderControlAction::Pause, &[]).await;
    assert!(!*power.borrow());
    fx.control(FolderControlAction::Resume, &[]).await;
    assert!(*power.borrow());
    // 「继续」 does not cut the time short that the server needs.
    settle().await;
    assert_eq!(creates(&fx), 1);
    fx.fixture.clock.advance(UPLOAD_PACE_CLOSED_MS);
    finish(&fx).await;
    settle().await;
    assert!(!*power.borrow());
}

#[tokio::test(start_paused = true)]
async fn lup_b28_a_sign_out_ends_the_wait_and_the_next_account_is_free() {
    let fx = job(3).await;
    let power = fx.service.observe_power();
    fx.peer
        .refusals
        .lock()
        .unwrap()
        .push_back((SLOWED, DomainError::RateLimited));
    fx.admit("req-1", &["g1"]).await.unwrap();
    settle().await;
    assert_eq!(fx.folders().await.pace.state, UploadPaceState::Closed);
    assert!(*power.borrow());
    // The clock of the gate stands still: nothing waits for its time.
    fx.fixture.logout(&fx.sid).await;
    settle().await;
    assert!(!*power.borrow());
    fx.fixture.clock.advance(24 * 3_600_000);
    settle().await;
    assert_eq!(creates(&fx), 1);
    let other = fx.fixture.login("synthetic-b").await;
    let view = fx.service.upload_folders(&other).await.unwrap();
    assert!(view.jobs.is_empty());
    assert_eq!(view.pace.state, UploadPaceState::Open);
}

/// LUP-B32/B36: closing and opening are events of the one counter.
#[tokio::test(start_paused = true)]
async fn lup_b32_pace_events_share_the_revision_of_the_folders() {
    let fx = job(3).await;
    let mut events = fx.service.subscribe(&fx.sid).await.unwrap();
    fx.peer
        .refusals
        .lock()
        .unwrap()
        .push_back((SLOWED, DomainError::RateLimited));
    fx.admit("req-1", &["g1"]).await.unwrap();
    settle().await;
    fx.fixture.clock.advance(UPLOAD_PACE_CLOSED_MS);
    finish(&fx).await;
    settle().await;
    let (mut revisions, mut states) = (Vec::new(), Vec::new());
    while let Ok(event) = events.try_recv() {
        match event {
            TransferEvent::Pace { revision, pace, .. } => {
                revisions.push(revision);
                states.push(pace.state);
            }
            TransferEvent::Folders { revision, .. } => revisions.push(revision),
            _ => {}
        }
    }
    assert_eq!(states, [UploadPaceState::Closed, UploadPaceState::Open]);
    assert_eq!(revisions, (1..=revisions.len() as u64).collect::<Vec<_>>());
}

/// PACE1-1: a closing that expires inside `admit` still wakes the engine, and
/// a cut file's `pass()` never consumes the expiry before `moved()`.
#[tokio::test(start_paused = true)]
async fn lup_b25_daily_jobs_resume_when_admit_or_cut_pass_meets_expiry() {
    let fx = job(3).await;
    fx.peer.refusals.lock().unwrap().push_back((
        UploadAnswer::Quota(DomainError::DailyTaskLimit),
        DomainError::DailyTaskLimit,
    ));
    fx.admit("req-1", &["g1"]).await.unwrap();
    settle().await;
    assert_eq!(fx.folders().await.jobs[0].reason.as_deref(), Some("daily"));
    fx.peer.refused.lock().unwrap().insert("loose.bin".into());
    fx.fixture
        .clock
        .advance_without_waking(UPLOAD_PACE_DAILY_TEST_MS);
    fx.admit("req-2", &["loose"]).await.unwrap();
    settle().await;
    let view = finish(&fx).await;
    assert_eq!(view.jobs[0].state, UploadFolderJobViewState::Done);
    assert_eq!(view.jobs[0].files_done, 3);

    let fx = job(3).await;
    let (entered, release) = fx.peer.gate_put(1);
    fx.admit("req-1", &["g1"]).await.unwrap();
    entered.await.unwrap();
    let op_1 = fx
        .store
        .load_upload_folder_job_tasks("synthetic-a")
        .unwrap()
        .into_iter()
        .find(|(_, task)| task.state == TransferState::Running)
        .unwrap()
        .1
        .operation;
    fx.peer
        .gate()
        .report(&op_1, UploadAnswer::Quota(DomainError::DailyTaskLimit));
    settle().await;
    assert_eq!(fx.folders().await.jobs[0].reason.as_deref(), Some("daily"));
    fx.fixture
        .clock
        .advance_without_waking(UPLOAD_PACE_DAILY_TEST_MS);
    // The daily number stopped the job, so its file is stopped, not only cut.
    assert_eq!(
        fx.peer.gate().pass(&op_1).await.err(),
        Some(DomainError::Cancelled)
    );
    let _ = fx.folders().await;
    settle().await;
    assert_eq!(fx.folders().await.jobs[0].reason, None);
    drop(release);
    let view = finish(&fx).await;
    assert_eq!(view.jobs[0].state, UploadFolderJobViewState::Done);
    assert_eq!(view.jobs[0].files_done, 3);
}

/// PACE1-2: an in-flight reconcile from Account A resolving with 429 or
/// DriveSpaceFull after switching to Account B leaves Account B's gate open.
#[tokio::test(start_paused = true)]
async fn lup_b28_late_reconcile_from_previous_account_does_not_close_new_account_gate() {
    for answer in [SLOWED, UploadAnswer::Quota(DomainError::DriveSpaceFull)] {
        let fx = LupFixture::paced().await;
        fx.peer
            .refusals
            .lock()
            .unwrap()
            .push_back((UploadAnswer::Answered, DomainError::OutcomeUnknown));
        fx.admit("req-1", &["loose"]).await.unwrap();
        // Settle the upload before the 10 s auto-reconcile timer fires.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let tasks = fx.service.snapshot(&fx.sid).await.unwrap().tasks;
        assert_eq!(tasks[0].error_code.as_deref(), Some("outcome_unknown"));
        let task_id = tasks[0].transfer_id.clone();

        let (entered, release) = fx.peer.gate_reconcile(1);
        *fx.peer.reconcile_answer.lock().unwrap() = Some(answer);
        let reconcile = tokio::spawn({
            let service = fx.service.clone();
            let sid = fx.sid.clone();
            async move { service.reconcile_upload(&sid, task_id).await }
        });
        entered.await.unwrap();

        fx.fixture.logout(&fx.sid).await;
        let sid_b = fx.fixture.login("synthetic-b").await;
        assert_eq!(
            fx.service.upload_folders(&sid_b).await.unwrap().pace.state,
            UploadPaceState::Open
        );

        drop(release);
        let _ = reconcile.await.unwrap();
        settle().await;
        assert_eq!(fx.peer.polls.load(Relaxed), 1);
        let after = fx.service.upload_folders(&sid_b).await.unwrap();
        assert_eq!(after.pace.state, UploadPaceState::Open);
        assert_eq!(after.pace.reason, None);
    }
}

/// PACE1-4: re-closing immediately after 「继续」 still emits a Pace event
/// at a revision strictly greater than the Resume reply's revision.
#[tokio::test(start_paused = true)]
async fn lup_b25_lup_b32_reclosing_after_resume_emits_pace_event() {
    let fx = job(3).await;
    let full = (
        UploadAnswer::Quota(DomainError::DriveSpaceFull),
        DomainError::DriveSpaceFull,
    );
    fx.peer.refusals.lock().unwrap().extend([full, full]);
    fx.admit("req-1", &["g1"]).await.unwrap();
    settle().await;
    assert_eq!(
        fx.folders().await.pace.reason,
        Some(UploadPaceReason::Space)
    );

    let mut events = fx.service.subscribe(&fx.sid).await.unwrap();
    while events.try_recv().is_ok() {}
    let reply = fx.control(FolderControlAction::Resume, &[]).await;
    settle().await;

    let mut closed_after = None;
    while let Ok(event) = events.try_recv() {
        if let TransferEvent::Pace { revision, pace, .. } = event
            && pace.state == UploadPaceState::Closed
            && pace.reason == Some(UploadPaceReason::Space)
            && revision > reply.revision
        {
            closed_after = Some(revision);
        }
    }
    assert!(
        closed_after.is_some(),
        "re-closing after Resume must emit Pace Closed after revision {}",
        reply.revision
    );
}

/// PACE1-5: wall clock (`unix_ms`) past `resumes_at_ms` opens the daily test
/// promptly after sleep, while an unfinished 30 s sleep part keeps it closed.
#[tokio::test(start_paused = true)]
async fn lup_b28_daily_closing_expires_on_wall_clock_after_sleep() {
    let clock = TestClock::manual();
    let pace = open_gate(&clock);
    assert!(pace.admit(&file(1)));
    pace.report(&file(1), UploadAnswer::Quota(DomainError::DailyTaskLimit));
    assert!(pace.end(&file(1), false));
    assert!(!pace.admit(&file(2)));
    clock.advance_unix(2 * UPLOAD_PACE_DAILY_TEST_MS);
    clock.advance(10_000);
    assert!(
        pace.admit(&file(2)),
        "wall clock past resumes_at_ms opens the hourly test immediately"
    );

    let fx = job(3).await;
    fx.peer.refusals.lock().unwrap().push_back((
        UploadAnswer::Quota(DomainError::DailyTaskLimit),
        DomainError::DailyTaskLimit,
    ));
    fx.admit("req-1", &["g1"]).await.unwrap();
    settle().await;
    assert_eq!(fx.folders().await.jobs[0].reason.as_deref(), Some("daily"));
    fx.fixture.clock.advance(UPLOAD_PACE_CLOSED_MS);
    settle().await;
    assert_eq!(creates(&fx), 1);
    assert_eq!(fx.folders().await.jobs[0].reason.as_deref(), Some("daily"));
    fx.fixture.clock.advance_unix(2 * UPLOAD_PACE_DAILY_TEST_MS);
    fx.fixture.clock.advance(UPLOAD_PACE_CLOSED_MS);
    let view = finish(&fx).await;
    assert_eq!(view.jobs[0].state, UploadFolderJobViewState::Done);
    assert_eq!(view.jobs[0].files_done, 3);
}

#[tokio::test(start_paused = true)]
async fn pace2_3_failed_single_probe_wakes_the_folder_feeder() {
    let fx = job(1).await;
    fx.peer.unreadable.lock().unwrap().insert("pics".into());
    fx.admit("req-folder", &["g1"]).await.unwrap();
    settle().await;
    assert_eq!(fx.peer.lists.load(Relaxed), 1);
    assert_eq!(
        fx.folders().await.pace.reason,
        Some(UploadPaceReason::Network)
    );
    assert_eq!(creates(&fx), 0);

    fx.admit("req-single", &["unreadable-single"])
        .await
        .unwrap();
    fx.peer.unreadable.lock().unwrap().clear();
    fx.fixture.clock.advance(UPLOAD_PACE_NETWORK_TEST_MS);
    settle().await;

    assert_eq!(fx.peer.lists.load(Relaxed), 3);
    assert_eq!(creates(&fx), 1);
    assert_eq!(fx.folders().await.jobs[0].files_done, 1);
}
