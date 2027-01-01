use super::*;
use mypikpak_domain::drive::DriveAncestor;
use std::sync::Mutex;

fn call() -> Call<'static> {
    Call {
        session_id: "s-1",
        account_scope: "acct-1",
    }
}

fn write_req(dry_run: bool) -> ControlWrite {
    ControlWrite {
        request_id: "req-1".into(),
        dry_run,
    }
}

fn make_entry(id: &str, name: &str, kind: EntryKind) -> DriveEntry {
    DriveEntry {
        id: EntryId(id.into()),
        name: name.into(),
        kind,
        category: if kind == EntryKind::Folder {
            EntryCategory::Folder
        } else {
            EntryCategory::Video
        },
        size_bytes: if kind == EntryKind::Folder {
            None
        } else {
            Some(12)
        },
        content_hash: None,
        modified_at: None,
        created_at: None,
        width: None,
        height: None,
        starred: false,
    }
}

fn make_detail(entry: DriveEntry, ancestors: Vec<(&str, &str)>) -> DriveEntryDetail {
    DriveEntryDetail {
        entry,
        location_path: ancestors
            .into_iter()
            .map(|(id, name)| DriveAncestor {
                id: Some(EntryId(id.into())),
                name: name.into(),
            })
            .collect(),
        created_at: None,
        folder_stats: None,
        add_source: None,
        source_link: None,
    }
}

use super::super::common::CollectingSink;

type FolderMap = HashMap<Option<String>, Result<Vec<DriveEntry>, DomainError>>;
type MoveBatch = (Vec<EntryId>, Option<EntryId>);
type MoveOutcome = Result<Vec<BatchItemResult>, DomainError>;

#[derive(Default)]
struct FakeDrive {
    resolved: Mutex<HashMap<String, Result<ResolvedPath, ResolveError>>>,
    folders: Mutex<FolderMap>,
    details: Mutex<HashMap<String, DriveEntryDetail>>,
    created: Mutex<Vec<(Option<EntryId>, String)>>,
    renamed: Mutex<Vec<(EntryId, String)>>,
    moved: Mutex<Vec<MoveBatch>>,
    copied: Mutex<Vec<MoveBatch>>,
    create_result: Mutex<Option<Result<FolderCreateOutcome, DomainError>>>,
    move_result: Mutex<Option<MoveOutcome>>,
    receipt: Mutex<Option<MutationReceiptId>>,
}

impl FakeDrive {
    fn write_calls(&self) -> usize {
        self.created.lock().unwrap().len()
            + self.renamed.lock().unwrap().len()
            + self.moved.lock().unwrap().len()
            + self.copied.lock().unwrap().len()
    }
}

