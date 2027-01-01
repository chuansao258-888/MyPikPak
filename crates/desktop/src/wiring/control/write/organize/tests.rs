use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use mypikpak_domain::{
    control::ControlWrite,
    library::{FamilyNumber, OrganizeEntry, OrganizeEntryKind},
};

use super::super::common::CollectingSink;
use super::*;

struct FakeOrganize {
    start_calls: Arc<AtomicUsize>,
    page_calls: Arc<AtomicUsize>,
    pages: Vec<OrganizePlanPage>,
    start_events: Vec<OrganizeProgressEvent>,
    status_view: Option<OrganizeStatusView>,
}

impl FakeOrganize {
    fn new(pages: Vec<OrganizePlanPage>) -> Self {
        Self {
            start_calls: Arc::new(AtomicUsize::new(0)),
            page_calls: Arc::new(AtomicUsize::new(0)),
            pages,
            start_events: Vec::new(),
            status_view: None,
        }
    }
}

fn sample_row(number: &str) -> DomainOrganizeRow {
    DomainOrganizeRow {
        key: FamilyNumber {
            family: "ABC".into(),
            number: number.into(),
        },
        decision: OrganizeDecision::OwnFolder,
        reason: None,
        ticked: true,
        shape: None,
        unit_id: Some(format!("unit-{number}")),
        target_folder_name: Some(format!("ABC-{number}")),
        entries: vec![OrganizeEntry {
            entry_id: format!("e-{number}"),
            parent_id: "src-1".into(),
            name: format!("ABC-{number}.mp4"),
            kind: OrganizeEntryKind::Video,
            size_bytes: Some(1),
        }],
        mismatch: None,
    }
}

impl OrganizeContext for FakeOrganize {
    fn find_works<'a>(
        &'a self,
        _c: &'a Call<'_>,
        w: &'a [String],
    ) -> super::super::common::WorkIdsFuture<'a> {
        super::super::common::ok_vec_boxed(w)
    }

    fn resolve_folder<'a>(
        &'a self,
        _call: &'a Call<'_>,
        folder: &'a str,
    ) -> BoxFuture<'a, Result<String, ControlError>> {
        let id = folder.to_owned();
        Box::pin(async move { Ok(id) })
    }

    fn organize_preview<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _folder_ids: Vec<String>,
        destination_id: String,
        all_together: bool,
    ) -> BoxFuture<'a, Result<OrganizePlanStart, DomainError>> {
        let first = self.pages.first().cloned().unwrap_or(OrganizePlanPage {
            rows: Vec::new(),
            next_cursor: None,
        });
        Box::pin(async move {
            Ok(OrganizePlanStart {
                plan_id: "plan-1".into(),
                destination_id,
                all_together,
                total: 3,
                ready: 3,
                left_out: 0,
                page: first,
                notices: Vec::new(),
                metadata_kept: Vec::new(),
            })
        })
    }

    fn organize_plan_page<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _plan_id: &'a str,
        cursor: Option<&'a str>,
        _limit: u32,
    ) -> BoxFuture<'a, Result<OrganizePlanPage, DomainError>> {
        self.page_calls.fetch_add(1, Ordering::AcqRel);
        let index = cursor.and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
        let page = self.pages.get(index).cloned().unwrap_or(OrganizePlanPage {
            rows: Vec::new(),
            next_cursor: None,
        });
        Box::pin(async move { Ok(page) })
    }

    fn organize_start<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _plan_id: &'a str,
        _selected_rows: Option<Vec<String>>,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>> {
        self.start_calls.fetch_add(1, Ordering::AcqRel);
        let to_send = self.start_events.clone();
        Box::pin(async move {
            if let Some(tx) = events {
                for ev in to_send {
                    let _ = tx.send(ev);
                }
            }
            Ok("run-1".into())
        })
    }

    fn entry_paths<'a>(
        &'a self,
        _call: &'a Call<'_>,
        ids: Vec<String>,
    ) -> BoxFuture<'a, std::collections::HashMap<String, String>> {
        let mut map = std::collections::HashMap::new();
        for id in ids {
            match id.as_str() {
                "src-1" => {
                    map.insert(id, "/Inbox".to_owned());
                }
                "dest-1" => {
                    map.insert(id, "/Library".to_owned());
                }
                "folder-1" => {
                    map.insert(id, "/Inbox/ABC-001".to_owned());
                }
                _ => {}
            }
        }
        Box::pin(async move { map })
    }

    fn organize_status<'a>(
        &'a self,
        _call: &'a Call<'_>,
    ) -> BoxFuture<'a, Result<Option<OrganizeStatusView>, DomainError>> {
        let view = self.status_view.clone();
        Box::pin(async move { Ok(view) })
    }

    fn organize_stop<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _run_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }

    fn organize_resume<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>> {
        Box::pin(async { Ok("run-1".into()) })
    }

    fn organize_undo<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>> {
        Box::pin(async { Ok("run-1".into()) })
    }
}

