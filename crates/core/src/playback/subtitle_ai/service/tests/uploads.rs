//! SAI-R4, SAI-R6, SAI-R8 and SAI-R9: the file, the download and the sign-out.

use super::super::super::{PartState, RunState};
use super::super::{StartOutcome, StartRequest};
use super::{Bench, fakes, request};
use crate::shared::sync::lock;
use mypikpak_domain::error::DomainError;
use std::sync::{Arc, atomic::Ordering};

const FILE: &str = "SENTINEL a.zh.srt";

fn puts(bench: &Bench) -> usize {
    bench.world.log(&["put"]).len()
}

#[tokio::test(start_paused = true)]
async fn sai_r6_a_second_try_never_makes_a_second_file() {
    let bench = Bench::new().await;
    lock(&bench.world.taken).push(FILE.into());
    *lock(&bench.world.refused) =
        Some(("put SENTINEL a.zh.2.srt".into(), DomainError::NetworkFailed));
    let run = bench.start(request("a")).await;
    let id = run.request_id.as_str();
    bench.until_state(id, RunState::UploadFailed).await;
    bench.until_event("notice Failed").await;
    assert!(lock(&bench.world.files).is_empty());

    // This time the file arrives and only the answer is lost.
    *lock(&bench.world.refused) = None;
    bench.world.answer_lost.store(true, Ordering::Relaxed);
    let retry = bench.service.retry_upload(&bench.login, id).await.unwrap();
    assert_eq!(retry.state, RunState::Uploading);
    bench.until_state(id, RunState::UploadFailed).await;
    assert_eq!(puts(&bench), 2);

    bench.service.retry_upload(&bench.login, id).await.unwrap();
    bench.until_state(id, RunState::Done).await;
    assert_eq!(puts(&bench), 2, "the third try finds the file");
    let files = lock(&bench.world.files);
    assert_eq!(files.len(), 1);
    assert_eq!(bench.world.only_run().uploaded.as_ref(), files.get(id));
}

#[tokio::test(start_paused = true)]
async fn sai_r6_an_upload_of_an_earlier_start_is_asked_first() {
    let bench = Bench::new().await;
    bench.world.answer_lost.store(true, Ordering::Relaxed);
    let run = bench.start(request("a")).await;
    bench
        .until_state(&run.request_id, RunState::UploadFailed)
        .await;

    let later = Bench::after_a_restart(Arc::clone(&bench.world)).await;
    later.service.start_up().await.unwrap();
    later
        .service
        .resume_open_uploads(&later.login)
        .await
        .unwrap();
    later.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(
        later.world.log(&["outcome", "put"]),
        ["outcome", "put SENTINEL a.zh.srt", "outcome"]
    );
}

#[tokio::test(start_paused = true)]
async fn sai_r6_the_video_of_a_share_is_not_uploaded() {
    let bench = Bench::new().await;
    let run = bench
        .start(StartRequest {
            shared: true,
            ..request("a")
        })
        .await;
    let done = bench.until_state(&run.request_id, RunState::Done).await;
    assert_eq!(done.line_count, 24);
    assert_eq!(bench.world.log(&["outcome", "names", "put"]), [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn sai_r9_signing_out_ends_every_step_and_writes_nothing_more() {
    for step in [
        "sound a 60000",
        "listen 60000",
        "translate 180000",
        "outcome",
        "names",
    ] {
        let bench = Bench::new().await;
        bench.world.hold(step);
        bench.start(request("a")).await;
        bench.start(request("b")).await;
        bench.until_event(step).await;
        let writes = || bench.world.log(&["save", "put"]).len();
        if matches!(step, "outcome" | "names") {
            // The other film goes on beside the upload until both wait there.
            bench.until_event("sound b 60000").await;
        }
        bench.sign_out().await;
        let before = writes();
        // The step ends before the clean-up comes: nothing may follow from it.
        bench.world.let_go();
        bench.until_no_run().await;
        bench.service.retain_account(None).await;
        assert!(
            writes() <= before + 1,
            "{step}: at most the write that was under way"
        );
        assert_eq!(puts(&bench), 0, "{step}");
        assert_eq!(
            bench.world.log(&["release", "clear"]).last().unwrap(),
            "clear"
        );
        assert!(!bench.world.log(&["release"]).is_empty(), "{step}");
    }
}

#[tokio::test(start_paused = true)]
async fn sai_r4_empty_parts_list_is_not_ready() {
    let bench = Bench::new().await;
    bench.world.parts.send_replace(Vec::new());
    let refusal = bench.service.start(&bench.login, request("a")).await;
    assert_eq!(refusal, Ok(StartOutcome::PartsMissing));
}

#[tokio::test(start_paused = true)]
async fn sai_r4_a_start_waits_for_its_download_and_runs_without_the_player() {
    let bench = Bench::new().await;
    let missing = || {
        bench
            .world
            .parts
            .send_replace(vec![fakes::part(PartState::Missing)]);
    };
    missing();
    let refusal = bench.service.start(&bench.login, request("a")).await;
    assert_eq!(refusal, Ok(StartOutcome::PartsMissing));

    // A cancelled and a failed download forget the start.
    let download = || {
        bench
            .service
            .download_then_start(&bench.login, None, Some(request("a")))
            .unwrap();
    };
    bench.world.hold("download");
    download();
    bench.until_event("download").await;
    bench.service.cancel_download();
    bench.world.let_go();
    *lock(&bench.world.refused) = Some(("download".into(), DomainError::NetworkFailed));
    download();
    while bench.world.log(&["download"]).len() < 2 {
        tokio::task::yield_now().await;
    }
    *lock(&bench.world.refused) = None;
    assert!(bench.service.watch().borrow().is_empty());

    bench.opened("a");
    bench.world.hold("download");
    download();
    bench.closed("a");
    bench.world.let_go();
    bench.until_event("notice Done").await;
    assert_eq!(bench.world.only_run().state, RunState::Done);
}

#[tokio::test(start_paused = true)]
async fn sai_r8_no_error_or_debug_text_holds_a_line() {
    let bench = Bench::new().await;
    *lock(&bench.world.refused) = Some(("translate 180000".into(), DomainError::FileFailed));
    let outcome = bench.service.start(&bench.login, request("a")).await;
    let run = match &outcome {
        Ok(StartOutcome::Started(run)) => run.clone(),
        refusal => panic!("{refusal:?}"),
    };
    let failed = RunState::Failed(DomainError::FileFailed);
    let snapshot = bench.until_state(&run.request_id, failed).await;
    let stored = bench.world.only_run();
    assert!(stored.lines[0].text.contains("SENTINEL"));
    let text = format!(
        "{:?} {outcome:?} {snapshot:?} {stored:?} {:?}",
        request("a"),
        stored.lines
    );
    assert!(!text.contains("SENTINEL"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn cli_r5_a_translation_keeps_the_hidden_app_alive() {
    let bench = Bench::new().await;
    assert!(!bench.service.busy());
    bench.world.hold("download");
    bench
        .service
        .download_then_start(&bench.login, None, None)
        .unwrap();
    bench.until_event("download").await;
    assert!(bench.service.busy());
    bench.service.cancel_download();
    assert!(!bench.service.busy());
    bench.world.hold("sound a 0");
    let run = bench.start(request("a")).await;
    bench.until_event("sound a 0").await;
    assert!(bench.service.busy());
    bench.world.hold("outcome");
    bench.until_event("outcome").await;
    assert!(bench.service.busy());
    bench.world.let_go();
    bench.until_state(&run.request_id, RunState::Done).await;
    assert!(!bench.service.busy());
}