impl DriveContext for FakeDrive {
    fn resolve_for_write_cached<'a>(
        &'a self,
        _session_id: &'a str,
        address: &'a str,
        _cache: &'a mut WriteFolderCache,
    ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
        let map = self.resolved.lock().unwrap();
        let result = match map.get(address) {
            Some(Ok(ResolvedPath::Root)) => Ok(ResolvedPath::Root),
            Some(Ok(ResolvedPath::Entry(e))) => Ok(ResolvedPath::Entry(e.clone())),
            Some(Err(ResolveError::InvalidAddress)) => Err(ResolveError::InvalidAddress),
            Some(Err(ResolveError::NotFound { segment })) => Err(ResolveError::NotFound {
                segment: segment.clone(),
            }),
            Some(Err(ResolveError::Ambiguous { segment, ids })) => Err(ResolveError::Ambiguous {
                segment: segment.clone(),
                ids: ids.clone(),
            }),
            Some(Err(ResolveError::Service(error))) => Err(ResolveError::Service(*error)),
            None => Err(ResolveError::NotFound {
                segment: address.to_owned(),
            }),
        };
        Box::pin(async move { result })
    }

    fn list_folder_strict<'a>(
        &'a self,
        _session_id: &'a str,
        folder: Option<&'a EntryId>,
    ) -> BoxFuture<'a, Result<Vec<DriveEntry>, DomainError>> {
        let key = folder.map(|id| id.0.clone());
        let result = self
            .folders
            .lock()
            .unwrap()
            .get(&key)
            .cloned()
            .unwrap_or_else(|| Ok(Vec::new()));
        Box::pin(async move { result })
    }

    fn get_entry<'a>(
        &'a self,
        _session_id: &'a str,
        id: &'a EntryId,
    ) -> BoxFuture<'a, Result<DriveEntryDetail, DomainError>> {
        let result = self
            .details
            .lock()
            .unwrap()
            .get(&id.0)
            .cloned()
            .ok_or(DomainError::DriveNotFound);
        Box::pin(async move { result })
    }

    fn create_folder<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        parent_id: Option<EntryId>,
        name: String,
    ) -> BoxFuture<'a, Result<FolderCreateOutcome, DomainError>> {
        self.created.lock().unwrap().push((parent_id, name.clone()));
        let result = self
            .create_result
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| {
                Ok(FolderCreateOutcome::Created(make_entry(
                    &format!("new-{name}"),
                    &name,
                    EntryKind::Folder,
                )))
            });
        Box::pin(async move { result })
    }

    fn rename_entry<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        entry_id: EntryId,
        new_name: String,
    ) -> BoxFuture<'a, Result<RenameOutcome, DomainError>> {
        self.renamed
            .lock()
            .unwrap()
            .push((entry_id.clone(), new_name.clone()));
        let updated = make_entry(&entry_id.0, &new_name, EntryKind::File);
        Box::pin(async move { Ok(RenameOutcome::Renamed(updated)) })
    }

    fn move_entries_with_hints<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
        _hints: MoveHints,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>> {
        self.moved.lock().unwrap().push((entry_ids.clone(), target));
        let result = self.move_result.lock().unwrap().take().unwrap_or_else(|| {
            Ok(entry_ids
                .into_iter()
                .map(|id| BatchItemResult {
                    entry_id: id,
                    name: String::new(),
                    outcome: MutationOutcome::Succeeded,
                    final_name: None,
                    code: None,
                    receipt: None,
                })
                .collect())
        });
        Box::pin(async move { result })
    }

    fn copy_entries<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>> {
        self.copied
            .lock()
            .unwrap()
            .push((entry_ids.clone(), target));
        let results = entry_ids
            .into_iter()
            .map(|id| BatchItemResult {
                entry_id: id,
                name: String::new(),
                outcome: MutationOutcome::Succeeded,
                final_name: None,
                code: None,
                receipt: None,
            })
            .collect();
        Box::pin(async move { Ok(results) })
    }

    fn pending_receipt<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
    ) -> BoxFuture<'a, Result<MutationReceiptId, DomainError>> {
        let result = self
            .receipt
            .lock()
            .unwrap()
            .clone()
            .ok_or(DomainError::OperationNotFound);
        Box::pin(async move { result })
    }
}

#[tokio::test]
async fn cli_r9_an_unreadable_row_stops_a_writing_command() {
    let ctx = FakeDrive::default();
    ctx.folders
        .lock()
        .unwrap()
        .insert(None, Err(DomainError::DriveInvalidResponse));
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Mkdir {
            write: write_req(false),
            path: "/A".into(),
            parents: true,
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => assert_eq!(error.code, ControlErrorCode::ProviderFailed),
        ControlOutcome::Data(_) => panic!("expected error"),
    }
    assert_eq!(ctx.write_calls(), 0);
}

#[tokio::test]
async fn cli_r9_one_missing_item_writes_nothing() {
    let ctx = FakeDrive::default();
    let target = make_entry("dir-t", "Target", EntryKind::Folder);
    let file_a = make_entry("file-a", "a.mkv", EntryKind::File);
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/Target".into(), Ok(ResolvedPath::Entry(target.clone())));
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/a.mkv".into(), Ok(ResolvedPath::Entry(file_a.clone())));
    ctx.details
        .lock()
        .unwrap()
        .insert("dir-t".into(), make_detail(target, vec![]));
    ctx.details
        .lock()
        .unwrap()
        .insert("file-a".into(), make_detail(file_a, vec![]));
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Mv {
            write: write_req(false),
            items: vec!["/a.mkv".into(), "/missing.mkv".into()],
            folder: "/Target".into(),
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => assert_eq!(error.code, ControlErrorCode::NotFound),
        ControlOutcome::Data(_) => panic!("expected not_found"),
    }
    assert_eq!(ctx.write_calls(), 0);
}

