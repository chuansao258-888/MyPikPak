use super::state::{Job, Sink};
use crate::library::{ScrapeJobEvent, ScrapePlacement, ScrapeStage};
use mypikpak_domain::library::*;

#[test]
fn lib_b31_reordered_early_and_late_events_are_dropped() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (mut job, _, _batches) =
        Job::new("session", 1, "job", &["folder".into()], Sink::Ordered(tx));
    job.stage("folder", 2, ScrapeStage::Metadata, None);
    job.stage("folder", 1, ScrapeStage::Cover, None);
    job.stage("folder", 1, ScrapeStage::Metadata, None);
    job.stage("folder", 1, ScrapeStage::Cover, None);
    job.finish("folder", 1, ScrapeOutcome::NotFound, None);
    job.stage("folder", 1, ScrapeStage::Cover, None);
    job.retry(&["folder".into()]).unwrap();
    job.finish("folder", 1, ScrapeOutcome::NotFound, None);
    job.stage("folder", 2, ScrapeStage::Metadata, None);
    job.finish("folder", 2, ScrapeOutcome::NotFound, None);
    let mut got = vec![];
    while let Ok(event) = rx.try_recv() {
        got.push(match event {
            ScrapeJobEvent::Stage(event) => (event.attempt, Some(event.stage)),
            ScrapeJobEvent::Outcome(event) => (event.attempt, None),
        });
    }
    assert_eq!(
        got,
        [
            (1, Some(ScrapeStage::Metadata)),
            (1, Some(ScrapeStage::Cover)),
            (1, None),
            (2, Some(ScrapeStage::Metadata)),
            (2, None),
        ]
    );
}

#[test]
fn lib_b31_choose_and_retry_start_distinct_attempts() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (mut job, _, _batches) = Job::new(
        "session",
        1,
        "job",
        &["choice".into(), "failed".into()],
        Sink::Ordered(tx),
    );
    let candidate = ScrapeCandidate {
        candidate_id: "pick".into(),
        source: ScrapeSourceKind::Dmm,
        metadata: NfoMetadata::default(),
        diff: ScrapeDiff::default(),
        cover: CoverSource::NoOfficialCover,
    };
    job.finish(
        "choice",
        1,
        ScrapeOutcome::Ambiguous(vec![candidate.clone()]),
        None,
    );
    job.finish("failed", 1, ScrapeOutcome::NotFound, None);
    assert!(job.retry(&["choice".into(), "failed".into()]).is_err());
    job.retry(&["failed".into()]).unwrap();
    assert!(job.choose("failed", "pick").is_err());
    job.choose("choice", "pick").unwrap();
    assert!(rx.try_recv().is_ok());
    assert!(rx.try_recv().is_ok());
    let ScrapeJobEvent::Outcome(chosen) = rx.try_recv().unwrap() else {
        panic!("expected outcome")
    };
    assert_eq!((chosen.folder_id.as_str(), chosen.attempt), ("choice", 2));
    assert!(matches!(chosen.outcome, ScrapeOutcome::Matched(hit) if *hit == candidate));
}

#[test]
fn lib_b33b_a_finished_job_forgets_its_request_id() {
    use super::state::Jobs;
    let jobs = Jobs::default();
    let join = |id: &str, request: Option<&str>| {
        jobs.join(
            "session",
            1,
            id,
            request,
            &["folder".into()],
            ScrapePlacement::Back,
            Sink::Ordered(tokio::sync::mpsc::unbounded_channel().0),
        )
        .unwrap()
    };
    assert_eq!(join("first", Some("req")).0, "first");
    jobs.drop_job("session", "first");
    let (id, started) = join("second", Some("req"));
    assert_eq!(id, "second");
    assert!(started.is_some());
    jobs.take("session", 1, "second", "folder");
    let (id, started) = join("third", Some("req"));
    assert_eq!(id, "third");
    assert!(started.is_some());
    jobs.drop_session(1);
}

#[test]
fn lib_b32_session_change_releases_the_answer_memory() {
    use super::state::Jobs;
    use std::sync::Arc;
    let jobs = Jobs::default();
    let start = |session, epoch| {
        let tx = tokio::sync::mpsc::unbounded_channel().0;
        jobs.start(session, epoch, "job", &["folder".into()], Sink::Ordered(tx))
            .unwrap()
    };
    let memory = start("first", 1).memory;
    jobs.drop_job("first", "job");
    assert!(Arc::ptr_eq(&memory, &start("first", 1).memory));
    jobs.drop_session(1);
    assert_eq!(Arc::strong_count(&memory), 1);
    assert!(!Arc::ptr_eq(&memory, &start("second", 2).memory));
}
