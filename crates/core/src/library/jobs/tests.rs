use super::events::ScrapeOwner;
use super::state::{Job, Sink};
use crate::library::{ScrapeJobEvent, ScrapePlacement, ScrapeStage};
use mypikpak_domain::{error::DomainError, library::*};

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
fn cli_r18_a_second_preview_is_busy() {
    use super::state::Jobs;

    let jobs = Jobs::default();
    let (first, started) = jobs
        .join(
            "session",
            1,
            "job-1",
            Some("req-1"),
            &["folder-a".into()],
            ScrapePlacement::Back,
            ScrapeOwner::Cli,
            100,
            Sink::Ordered(tokio::sync::mpsc::unbounded_channel().0),
        )
        .unwrap();
    assert_eq!(first, "job-1");
    assert!(started.is_some());

    // B8: a second CLI preview does not join an open CLI job.
    let err = jobs
        .join(
            "session",
            1,
            "job-2",
            Some("req-2"),
            &["folder-b".into()],
            ScrapePlacement::Back,
            ScrapeOwner::Cli,
            101,
            Sink::Ordered(tokio::sync::mpsc::unbounded_channel().0),
        )
        .err();
    assert_eq!(err, Some(DomainError::RequestConflict));

    // Replaying the same request_id returns the open job without conflict.
    let (replay, started) = jobs
        .join(
            "session",
            1,
            "job-3",
            Some("req-1"),
            &["folder-a".into()],
            ScrapePlacement::Back,
            ScrapeOwner::Cli,
            102,
            Sink::Ordered(tokio::sync::mpsc::unbounded_channel().0),
        )
        .unwrap();
    assert_eq!(replay, "job-1");
    assert!(started.is_none());

    // B8: a page opening while a CLI job runs joins it as before.
    let (joined, started) = jobs
        .join(
            "session",
            1,
            "page-job",
            Some("page-req"),
            &["folder-c".into()],
            ScrapePlacement::Front,
            ScrapeOwner::Page,
            103,
            Sink::Ordered(tokio::sync::mpsc::unbounded_channel().0),
        )
        .unwrap();
    assert_eq!(joined, "job-1");
    assert!(started.is_none());
}

#[test]
fn cli_r18_the_panel_ends_only_its_own_job() {
    use super::state::Jobs;

    let jobs = Jobs::default();
    let (id, _) = jobs
        .join(
            "session",
            1,
            "cli-job",
            Some("req-cli"),
            &["folder".into()],
            ScrapePlacement::Back,
            ScrapeOwner::Cli,
            100,
            Sink::Ordered(tokio::sync::mpsc::unbounded_channel().0),
        )
        .unwrap();
    assert_eq!(id, "cli-job");

    // B14: closing the panel calls drop_job (Page owner only), so the CLI job stays open.
    jobs.drop_job("session", "cli-job");
    assert!(
        jobs.access("session", 1, Some("cli-job"), |_| Ok(()))
            .is_ok()
    );

    // Ending with the CLI owner drops it.
    jobs.drop_job_by("session", "cli-job", ScrapeOwner::Cli);
    assert_eq!(
        jobs.access("session", 1, Some("cli-job"), |_| Ok(())),
        Err(DomainError::OperationNotFound)
    );
}