#[tokio::test]
async fn cli_r8_a_dry_run_calls_no_writing_service() {
    let ctx = FakeDrive::default();
    let target = make_entry("dir-t", "Target", EntryKind::Folder);
    let file_a = make_entry("file-a", "a.mkv", EntryKind::File);
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/Target".into(), Ok(ResolvedPath::Entry(target.clone())));
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/a.mkv".into(), Ok(ResolvedPath::Entry(file_a.clone())));
    ctx.details
        .lock()
        .unwrap()
        .insert("dir-t".into(), make_detail(target, vec![]));
    ctx.details
        .lock()
        .unwrap()
        .insert("file-a".into(), make_detail(file_a, vec![]));
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Mv {
            write: write_req(true),
            items: vec!["/a.mkv".into()],
            folder: "/Target".into(),
        },
        &mut sink,
    )
    .await;
    assert_eq!(
        outcome,
        ControlOutcome::Data(ControlData::Written {
            rows: 1,
            dry_run: true,
        })
    );
    assert_eq!(ctx.write_calls(), 0);
}

#[tokio::test]
async fn cli_r12_an_unknown_outcome_is_told_with_its_receipt() {
    let ctx = FakeDrive::default();
    let target = make_entry("dir-t", "Target", EntryKind::Folder);
    let file_a = make_entry("file-a", "a.mkv", EntryKind::File);
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/Target".into(), Ok(ResolvedPath::Entry(target.clone())));
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/a.mkv".into(), Ok(ResolvedPath::Entry(file_a.clone())));
    ctx.details
        .lock()
        .unwrap()
        .insert("dir-t".into(), make_detail(target, vec![]));
    ctx.details
        .lock()
        .unwrap()
        .insert("file-a".into(), make_detail(file_a, vec![]));
    *ctx.move_result.lock().unwrap() = Some(Err(DomainError::MutationUnknown));
    *ctx.receipt.lock().unwrap() = Some(MutationReceiptId("rcpt-99".into()));
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Mv {
            write: write_req(false),
            items: vec!["/a.mkv".into()],
            folder: "/Target".into(),
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => {
            assert_eq!(error.code, ControlErrorCode::OutcomeUnknown);
            assert_eq!(error.details, vec!["rcpt-99".to_owned()]);
        }
        ControlOutcome::Data(_) => panic!("expected outcome_unknown"),
    }
    assert_eq!(ctx.moved.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn cli_mkdir_parents_makes_only_the_missing_folders() {
    let ctx = FakeDrive::default();
    let existing = make_entry("dir-a", "A", EntryKind::Folder);
    ctx.folders.lock().unwrap().insert(None, Ok(vec![existing]));
    ctx.folders
        .lock()
        .unwrap()
        .insert(Some("dir-a".into()), Ok(Vec::new()));
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Mkdir {
            write: write_req(false),
            path: "/A/B/C".into(),
            parents: true,
        },
        &mut sink,
    )
    .await;
    assert_eq!(
        outcome,
        ControlOutcome::Data(ControlData::Written {
            rows: 2,
            dry_run: false,
        })
    );
    let created = ctx.created.lock().unwrap();
    assert_eq!(created.len(), 2);
    assert_eq!(created[0].0, Some(EntryId("dir-a".into())));
    assert_eq!(created[0].1, "B");
    assert_eq!(created[1].1, "C");
}

#[tokio::test]
async fn cli_mv_a_folder_into_itself_is_refused() {
    let ctx = FakeDrive::default();
    let parent = make_entry("dir-p", "P", EntryKind::Folder);
    let child = make_entry("dir-c", "C", EntryKind::Folder);
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/P".into(), Ok(ResolvedPath::Entry(parent.clone())));
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/P/C".into(), Ok(ResolvedPath::Entry(child.clone())));
    ctx.details
        .lock()
        .unwrap()
        .insert("dir-p".into(), make_detail(parent, vec![]));
    ctx.details
        .lock()
        .unwrap()
        .insert("dir-c".into(), make_detail(child, vec![("dir-p", "P")]));
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Mv {
            write: write_req(false),
            items: vec!["/P".into()],
            folder: "/P/C".into(),
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => assert_eq!(error.code, ControlErrorCode::Usage),
        ControlOutcome::Data(_) => panic!("expected usage error"),
    }
    assert_eq!(ctx.write_calls(), 0);
}

#[tokio::test]
async fn cli_r17_rename_many_checks_all_before_the_first() {
    let ctx = FakeDrive::default();
    let a = make_entry("id-a", "a.mkv", EntryKind::File);
    let b = make_entry("id-b", "b.mkv", EntryKind::File);
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/a.mkv".into(), Ok(ResolvedPath::Entry(a.clone())));
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/b.mkv".into(), Ok(ResolvedPath::Entry(b.clone())));
    ctx.details
        .lock()
        .unwrap()
        .insert("id-a".into(), make_detail(a.clone(), vec![]));
    ctx.details
        .lock()
        .unwrap()
        .insert("id-b".into(), make_detail(b.clone(), vec![]));
    ctx.folders.lock().unwrap().insert(None, Ok(vec![a, b]));
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::RenameMany {
            write: write_req(false),
            pairs: vec![
                RenamePair {
                    item: "/a.mkv".into(),
                    name: "same.mkv".into(),
                },
                RenamePair {
                    item: "/b.mkv".into(),
                    name: "same.mkv".into(),
                },
            ],
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => assert_eq!(error.code, ControlErrorCode::NameConflict),
        ControlOutcome::Data(_) => panic!("expected name_conflict"),
    }
    assert_eq!(ctx.write_calls(), 0);
}

#[tokio::test]
async fn cli_r17_a_changed_item_tells_its_old_place() {
    let ctx = FakeDrive::default();
    let dir = make_entry("dir-d", "Dir", EntryKind::Folder);
    let file = make_entry("id-a", "old.mkv", EntryKind::File);
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/Dir/old.mkv".into(), Ok(ResolvedPath::Entry(file.clone())));
    ctx.details.lock().unwrap().insert(
        "id-a".into(),
        make_detail(file.clone(), vec![("dir-d", "Dir")]),
    );
    ctx.details
        .lock()
        .unwrap()
        .insert("dir-d".into(), make_detail(dir, vec![]));
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Rename {
            write: write_req(false),
            item: "/Dir/old.mkv".into(),
            name: "new.mkv".into(),
        },
        &mut sink,
    )
    .await;
    assert_eq!(
        outcome,
        ControlOutcome::Data(ControlData::Written {
            rows: 1,
            dry_run: false,
        })
    );
    match &sink.rows[0] {
        ControlRow::Entry(row) => {
            assert_eq!(row.old_path.as_deref(), Some("/Dir/old.mkv"));
            assert_eq!(row.path.as_deref(), Some("/Dir/new.mkv"));
        }
        _ => panic!("expected entry row"),
    }
}

