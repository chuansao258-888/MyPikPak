//! SAI-R5, SAI-R7, SAI-R9, SAI-R10 and SAI-R12: the run itself.

use super::super::super::{LanguageCode, RunState, ports::RunNotice};
use super::super::{StartOutcome, StartRequest};
use super::{Bench, FILM_MS, fakes::LINE_EVERY_MS, request};
use crate::shared::{retry::sleep_ms, sync::lock};
use mypikpak_domain::error::DomainError;
use std::sync::atomic::Ordering;

const FILM_LINES: usize = (FILM_MS / LINE_EVERY_MS) as usize;

#[tokio::test(start_paused = true)]
async fn sai_r5_the_run_goes_on_from_the_position_to_the_end_and_then_before() {
    let bench = Bench::new().await;
    let run = bench
        .start(StartRequest {
            position_ms: 600_000,
            duration_ms: 900_000,
            ..request("a")
        })
        .await;
    let done = bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(
        bench.world.log(&["sound"]),
        [
            "sound a 600000",
            "sound a 660000",
            "sound a 840000",
            "sound a 0"
        ]
    );
    assert_eq!(done.progress.done, 900_000);
    let starts: Vec<u64> = bench
        .world
        .only_run()
        .lines
        .iter()
        .map(|line| line.start_ms)
        .collect();
    let all: Vec<u64> = (0..90).map(|index| index * LINE_EVERY_MS).collect();
    assert_eq!(starts, all, "every line once, in the order of the film");
}

#[tokio::test(start_paused = true)]
async fn sai_r5_another_source_language_starts_anew() {
    let bench = Bench::new().await;
    let first = bench.start(request("a")).await;
    bench.until_state(&first.request_id, RunState::Done).await;
    let same = bench.start(request("a")).await;
    assert_eq!(same.request_id, first.request_id);
    assert_eq!(same.line_count, FILM_LINES);
    bench.until_state(&first.request_id, RunState::Done).await;

    bench.world.hold("listen 0");
    let english = StartRequest {
        source: Some(LanguageCode::parse("en").unwrap()),
        ..request("a")
    };
    let other = bench.start(english.clone()).await;
    assert_ne!(other.request_id, first.request_id);
    assert_eq!((other.line_count, other.progress.done), (0, 0));
    let other_track = bench
        .start(StartRequest {
            audio_track: Some("2".into()),
            ..english
        })
        .await;
    assert_ne!(other_track.request_id, other.request_id);
    bench.world.let_go();
    bench
        .until_state(&other_track.request_id, RunState::Done)
        .await;
    assert_eq!(bench.service.snapshot(&other.request_id), None);
}

#[tokio::test(start_paused = true)]
async fn sai_r5_a_film_without_a_voice_ends_without_lines() {
    let bench = Bench::new().await;
    bench.world.silent.store(true, Ordering::Relaxed);
    let run = bench.start(request("a")).await;
    let done = bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!((done.line_count, done.source), (0, None));
    assert_eq!(
        bench.world.log(&["translate", "show", "outcome", "put"]),
        [""; 0]
    );
}

#[tokio::test(start_paused = true)]
async fn sai_r6_a_stopped_run_goes_on_where_it_was() {
    let bench = Bench::new().await;
    // The second block of the second round.
    bench.world.hold("translate 180000");
    let run = bench.start(request("a")).await;
    bench.until_event("translate 180000").await;
    bench.service.stop(&run.request_id);
    bench.world.let_go();
    let stopped = bench.service.snapshot(&run.request_id).unwrap();
    assert_eq!((stopped.state, stopped.line_count), (RunState::Stopped, 18));
    assert_eq!(bench.world.only_run().state, RunState::Stopped);

    let again = bench.start(request("a")).await;
    assert_eq!(again.request_id, run.request_id);
    let done = bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(done.line_count, FILM_LINES, "no line of the piece is twice");
    assert_eq!(
        bench.world.log(&["sound"])[..3],
        ["sound a 0", "sound a 60000", "sound a 60000"]
    );
}

#[tokio::test(start_paused = true)]
async fn sai_r7_only_stop_ends_a_run() {
    let bench = Bench::new().await;
    bench.world.hold("sound a 60000");
    let run = bench.start(request("a")).await;
    // The view refuses every line, as it does for another chosen subtitle.
    bench.until_event("show 6").await;
    bench.until_event("sound a 60000").await;
    let working = bench.service.snapshot(&run.request_id).unwrap();
    assert_eq!(working.state, RunState::Listening);

    bench.service.stop(&run.request_id);
    bench.world.let_go();
    let other = bench.start(request("b")).await;
    bench.until_state(&other.request_id, RunState::Done).await;
    let stopped = bench.service.snapshot(&run.request_id).unwrap();
    assert_eq!((stopped.state, stopped.line_count), (RunState::Stopped, 6));
    assert_eq!(
        bench.world.log(&["sound"])[2..],
        ["sound b 0", "sound b 60000"]
    );
}

#[tokio::test(start_paused = true)]
async fn sai_r7_new_lines_are_shown_at_most_once_in_two_seconds() {
    let bench = Bench::new().await;
    let run = bench.start(request("a")).await;
    bench.until_state(&run.request_id, RunState::Done).await;
    bench.until_event(&format!("show {FILM_LINES}")).await;
    let shows = bench.world.log(&["show"]).len();
    assert!(shows <= 2, "{shows} shows of a run that took no time");
}

