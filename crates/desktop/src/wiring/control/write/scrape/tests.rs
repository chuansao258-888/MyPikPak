use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use mypikpak_domain::control::ControlWrite;

use super::super::common::CollectingSink;
use super::*;

struct FakeScrape {
    commit_calls: Arc<AtomicUsize>,
    spawn_calls: Arc<AtomicUsize>,
    preview_outcome: Option<ScrapeProgressEvent>,
    matched_error: Option<DomainError>,
    commit_events: Vec<WriteProgressEvent>,
    commit_error: Option<DomainError>,
}

impl FakeScrape {
    fn new() -> Self {
        Self {
            commit_calls: Arc::new(AtomicUsize::new(0)),
            spawn_calls: Arc::new(AtomicUsize::new(0)),
            preview_outcome: None,
            matched_error: None,
            commit_events: Vec::new(),
            commit_error: None,
        }
    }
}

impl ScrapeContext for FakeScrape {
    fn find_works<'a>(
        &'a self,
        _call: &'a Call<'_>,
        works: &'a [String],
    ) -> super::super::common::WorkIdsFuture<'a> {
        super::super::common::ok_vec_boxed(works)
    }

    fn preview_start_cli<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _request_id: &'a str,
        _folder_ids: Vec<String>,
        events: UnboundedSender<ScrapeJobEvent>,
    ) -> BoxFuture<'a, Result<ScrapeJobStart, DomainError>> {
        let outcome = self.preview_outcome.clone();
        Box::pin(async move {
            if let Some(event) = outcome {
                let _ = events.send(ScrapeJobEvent::Outcome(event));
            }
            Ok(ScrapeJobStart {
                job_id: "job-1".into(),
                created: true,
            })
        })
    }

    fn preview_status<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ScrapeStatus, DomainError>> {
        Box::pin(async { Err(DomainError::OperationNotFound) })
    }

    fn preview_results<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: &'a str,
        _cursor: Option<&'a str>,
        _limit: u32,
    ) -> BoxFuture<'a, Result<ScrapeResultsPage, DomainError>> {
        Box::pin(async {
            Ok(ScrapeResultsPage {
                rows: Vec::new(),
                next_cursor: None,
            })
        })
    }

    fn choose<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: &'a str,
        _folder_id: &'a str,
        _candidate_id: &'a str,
    ) -> BoxFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn matched_ids<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: &'a str,
    ) -> BoxFuture<'a, Result<Vec<String>, DomainError>> {
        let result = match self.matched_error {
            Some(err) => Err(err),
            None => Ok(vec!["folder-1".into()]),
        };
        Box::pin(async move { result })
    }

    fn commit<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: &'a str,
        _folder_ids: &'a [String],
        _overwrite_cover: bool,
        _with_subtitles: bool,
        events: UnboundedSender<WriteProgressEvent>,
    ) -> BoxFuture<'a, Result<Vec<String>, DomainError>> {
        self.commit_calls.fetch_add(1, Ordering::AcqRel);
        let to_send = self.commit_events.clone();
        let error = self.commit_error;
        Box::pin(async move {
            for ev in to_send {
                let _ = events.send(ev);
            }
            match error {
                Some(err) => Err(err),
                None => Ok(vec!["op-1".into()]),
            }
        })
    }

    fn spawn_commit<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: String,
        _folder_ids: Vec<String>,
        _overwrite_cover: bool,
        _with_subtitles: bool,
    ) -> BoxFuture<'a, Result<(), DomainError>> {
        self.spawn_calls.fetch_add(1, Ordering::AcqRel);
        Box::pin(async { Ok(()) })
    }

    fn write_ops_list<'a>(
        &'a self,
        _call: &'a Call<'_>,
    ) -> BoxFuture<'a, Result<Vec<WriteOp>, DomainError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn call() -> Call<'static> {
    Call {
        session_id: "s-1",
        account_scope: "a-1",
    }
}