#[tokio::test]
async fn cli_r17_rename_many_frees_a_name_before_it_is_taken() {
    let ctx = FakeDrive::default();
    let dir = make_entry("dir-1", "Dir", EntryKind::Folder);
    let file_a = make_entry("id-a", "A", EntryKind::File);
    let file_b = make_entry("id-b", "B", EntryKind::File);
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/Dir/A".into(), Ok(ResolvedPath::Entry(file_a.clone())));
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/Dir/B".into(), Ok(ResolvedPath::Entry(file_b.clone())));
    ctx.details.lock().unwrap().insert(
        "id-a".into(),
        make_detail(file_a.clone(), vec![("dir-1", "Dir")]),
    );
    ctx.details.lock().unwrap().insert(
        "id-b".into(),
        make_detail(file_b.clone(), vec![("dir-1", "Dir")]),
    );
    ctx.details
        .lock()
        .unwrap()
        .insert("dir-1".into(), make_detail(dir, vec![]));
    ctx.folders
        .lock()
        .unwrap()
        .insert(Some("dir-1".into()), Ok(vec![file_a, file_b]));

    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::RenameMany {
            write: write_req(false),
            pairs: vec![
                RenamePair {
                    item: "/Dir/A".into(),
                    name: "B".into(),
                },
                RenamePair {
                    item: "/Dir/B".into(),
                    name: "C".into(),
                },
            ],
        },
        &mut sink,
    )
    .await;
    assert_eq!(
        outcome,
        ControlOutcome::Data(ControlData::Written {
            rows: 2,
            dry_run: false,
        })
    );
    // B must be renamed to C BEFORE A is renamed to B.
    let order = ctx.renamed.lock().unwrap().clone();
    assert_eq!(
        order,
        vec![
            (EntryId("id-b".into()), "C".into()),
            (EntryId("id-a".into()), "B".into()),
        ]
    );
    // Rows must stay in input order (A first, then B).
    let row_ids: Vec<&str> = sink
        .rows
        .iter()
        .map(|row| match row {
            ControlRow::Entry(entry) => entry.id.as_deref().unwrap_or(""),
            other => panic!("expected entry row, got {other:?}"),
        })
        .collect();
    assert_eq!(row_ids, vec!["id-a", "id-b"]);
}

