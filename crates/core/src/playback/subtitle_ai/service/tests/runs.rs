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
async fn sai_r5_no_round_begins_within_a_word() {
    let bench = Bench::new().await;
    bench.world.talkative.store(true, Ordering::Relaxed);
    let run = bench
        .start(StartRequest {
            position_ms: 5_000,
            duration_ms: 300_000,
            ..request("a")
        })
        .await;
    let done = bench.until_state(&run.request_id, RunState::Done).await;
    // 5 s + 60 s is within the line from 60 s to 66 s: the silence before it ends the round.
    assert_eq!(
        bench.world.log(&["sound"]),
        [
            "sound a 5000",
            "sound a 58000",
            "sound a 238000",
            "sound a 0"
        ]
    );
    assert_eq!(done.progress.done, 300_000);
    let starts: Vec<u64> = bench
        .world
        .only_run()
        .lines
        .iter()
        .map(|line| line.start_ms)
        .collect();
    let all: Vec<u64> = (0..30).map(|index| index * LINE_EVERY_MS).collect();
    assert_eq!(starts, all, "every line once");
}

#[tokio::test(start_paused = true)]
async fn sai_r5_a_film_under_music_is_not_taken_for_another_language() {
    let bench = Bench::new().await;
    let ko = LanguageCode::parse("ko").unwrap();
    let es = LanguageCode::parse("es").unwrap();
    let pl = LanguageCode::parse("pl").unwrap();
    let music_places = vec![
        (ko.clone(), 0.39),
        (es, 0.34),
        (pl, 0.30),
        (ko.clone(), 0.28),
        (ko, 0.32),
    ];
    {
        let mut queue = lock(&bench.world.votes_queue);
        for _ in 0..4 {
            queue.push_back(music_places.clone());
        }
    }
    let run = bench
        .start(StartRequest {
            video_name: "ABC-123.mp4".into(),
            duration_ms: 1_500_000,
            ..request("a")
        })
        .await;
    bench.until_state(&run.request_id, RunState::Done).await;
    let asked = lock(&bench.world.asked).clone();
    assert!(
        asked.iter().all(|code| code.as_deref() == Some("ja")),
        "every round should be asked in ja, got {asked:?}"
    );
    assert_eq!(bench.world.log(&["sound a 0"]).len(), 1);
    assert_eq!(bench.world.log(&["sound a 60000"]).len(), 1);
    assert_eq!(bench.world.only_run().source.unwrap().as_str(), "ja");
}

#[tokio::test(start_paused = true)]
async fn sai_r5_a_part_without_words_does_not_decide() {
    let bench = Bench::new().await;
    let en = LanguageCode::parse("en").unwrap();
    let ja = LanguageCode::parse("ja").unwrap();
    // Round 1 (0..60 s): speaks ja -> source becomes ja (hint 1.5 + 1.0 = 2.5 < 3.0).
    lock(&bench.world.votes_queue).push_back(vec![(ja, 1.0)]);
    // Later rounds: no lines, en 0.8 at every place.
    bench.world.hold("find_language 60000");
    let run = bench
        .start(StartRequest {
            video_name: "ABC-123.mp4".into(),
            duration_ms: 1_500_000,
            ..request("a")
        })
        .await;
    bench.until_event("find_language 60000").await;
    bench.world.silent.store(true, Ordering::Relaxed);
    {
        let mut queue = lock(&bench.world.votes_queue);
        for _ in 0..5 {
            queue.push_back(vec![
                (en.clone(), 0.8),
                (en.clone(), 0.8),
                (en.clone(), 0.8),
                (en.clone(), 0.8),
                (en.clone(), 0.8),
            ]);
        }
    }
    bench.world.let_go();
    bench.until_state(&run.request_id, RunState::Done).await;
    // Language was never sure, so find_language ran on every later round.
    let finds = bench.world.log(&["find_language"]);
    assert!(
        finds.len() >= 4,
        "language must never become sure, finds={finds:?}"
    );
    assert_eq!(bench.world.only_run().source.unwrap().as_str(), "ja");
}