#[tokio::test]
async fn cli_r18_scrape_apply_without_a_yes_does_nothing() {
    let ctx = FakeScrape::new();
    let mut sink = CollectingSink::new();
    let request = ControlRequest::ScrapeApply {
        write: super::super::common::unconfirmed_write("r-1"),
        job: "job-1".into(),
        works: vec!["folder-1".into()],
        overwrite_cover: false,
        subtitles: false,
        confirmed: false,
        wait: ControlWait::Done,
    };
    let (outcome, _) = run(&ctx, &call(), &request, &mut sink).await;
    super::super::common::assert_confirmation_required(outcome, &sink);
    assert_eq!(ctx.commit_calls.load(Ordering::Acquire), 0);
    assert_eq!(ctx.spawn_calls.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn cli_r18_a_source_with_a_window_is_told() {
    let mut ctx = FakeScrape::new();
    ctx.preview_outcome = Some(ScrapeProgressEvent {
        attempt: 1,
        session_id: "s-1".into(),
        job_id: "job-1".into(),
        folder_id: "folder-1".into(),
        outcome: ScrapeOutcome::Failed("scrape_check_required".into()),
        refused_by: Some(ScrapeSourceKind::JavLibrary),
        retry_after_ms: None,
    });
    let mut sink = CollectingSink::new();
    let request = ControlRequest::ScrapePreview {
        write: ControlWrite {
            request_id: "r-2".into(),
            dry_run: false,
        },
        works: vec!["folder-1".into()],
        wait: ControlWait::Done,
    };
    let (outcome, items) = run(&ctx, &call(), &request, &mut sink).await;
    assert_eq!(items, 1);
    assert!(matches!(
        outcome,
        ControlOutcome::Data(ControlData::Job { id, rows: 1, more: false }) if id == "job-1"
    ));
    assert_eq!(sink.rows.len(), 1);
    match &sink.rows[0] {
        ControlRow::Scrape(row) => {
            assert_eq!(row.work, "folder-1");
            assert_eq!(row.state, "needs_window");
        }
        other => panic!("expected scrape row, got {other:?}"),
    }
}

#[tokio::test]
async fn cli_scrape_apply_queued_refuses_a_lost_job() {
    let mut ctx = FakeScrape::new();
    ctx.matched_error = Some(DomainError::OperationNotFound);
    let mut sink = CollectingSink::new();
    let request = ControlRequest::ScrapeApply {
        write: ControlWrite {
            request_id: "r-lost".into(),
            dry_run: false,
        },
        job: "job-gone".into(),
        works: vec!["folder-1".into()],
        overwrite_cover: false,
        subtitles: false,
        confirmed: true,
        wait: ControlWait::Queued,
    };
    let (outcome, _) = run(&ctx, &call(), &request, &mut sink).await;
    match outcome {
        ControlOutcome::Error(err) => assert_eq!(err.code, ControlErrorCode::NotFound),
        ControlOutcome::Data(_) => panic!("expected not_found"),
    }
    assert_eq!(ctx.spawn_calls.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn cli_scrape_apply_tells_what_was_written() {
    let mut ctx = FakeScrape::new();
    ctx.commit_events = vec![
        WriteProgressEvent {
            folder_id: "folder-1".into(),
            session_id: "s-1".into(),
            job_id: "job-1".into(),
            op_id: "op-1".into(),
            step: WriteOpStep::Done,
            error_code: None,
        },
        WriteProgressEvent {
            folder_id: "folder-2".into(),
            session_id: "s-1".into(),
            job_id: "job-1".into(),
            op_id: "op-2".into(),
            step: WriteOpStep::Failed,
            error_code: Some("network_failed".into()),
        },
    ];
    ctx.commit_error = Some(DomainError::NetworkFailed);
    let mut sink = CollectingSink::new();
    let request = ControlRequest::ScrapeApply {
        write: ControlWrite {
            request_id: "r-partial".into(),
            dry_run: false,
        },
        job: "job-1".into(),
        works: vec!["folder-1".into(), "folder-2".into()],
        overwrite_cover: false,
        subtitles: false,
        confirmed: true,
        wait: ControlWait::Done,
    };
    let (outcome, emitted) = run(&ctx, &call(), &request, &mut sink).await;
    super::super::common::assert_error_code(outcome, ControlErrorCode::PartFailed);
    assert_eq!(emitted, 2);
    assert_eq!(sink.rows.len(), 2);
}