#[tokio::test]
async fn cli_r17_rename_many_refuses_a_ring() {
    let ctx = FakeDrive::default();
    let dir = make_entry("dir-1", "Dir", EntryKind::Folder);
    let file_a = make_entry("id-a", "A", EntryKind::File);
    let file_b = make_entry("id-b", "B", EntryKind::File);
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/Dir/A".into(), Ok(ResolvedPath::Entry(file_a.clone())));
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/Dir/B".into(), Ok(ResolvedPath::Entry(file_b.clone())));
    ctx.details.lock().unwrap().insert(
        "id-a".into(),
        make_detail(file_a.clone(), vec![("dir-1", "Dir")]),
    );
    ctx.details.lock().unwrap().insert(
        "id-b".into(),
        make_detail(file_b.clone(), vec![("dir-1", "Dir")]),
    );
    ctx.details
        .lock()
        .unwrap()
        .insert("dir-1".into(), make_detail(dir, vec![]));
    ctx.folders
        .lock()
        .unwrap()
        .insert(Some("dir-1".into()), Ok(vec![file_a, file_b]));

    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::RenameMany {
            write: write_req(false),
            pairs: vec![
                RenamePair {
                    item: "/Dir/A".into(),
                    name: "B".into(),
                },
                RenamePair {
                    item: "/Dir/B".into(),
                    name: "A".into(),
                },
            ],
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => {
            assert_eq!(error.code, ControlErrorCode::NameConflict);
            assert!(error.message.contains("each other's names"));
        }
        ControlOutcome::Data(_) => panic!("expected name_conflict"),
    }
    assert_eq!(ctx.write_calls(), 0);
}

#[tokio::test]
async fn cli_cp_answers_with_the_copy() {
    let ctx = FakeDrive::default();
    let src = make_entry("src-1", "a.txt", EntryKind::File);
    let dst = make_entry("dst-1", "Dst", EntryKind::Folder);
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/a.txt".into(), Ok(ResolvedPath::Entry(src.clone())));
    ctx.resolved
        .lock()
        .unwrap()
        .insert("/Dst".into(), Ok(ResolvedPath::Entry(dst.clone())));
    ctx.details
        .lock()
        .unwrap()
        .insert("src-1".into(), make_detail(src.clone(), vec![]));
    ctx.details
        .lock()
        .unwrap()
        .insert("dst-1".into(), make_detail(dst.clone(), vec![]));
    ctx.folders
        .lock()
        .unwrap()
        .insert(Some("dst-1".into()), Ok(vec![]));

    // Dry run has no id.
    let mut dry_sink = CollectingSink::default();
    let (dry_outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Cp {
            write: write_req(true),
            items: vec!["/a.txt".into()],
            folder: "/Dst".into(),
        },
        &mut dry_sink,
    )
    .await;
    assert!(matches!(
        dry_outcome,
        ControlOutcome::Data(ControlData::Written {
            rows: 1,
            dry_run: true
        })
    ));
    match &dry_sink.rows[0] {
        ControlRow::Entry(row) => {
            assert_eq!(row.id, None);
            assert_eq!(row.path.as_deref(), Some("/Dst/a.txt"));
        }
        other => panic!("expected entry row, got {other:?}"),
    }

    // Real copy where target folder does not list the copy yet -> empty id, never source id.
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Cp {
            write: write_req(false),
            items: vec!["/a.txt".into()],
            folder: "/Dst".into(),
        },
        &mut sink,
    )
    .await;
    assert!(matches!(
        outcome,
        ControlOutcome::Data(ControlData::Written {
            rows: 1,
            dry_run: false
        })
    ));
    match &sink.rows[0] {
        ControlRow::Entry(row) => {
            assert_eq!(row.id, None);
            assert_eq!(row.path.as_deref(), Some("/Dst/a.txt"));
        }
        other => panic!("expected entry row, got {other:?}"),
    }
}