#[test]
fn cli_r18_an_open_preview_keeps_the_app() {
    use super::state::Jobs;

    let jobs = Jobs::default();
    assert_eq!(jobs.active_work_count(0, 600_000), 0);
    jobs.join(
        "session",
        1,
        "cli-job",
        Some("req-cli"),
        &["folder".into()],
        ScrapePlacement::Back,
        ScrapeOwner::Cli,
        1_000,
        Sink::Ordered(tokio::sync::mpsc::unbounded_channel().0),
    )
    .unwrap();
    // Used 599_999 ms ago: still keeps the hidden app alive.
    assert_eq!(jobs.active_work_count(600_999, 600_000), 1);
    // At 600_000 ms unused: expired and dropped so a hidden app may end.
    assert_eq!(jobs.active_work_count(601_000, 600_000), 0);
    assert_eq!(
        jobs.access("session", 1, Some("cli-job"), |_| Ok(())),
        Err(DomainError::OperationNotFound)
    );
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
            ScrapeOwner::Page,
            0,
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

fn candidate(id: &str, fanart: &str) -> ScrapeCandidate {
    ScrapeCandidate {
        candidate_id: id.into(),
        source: ScrapeSourceKind::Dmm,
        metadata: NfoMetadata {
            fanart: fanart.into(),
            ..Default::default()
        },
        diff: ScrapeDiff::default(),
        cover: if fanart.is_empty() {
            CoverSource::NoOfficialCover
        } else {
            CoverSource::DmmOfficialHd
        },
    }
}

#[tokio::test]
async fn lc84_r6_a_cover_is_read_through_the_lane_of_its_site() {
    use super::preview::{PreviewQueue, candidate_picture_bytes};
    use crate::library::{
        ports::{HttpRequest, HttpResponse, LibraryFuture, ScrapeHttp, ScrapeSource, Site},
        scrape::{
            queue::{Sources, tests::FixedCovers},
            throttle::{Diagnostics, ThrottledHttp},
        },
    };
    use std::{sync::Arc, time::Duration};

    struct NoSource;
    impl ScrapeSource for NoSource {
        fn lookup<'a>(
            &'a self,
            _: &'a dyn ScrapeHttp,
            _: &'a str,
        ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    struct NoHttp;
    impl ScrapeHttp for NoHttp {
        fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            Box::pin(async { Err(DomainError::NetworkFailed) })
        }
    }
    impl Diagnostics for NoHttp {
        fn record(&self, _: Site, _: u16, _: Duration) {}
    }

    let cover = Arc::new(FixedCovers {
        picture: b"jpeg",
        ..Default::default()
    });
    let transport = Arc::new(NoHttp);
    let queue = PreviewQueue {
        sources: Sources {
            primary: Arc::new(NoSource),
            fallback: None,
            covers: cover.clone(),
        },
        http: Arc::new(ThrottledHttp::new(transport.clone(), transport)),
    };
    let url = "https://example.invalid/candidate.jpg".to_owned();
    assert_eq!(
        candidate_picture_bytes(&queue, url.clone()).await.unwrap(),
        b"jpeg".to_vec()
    );
    assert_eq!(*cover.asked.lock().unwrap(), vec![url]);
}

#[test]
fn lc84_r6_a_candidate_without_cover_has_no_handle() {
    let (tx, _) = tokio::sync::mpsc::unbounded_channel();
    let (mut job, _, _) = Job::new("session", 1, "job", &["folder".into()], Sink::Ordered(tx));
    job.finish(
        "folder",
        1,
        ScrapeOutcome::Ambiguous(vec![candidate("plain", "")]),
        None,
    );
    assert_eq!(job.candidate_cover("folder", "plain"), Ok(None));
    assert_eq!(
        job.candidate_cover_presence("folder").unwrap(),
        vec![("plain".into(), false)]
    );
}

#[test]
fn lc84_r6_a_foreign_job_or_candidate_is_refused() {
    use super::state::Jobs;

    let jobs = Jobs::default();
    let (_, started) = jobs
        .join(
            "session",
            1,
            "job",
            None,
            &["folder".into()],
            ScrapePlacement::Back,
            ScrapeOwner::Page,
            0,
            Sink::Ordered(tokio::sync::mpsc::unbounded_channel().0),
        )
        .unwrap();
    assert!(started.is_some());
    jobs.access("session", 1, Some("job"), |job| {
        job.finish(
            "folder",
            1,
            ScrapeOutcome::Ambiguous(vec![candidate("pick", "https://example.invalid/cover.jpg")]),
            None,
        );
        Ok(())
    })
    .unwrap();

    assert!(matches!(
        jobs.access("session", 1, Some("foreign"), |job| {
            job.candidate_cover("folder", "pick")
        }),
        Err(DomainError::OperationNotFound)
    ));
    assert!(matches!(
        jobs.access("other-session", 1, Some("job"), |job| {
            job.candidate_cover("folder", "pick")
        }),
        Err(DomainError::OperationNotFound)
    ));
    assert_eq!(
        jobs.access("session", 1, Some("job"), |job| {
            job.candidate_cover("folder", "foreign")
        }),
        Err(DomainError::InvalidInput)
    );
}