fn call() -> Call<'static> {
    Call {
        session_id: "s-1",
        account_scope: "a-1",
    }
}

#[tokio::test]
async fn cli_r18_organize_run_without_a_yes_does_nothing() {
    let ctx = FakeOrganize::new(Vec::new());
    let mut sink = CollectingSink::new();
    let request = ControlRequest::OrganizeRun {
        write: super::super::common::unconfirmed_write("r-1"),
        plan: "plan-1".into(),
        rows: None,
        confirmed: false,
        wait: ControlWait::Done,
    };
    let outcome = run(&ctx, &call(), &request, &mut sink).await.0;
    super::super::common::assert_confirmation_required(outcome, &sink);
    assert_eq!(ctx.start_calls.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn cli_r18_an_organize_plan_lists_every_row() {
    let pages = vec![
        OrganizePlanPage {
            rows: vec![sample_row("001"), sample_row("002")],
            next_cursor: Some("1".into()),
        },
        OrganizePlanPage {
            rows: vec![sample_row("003")],
            next_cursor: None,
        },
    ];
    let ctx = FakeOrganize::new(pages);
    let mut sink = CollectingSink::new();
    let request = ControlRequest::OrganizePlan {
        write: ControlWrite {
            request_id: "r-2".into(),
            dry_run: false,
        },
        works: vec!["folder-1".into()],
        folder: "dest-1".into(),
        all_together: false,
    };
    let (outcome, items) = run(&ctx, &call(), &request, &mut sink).await;
    assert_eq!(items, 3);
    assert_eq!(ctx.page_calls.load(Ordering::Acquire), 1);
    assert!(matches!(
        outcome,
        ControlOutcome::Data(ControlData::Job { id, rows: 3, more: false }) if id == "plan-1"
    ));
    assert_eq!(sink.rows.len(), 3);
    let ids: Vec<&str> = sink
        .rows
        .iter()
        .map(|row| match row {
            ControlRow::Organize(row) => row.id.as_str(),
            other => panic!("expected organize row, got {other:?}"),
        })
        .collect();
    assert_eq!(ids, vec!["ABC|001", "ABC|002", "ABC|003"]);
    if let ControlRow::Organize(first) = &sink.rows[0] {
        assert_eq!(first.from, "/Inbox");
        assert_eq!(first.to, "/Library/ABC-001");
    } else {
        panic!("expected organize row");
    }
}

#[tokio::test]
async fn cli_organize_run_tells_its_failures() {
    let mut ctx = FakeOrganize::new(Vec::new());
    ctx.start_events = vec![OrganizeProgressEvent {
        session_id: "s-1".into(),
        run_id: "run-1".into(),
        seq: 1,
        status: OrganizeRunStatus::Done,
        total: 2,
        done: 1,
        moved: 1,
        skipped: 0,
        failed: 1,
        error_code: None,
    }];
    ctx.status_view = Some(OrganizeStatusView {
        seq: 1,
        run: mypikpak_domain::library::OrganizeRun {
            run_id: "run-1".into(),
            plan_id: "plan-1".into(),
            status: OrganizeRunStatus::Done,
            destination_id: "dest-1".into(),
            all_together: false,
            created_at: 0,
            started_at: 0,
            updated_at: 0,
            finished_at: Some(1),
            error_code: None,
            resume_at: None,
        },
        counts: mypikpak_domain::library::OrganizeRunCounts::default(),
        current_name: None,
        can_undo: false,
        issues: vec![mypikpak_domain::library::OrganizeIssue {
            group_key: "ABC|002".into(),
            name: "ABC-002".into(),
            outcome: mypikpak_domain::library::OrganizeIssueOutcome::Failed,
            reason: "name_taken".into(),
        }],
        issues_total: 1,
        undo: mypikpak_domain::library::OrganizeUndoResult::default(),
    });
    let mut sink = CollectingSink::new();
    let request = ControlRequest::OrganizeRun {
        write: ControlWrite {
            request_id: "r-fail".into(),
            dry_run: false,
        },
        plan: "plan-1".into(),
        rows: None,
        confirmed: true,
        wait: ControlWait::Done,
    };
    let (outcome, _) = run(&ctx, &call(), &request, &mut sink).await;
    super::super::common::assert_error_code(outcome, ControlErrorCode::PartFailed);
    assert_eq!(sink.rows.len(), 1);
    match &sink.rows[0] {
        ControlRow::Organize(row) => {
            assert_eq!(row.id, "ABC|002");
            assert_eq!(row.reason.as_deref(), Some("name_taken"));
        }
        other => panic!("expected organize row, got {other:?}"),
    }
}