#[tokio::test(start_paused = true)]
async fn sai_r5_a_spoken_title_does_not_decide_the_language() {
    let bench = Bench::new().await;
    bench.world.english_until.store(60_000, Ordering::Relaxed);
    let ja = LanguageCode::parse("ja").unwrap();
    let en = LanguageCode::parse("en").unwrap();
    {
        let mut queue = lock(&bench.world.votes_queue);
        // Round 1: en 0.9 -> p*p = 0.81.
        queue.push_back(vec![(en.clone(), 0.9)]);
        // Round 2: ja 0.9 * 3 -> p*p = 2.43 (leads ja, not sure yet).
        queue.push_back(vec![
            (ja.clone(), 0.9),
            (ja.clone(), 0.9),
            (ja.clone(), 0.9),
        ]);
        // Round 3: ja 0.9 * 3 -> total ja 4.86 >= 3.0 and >= 2 * 0.81 (sure!).
        queue.push_back(vec![
            (ja.clone(), 0.9),
            (ja.clone(), 0.9),
            (ja.clone(), 0.9),
        ]);
    }
    let run = bench
        .start(StartRequest {
            duration_ms: 1_500_000,
            ..request("a")
        })
        .await;
    bench.until_state(&run.request_id, RunState::Done).await;
    let asked = lock(&bench.world.asked).clone();
    let ja_opt = Some("ja".to_owned());
    let en_opt = Some("en".to_owned());
    assert_eq!(
        asked,
        [
            en_opt,
            ja_opt.clone(),
            ja_opt.clone(),
            ja_opt.clone(),
            ja_opt.clone(),
            ja_opt.clone()
        ]
    );
    assert_eq!(
        bench.world.only_run().source.unwrap().as_str(),
        "ja",
        "the later rounds count"
    );

    let bench = Bench::new().await;
    bench.world.english_until.store(60_000, Ordering::Relaxed);
    let run = bench
        .start(StartRequest {
            source: Some(LanguageCode::parse("ko").unwrap()),
            ..request("a")
        })
        .await;
    bench.until_state(&run.request_id, RunState::Done).await;
    let asked = lock(&bench.world.asked).clone();
    assert!(asked.iter().all(|code| code.as_deref() == Some("ko")));
    assert!(
        bench.world.log(&["find_language"]).is_empty(),
        "asked language is never looked for"
    );
}

#[tokio::test(start_paused = true)]
async fn sai_r5_lines_in_a_wrong_language_are_heard_again() {
    let bench = Bench::new().await;
    bench.world.english_until.store(60_000, Ordering::Relaxed);
    let ja = LanguageCode::parse("ja").unwrap();
    let en = LanguageCode::parse("en").unwrap();
    {
        let mut queue = lock(&bench.world.votes_queue);
        // Round 1 (0..60 s): heard as en (1.0).
        queue.push_back(vec![(en, 1.0)]);
        // Round 2 (60..240 s): 5 places of ja 0.9 -> p*p = 4.05, sure ja, forgets round 1.
        queue.push_back(vec![
            (ja.clone(), 0.9),
            (ja.clone(), 0.9),
            (ja.clone(), 0.9),
            (ja.clone(), 0.9),
            (ja, 0.9),
        ]);
    }
    let run = bench.start(request("a")).await;
    bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(
        bench.world.log(&["sound a 0"]).len(),
        2,
        "first piece was read twice"
    );
    let stored = bench.world.only_run();
    assert_eq!(stored.source.unwrap().as_str(), "ja");
    let starts: Vec<u64> = stored.lines.iter().map(|line| line.start_ms).collect();
    let expected: Vec<u64> = (0..FILM_LINES as u64)
        .map(|index| index * LINE_EVERY_MS)
        .collect();
    assert_eq!(starts, expected, "every line of the film stands once");
    assert_eq!(
        lock(&bench.world.asked).last().unwrap().as_deref(),
        Some("ja")
    );
}

#[tokio::test(start_paused = true)]
async fn sai_r5_a_sure_language_is_not_looked_for_again() {
    let bench = Bench::new().await;
    let ja = LanguageCode::parse("ja").unwrap();
    // 4 places of ja 0.9 -> p*p = 3.24 >= 3.0.
    lock(&bench.world.votes_queue).push_back(vec![
        (ja.clone(), 0.9),
        (ja.clone(), 0.9),
        (ja.clone(), 0.9),
        (ja, 0.9),
    ]);
    let run = bench
        .start(StartRequest {
            duration_ms: 1_500_000,
            ..request("a")
        })
        .await;
    bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(bench.world.log(&["find_language"]).len(), 1);
    let asked = lock(&bench.world.asked).clone();
    assert!(asked.iter().all(|code| code.as_deref() == Some("ja")));
}

