use super::*;
use std::sync::Mutex;

fn call() -> Call<'static> {
    Call {
        session_id: "s-1",
        account_scope: "acct-1",
    }
}

fn write_req(dry_run: bool) -> ControlWrite {
    ControlWrite {
        request_id: "req-t1".into(),
        dry_run,
    }
}

use super::super::common::CollectingSink;

#[derive(Default)]
struct FakeTrash {
    resolve_calls: Mutex<usize>,
    remove_calls: Mutex<usize>,
    list_calls: Mutex<usize>,
    restore_result: Mutex<Option<Result<RestoreOutcome, DomainError>>>,
}

impl TrashContext for FakeTrash {
    fn resolve_for_write_cached<'a>(
        &'a self,
        _session_id: &'a str,
        address: &'a str,
        _cache: &'a mut WriteFolderCache,
    ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
        *self.resolve_calls.lock().unwrap() += 1;
        let segment = address.to_owned();
        Box::pin(async move { Err(ResolveError::NotFound { segment }) })
    }

    fn get_entry<'a>(
        &'a self,
        _session_id: &'a str,
        _id: &'a EntryId,
    ) -> BoxFuture<'a, Result<DriveEntryDetail, DomainError>> {
        Box::pin(async { Err(DomainError::DriveNotFound) })
    }

    fn move_to_trash<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        entry_ids: Vec<EntryId>,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>> {
        *self.remove_calls.lock().unwrap() += entry_ids.len();
        Box::pin(async { Ok(Vec::new()) })
    }

    fn list_trash<'a>(
        &'a self,
        _session_id: &'a str,
        query: TrashListQuery,
    ) -> BoxFuture<'a, Result<TrashListOutcome, DomainError>> {
        let mut calls = self.list_calls.lock().unwrap();
        *calls += 1;
        let page_num = *calls;
        drop(calls);
        let items = (0..2)
            .map(|i| TrashEntry {
                id: EntryId(format!("t-{page_num}-{i}")),
                name: format!("file-{page_num}-{i}.mkv"),
                kind: mypikpak_domain::drive::EntryKind::File,
                category: EntryCategory::Video,
                size_bytes: Some(1),
                purge_at: None,
                original_parent_id: None,
                original_path_label: String::new(),
                retention_label: None,
            })
            .collect();
        let next_cursor = if query.cursor.as_deref() == Some("done") {
            None
        } else {
            Some(format!("c-{page_num}"))
        };
        Box::pin(async move {
            Ok(TrashListOutcome {
                page: mypikpak_domain::trash::TrashPage { items, next_cursor },
                scope: mypikpak_domain::trash::TrashScope {
                    discovered_total_count: 100,
                    scope_epoch: 1,
                },
            })
        })
    }

    fn restore_entries<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        _entry_ids: Vec<EntryId>,
        _target: Option<EntryId>,
    ) -> BoxFuture<'a, Result<RestoreOutcome, DomainError>> {
        let result = self
            .restore_result
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| Ok(RestoreOutcome::Restored(Vec::new())));
        Box::pin(async move { result })
    }

    fn pending_receipt(
        &self,
        _session_id: &str,
        _request_id: &str,
    ) -> Result<MutationReceiptId, DomainError> {
        Err(DomainError::OperationNotFound)
    }
}

#[tokio::test]
async fn cli_r8_rm_without_a_yes_does_nothing() {
    let ctx = FakeTrash::default();
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Rm {
            write: write_req(false),
            items: vec!["/a.mkv".into()],
            confirmed: false,
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => {
            assert_eq!(error.code, ControlErrorCode::ConfirmationRequired);
        }
        ControlOutcome::Data(_) => panic!("expected confirmation_required"),
    }
    assert_eq!(*ctx.resolve_calls.lock().unwrap(), 0);
    assert_eq!(*ctx.remove_calls.lock().unwrap(), 0);
}

#[test]
fn cli_r7_the_wiring_names_no_permanent_delete() {
    const FORBIDDEN: [&str; 3] = [
        concat!("delete_", "permanently"),
        concat!("issue_", "confirmation"),
        concat!("empty_", "trash"),
    ];
    fn visit(dir: &std::path::Path) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(&path);
            } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                let source = std::fs::read_to_string(&path).unwrap();
                for needle in FORBIDDEN {
                    assert!(
                        !source.contains(needle),
                        "CLI-R7 violation: {needle} found in {}",
                        path.display()
                    );
                }
            }
        }
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wiring/control");
    visit(&dir);
}

#[tokio::test]
async fn cli_trash_restore_tells_each_unknown_id() {
    let ctx = FakeTrash::default();
    *ctx.restore_result.lock().unwrap() = Some(Ok(RestoreOutcome::Restored(vec![
        BatchItemResult {
            entry_id: EntryId("ok-1".into()),
            name: "ok.mkv".into(),
            outcome: MutationOutcome::Succeeded,
            final_name: None,
            code: None,
            receipt: None,
        },
        BatchItemResult {
            entry_id: EntryId("bad-1".into()),
            name: String::new(),
            outcome: MutationOutcome::Failed,
            final_name: None,
            code: Some("trash_not_found".into()),
            receipt: None,
        },
    ])));
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::TrashRestore {
            write: write_req(false),
            ids: vec!["ok-1".into(), "bad-1".into(), "missing-2".into()],
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => assert_eq!(error.code, ControlErrorCode::PartFailed),
        ControlOutcome::Data(_) => panic!("expected part_failed"),
    }
    let failed: Vec<&ItemRow> = sink
        .rows
        .iter()
        .filter_map(|row| match row {
            ControlRow::Item(item) => Some(item),
            _ => None,
        })
        .collect();
    assert_eq!(failed.len(), 2);
    assert_eq!(failed[0].item, "bad-1");
    assert_eq!(failed[0].code, Some(ControlErrorCode::NotFound));
    assert_eq!(failed[1].item, "missing-2");
    assert_eq!(failed[1].code, Some(ControlErrorCode::NotFound));
}

#[tokio::test]
async fn cli_trash_list_reads_only_what_it_shows() {
    let ctx = FakeTrash::default();
    let mut sink = CollectingSink::default();
    let (outcome, emitted) = run(
        &ctx,
        &call(),
        &ControlRequest::TrashList { limit: Some(3) },
        &mut sink,
    )
    .await;
    assert_eq!(
        outcome,
        ControlOutcome::Data(ControlData::Listed {
            rows: 3,
            more: true,
        })
    );
    assert_eq!(emitted, 3);
    // 2 items per page -> stops right after page 2 (4 items > limit 3).
    assert_eq!(*ctx.list_calls.lock().unwrap(), 2);
}