#[tokio::test(start_paused = true)]
async fn sai_r9_the_sound_waits_while_the_player_buffers() {
    let bench = Bench::new().await;
    bench.opened("a");
    bench.buffering("a", true);
    bench.world.hold("sound a 60000");
    let run = bench.start(request("a")).await;
    bench.until_state(&run.request_id, RunState::Waiting).await;
    // Time only passes when nothing else has anything to do.
    sleep_ms(5_000).await;
    assert_eq!(bench.world.log(&["sound"]), [""; 0]);

    bench.buffering("a", false);
    bench.until_event("sound a 60000").await;
    bench.buffering("a", true);
    bench.until_state(&run.request_id, RunState::Waiting).await;
    bench.world.let_go();
    sleep_ms(5_000).await;
    assert_eq!(bench.world.log(&["sound", "listen"]).len(), 3);
    bench.buffering("a", false);
    bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(
        bench.world.log(&["sound"]),
        ["sound a 0", "sound a 60000", "sound a 60000"],
        "the piece whose reading gave way is read again"
    );
}

#[tokio::test(start_paused = true)]
async fn sai_r9_the_translator_is_released_before_listening_when_both_do_not_fit() {
    let bench = Bench::new().await;
    bench.world.engines_fit.store(false, Ordering::Relaxed);
    let run = bench.start(request("a")).await;
    bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(
        bench.world.log(&["release", "listen"]),
        ["release", "listen 0", "release", "listen 60000"]
    );

    let roomy = Bench::new().await;
    let run = roomy.start(request("a")).await;
    roomy.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(roomy.world.log(&["release"]), [""; 0]);
    // The idle time ends it.
    roomy.until_event("release").await;
}

#[tokio::test(start_paused = true)]
async fn sai_r9_a_low_battery_asks_first() {
    let bench = Bench::new().await;
    *lock(&bench.world.battery) = Some(29);
    let refusal = bench.service.start(&bench.login, request("a")).await;
    assert_eq!(refusal, Ok(StartOutcome::LowBattery));
    let run = bench
        .start(StartRequest {
            ignore_battery: true,
            ..request("a")
        })
        .await;
    bench.until_state(&run.request_id, RunState::Done).await;
}

#[tokio::test(start_paused = true)]
async fn sai_r10_a_failing_engine_keeps_the_lines() {
    let bench = Bench::new().await;
    *lock(&bench.world.refused) = Some(("translate 180000".into(), DomainError::FileFailed));
    let run = bench.start(request("a")).await;
    let failed = RunState::Failed(DomainError::FileFailed);
    assert_eq!(
        bench.until_state(&run.request_id, failed).await.line_count,
        18
    );
    let stored = bench.world.only_run();
    assert_eq!((stored.state, stored.lines.len()), (failed, 18));
    bench.until_event("notice Failed").await;

    *lock(&bench.world.refused) = None;
    bench.start(request("a")).await;
    let done = bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(done.line_count, FILM_LINES);
}

#[tokio::test(start_paused = true)]
async fn sai_r12_closing_the_player_tells_once_that_the_run_goes_on() {
    let bench = Bench::new().await;
    bench.opened("a");
    bench.world.hold("sound a 0");
    let run = bench.start(request("a")).await;
    bench.until_event("sound a 0").await;
    bench.closed("a");
    bench.opened("a");
    bench.closed("a");
    bench.world.let_go();
    bench.until_event("notice Done").await;
    let id = run.request_id;
    assert_eq!(
        *lock(&bench.world.notices),
        [(RunNotice::GoesOn, id.clone()), (RunNotice::Done, id)]
    );
}

#[tokio::test(start_paused = true)]
async fn sai_r12_the_video_opened_last_goes_first() {
    let bench = Bench::new().await;
    bench.world.hold("sound a 0");
    let a = bench.start(request("a")).await;
    bench.until_event("sound a 0").await;
    let b = bench.start(request("b")).await;
    bench.start(request("c")).await;
    bench.opened("c");
    bench.world.hold("sound c 0");
    bench.until_event("sound c 0").await;
    let waiting = bench.service.snapshot(&a.request_id).unwrap();
    assert_eq!(
        (waiting.state, waiting.line_count),
        (RunState::Waiting, 6),
        "it finished its piece"
    );
    bench.world.let_go();
    bench.until_state(&b.request_id, RunState::Done).await;
    assert_eq!(
        bench.world.log(&["sound"]),
        [
            "sound a 0",
            "sound c 0",
            "sound c 60000",
            "sound a 60000",
            "sound b 0",
            "sound b 60000"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn sai_r12_the_notice_can_stop_its_run() {
    let bench = Bench::new().await;
    bench.world.hold("sound a 0");
    let run = bench.start(request("a")).await;
    bench.until_event("sound a 0").await;
    bench.service.stop(&run.request_id);
    assert_eq!(
        bench.service.snapshot(&run.request_id).map(|run| run.state),
        Some(RunState::Stopped)
    );
}

#[tokio::test(start_paused = true)]
async fn sai_r13_delete_ends_a_run_first() {
    let bench = Bench::new().await;
    bench.world.hold("sound a 0");
    let run = bench.start(request("a")).await;
    bench.until_event("sound a 0").await;
    bench.service.halt_for_delete().await;
    assert_eq!(
        bench.service.snapshot(&run.request_id).map(|run| run.state),
        Some(RunState::Stopped)
    );
    assert!(!bench.service.busy());
}