#[tokio::test(start_paused = true)]
async fn sai_r5_a_film_in_two_languages_is_never_sure_and_ends() {
    let bench = Bench::new().await;
    let ja = LanguageCode::parse("ja").unwrap();
    let en = LanguageCode::parse("en").unwrap();
    {
        let mut queue = lock(&bench.world.votes_queue);
        for _ in 0..10 {
            queue.push_back(vec![(en.clone(), 0.9), (ja.clone(), 0.8)]);
            queue.push_back(vec![(en.clone(), 0.8), (ja.clone(), 0.9)]);
        }
    }
    let run = bench
        .start(StartRequest {
            duration_ms: 1_500_000,
            ..request("a")
        })
        .await;
    let done = bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(done.progress.done, 1_500_000);
    let stored = bench.world.only_run();
    assert_eq!(stored.lines.len(), 150);
    assert!(
        bench.world.log(&["find_language"]).len() >= 4,
        "never sure so every round looked for the language"
    );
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
async fn sai_r6_a_run_that_goes_on_keeps_its_lines_when_a_song_comes() {
    let bench = Bench::new().await;
    let long = || StartRequest {
        duration_ms: 3_000_000,
        ..request("a")
    };
    // 34 minutes are done, in ja (more than 30 minutes -> already sure on resume).
    bench.world.hold("sound a 2040000");
    let run = bench.start(long()).await;
    bench.until_event("sound a 2040000").await;
    bench.service.stop(&run.request_id);
    bench.world.let_go();
    let stopped = bench.service.snapshot(&run.request_id).unwrap();
    assert_eq!(stopped.line_count, 204);

    let en = LanguageCode::parse("en").unwrap();
    lock(&bench.world.votes_queue).push_back(vec![(en, 2.5)]);
    bench.start(long()).await;
    bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(
        bench.world.log(&["sound a 0"]).len(),
        1,
        "the finished part is not heard again"
    );
    let stored = bench.world.only_run();
    assert_eq!(stored.source.unwrap().as_str(), "ja");
    assert_eq!(stored.lines.len(), 300);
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

#[tokio::test(start_paused = true)]
async fn sai_r5_a_run_without_a_length_asks_for_it() {
    let bench = Bench::new().await;
    let run = bench
        .start(StartRequest {
            duration_ms: 0,
            ..request("a")
        })
        .await;
    let done = bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(bench.world.length_calls.load(Ordering::SeqCst), 1);
    assert_eq!(done.progress.total, FILM_MS);
    assert_eq!(done.progress.done, FILM_MS);
    assert_eq!(done.line_count, FILM_LINES);
    assert_eq!(bench.world.only_run().duration_ms, FILM_MS);
}

#[tokio::test(start_paused = true)]
async fn sai_r5_a_length_that_cannot_be_read_fails_the_run() {
    let bench = Bench::new().await;
    *lock(&bench.world.length_ms) = Err(DomainError::SourceUnreadable);
    let run = bench
        .start(StartRequest {
            duration_ms: 0,
            ..request("a")
        })
        .await;
    let failed = RunState::Failed(DomainError::SourceUnreadable);
    bench.until_state(&run.request_id, failed).await;
    assert_eq!(bench.world.length_calls.load(Ordering::SeqCst), 1);
    assert_eq!(bench.world.only_run().state, failed);
    assert_eq!(bench.world.log(&["sound"]), [""; 0]);

    // A decoder reporting 0 ms must also fail instead of ending as Done.
    let zero_bench = Bench::new().await;
    *lock(&zero_bench.world.length_ms) = Ok(0);
    let zero = zero_bench
        .start(StartRequest {
            duration_ms: 0,
            ..request("a")
        })
        .await;
    zero_bench.until_state(&zero.request_id, failed).await;
    assert_eq!(zero_bench.world.only_run().state, failed);
    assert_eq!(zero_bench.world.log(&["sound"]), [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn sai_r6_a_start_without_a_length_keeps_the_known_one() {
    let bench = Bench::new().await;
    bench.world.hold("translate 180000");
    let first = bench.start(request("a")).await;
    bench.until_event("translate 180000").await;
    bench.service.stop(&first.request_id);
    bench.world.let_go();
    assert_eq!(bench.world.only_run().duration_ms, FILM_MS);

    let again = bench
        .start(StartRequest {
            duration_ms: 0,
            ..request("a")
        })
        .await;
    assert_eq!(again.request_id, first.request_id);
    assert_eq!(again.progress.total, FILM_MS);
    let done = bench.until_state(&first.request_id, RunState::Done).await;
    assert_eq!(bench.world.length_calls.load(Ordering::SeqCst), 0);
    assert_eq!(done.progress.total, FILM_MS);
    assert_eq!(done.line_count, FILM_LINES);
}

#[tokio::test(start_paused = true)]
async fn sai_r6_an_empty_done_run_starts_anew() {
    let bench = Bench::new().await;
    let key = super::super::super::RunKey {
        account: bench.session.committed_account(&bench.login).unwrap(),
        entry: mypikpak_domain::drive::EntryId("a".into()),
        target: LanguageCode::parse("zh").unwrap(),
    };
    let old = super::super::super::StoredRun {
        request_id: "old-empty-done".into(),
        key: key.clone(),
        asked_source: None,
        source: None,
        audio_track: None,
        video_name: "SENTINEL a.mp4".into(),
        parent: None,
        duration_ms: 0,
        done_pieces: Vec::new(),
        lines: Vec::new(),
        state: RunState::Done,
        uploaded: None,
        uploaded_name: None,
        updated_at_ms: 1,
    };
    lock(&bench.world.stored).insert(key, old);

    let started = bench
        .start(StartRequest {
            duration_ms: 0,
            ..request("a")
        })
        .await;
    assert_ne!(started.request_id, "old-empty-done");
    let done = bench.until_state(&started.request_id, RunState::Done).await;
    assert_eq!(bench.world.length_calls.load(Ordering::SeqCst), 1);
    assert_eq!(done.progress.total, FILM_MS);
    assert_eq!(done.line_count, FILM_LINES);
}
