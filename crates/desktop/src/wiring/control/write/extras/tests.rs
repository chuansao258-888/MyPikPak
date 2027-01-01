use super::super::common::CollectingSink;
use super::*;
use mypikpak_core::drive::WRITE_BATCH_MAX;
use mypikpak_domain::{
    cloud::ArchiveEntry,
    control::{ControlData, ControlRow, ControlWait, ControlWrite},
    drive::{
        BatchItemResult, DriveAncestor, DriveEntry, EntryCategory, EntryKind, MutationOutcome,
    },
    duplicates::{DuplicateCoverage, DuplicateEntry, DuplicateGroup, KeepRule, default_keep_rules},
    playback::{MediaCategory, MediaEntryRef, ServerPlayEvent},
};
use std::{
    collections::VecDeque,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

type StarCall = (String, Vec<EntryId>, bool);

#[derive(Default)]
struct FakeExtrasContext {
    star_calls: Mutex<Vec<StarCall>>,
    duplicate_result: Mutex<Option<DuplicateResult>>,
    keep_rules: Mutex<Vec<KeepRule>>,
    verify_calls: Mutex<Vec<Vec<EntryId>>>,
    archive_pages: Mutex<VecDeque<ArchiveListing>>,
    archive_requests: Mutex<Vec<Option<String>>>,
    resolved_entries: Mutex<std::collections::HashMap<String, DriveEntry>>,
    entry_details: Mutex<std::collections::HashMap<String, DriveEntryDetail>>,
    extract_targets: Mutex<Vec<Option<String>>>,
    issued_ops: AtomicUsize,
    extract_calls: AtomicUsize,
    extract_inputs: Mutex<Vec<Vec<String>>>,
    extract_start_result: Mutex<Option<Result<ExtractStart, DomainError>>>,
    watched_ops: Mutex<Vec<OperationId>>,
    history_pages: Mutex<VecDeque<ServerPlayPage>>,
}

impl ExtrasContext for FakeExtrasContext {
    fn resolve_for_read(
        &self,
        _session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        let id = address
            .strip_prefix("id:")
            .unwrap_or(address.trim_start_matches('/'))
            .to_owned();
        let entry = self
            .resolved_entries
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .unwrap_or_else(|| DriveEntry {
                id: EntryId(id.clone()),
                name: id,
                kind: EntryKind::File,
                category: EntryCategory::Other,
                size_bytes: Some(10),
                content_hash: None,
                modified_at: None,
                created_at: None,
                width: None,
                height: None,
                starred: false,
            });
        Box::pin(async move { Ok(ResolvedPath::Entry(entry)) })
    }

    fn resolve_for_write(
        &self,
        _session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        let id = address
            .strip_prefix("id:")
            .unwrap_or(address.trim_start_matches('/'))
            .to_owned();
        let entry = self
            .resolved_entries
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .unwrap_or_else(|| DriveEntry {
                id: EntryId(id.clone()),
                name: id,
                kind: EntryKind::File,
                category: EntryCategory::Other,
                size_bytes: Some(10),
                content_hash: None,
                modified_at: None,
                created_at: None,
                width: None,
                height: None,
                starred: false,
            });
        Box::pin(async move { Ok(ResolvedPath::Entry(entry)) })
    }

    fn get_entry(
        &self,
        _session_id: &str,
        id: &EntryId,
    ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>> {
        let detail = self.entry_details.lock().unwrap().get(&id.0).cloned();
        let id = id.clone();
        Box::pin(async move {
            Ok(detail.unwrap_or_else(|| DriveEntryDetail {
                entry: DriveEntry {
                    id: id.clone(),
                    name: id.0,
                    kind: EntryKind::File,
                    category: EntryCategory::Other,
                    size_bytes: Some(10),
                    content_hash: None,
                    modified_at: None,
                    created_at: None,
                    width: None,
                    height: None,
                    starred: false,
                },
                location_path: Vec::new(),
                created_at: None,
                folder_stats: None,
                add_source: None,
                source_link: None,
            }))
        })
    }

    fn set_starred(
        &self,
        _session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        starred: bool,
    ) -> BoxFuture<'_, Result<Vec<BatchItemResult>, DomainError>> {
        self.star_calls
            .lock()
            .unwrap()
            .push((request_id.to_owned(), entry_ids.clone(), starred));
        let results = entry_ids
            .into_iter()
            .map(|entry_id| BatchItemResult {
                name: entry_id.0.clone(),
                entry_id,
                outcome: MutationOutcome::Succeeded,
                final_name: None,
                code: None,
                receipt: None,
            })
            .collect();
        Box::pin(async move { Ok(results) })
    }

    fn find_duplicates(
        &self,
        _session_id: &str,
        _search_id: &str,
        _query: DuplicateQuery,
    ) -> BoxFuture<'_, Result<DuplicateResult, DomainError>> {
        let result = self.duplicate_result.lock().unwrap().take().unwrap();
        Box::pin(async move { Ok(result) })
    }

    fn duplicate_keep_rules(
        &self,
        _session_id: &str,
    ) -> BoxFuture<'_, Result<Vec<KeepRule>, DomainError>> {
        let rules = self.keep_rules.lock().unwrap().clone();
        Box::pin(async move { Ok(rules) })
    }

    fn verify_duplicates(
        &self,
        _session_id: &str,
        entry_ids: Vec<EntryId>,
    ) -> BoxFuture<'_, Result<Vec<DuplicateVerification>, DomainError>> {
        self.verify_calls.lock().unwrap().push(entry_ids.clone());
        let checks = entry_ids
            .into_iter()
            .map(|entry_id| DuplicateVerification {
                entry_id,
                exists: true,
                trashed: false,
                unverified: false,
                content_hash: Some("h".into()),
                size_bytes: Some(10),
            })
            .collect();
        Box::pin(async move { Ok(checks) })
    }

    fn list_archive(
        &self,
        _session_id: &str,
        input: ArchiveListInput,
    ) -> BoxFuture<'_, Result<ArchiveListing, DomainError>> {
        self.archive_requests.lock().unwrap().push(input.cursor);
        let page = self
            .archive_pages
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(ArchiveListing {
                archive_name: "a.zip".into(),
                encrypted: false,
                uses_default_destination: true,
                entries: Vec::new(),
                next_cursor: None,
            });
        Box::pin(async move { Ok(page) })
    }

    fn issue_extract_operation(
        &self,
        _session_id: &str,
        input: ArchiveIssueInput,
    ) -> BoxFuture<'_, Result<OperationId, DomainError>> {
        let n = self.issued_ops.fetch_add(1, Ordering::Relaxed) + 1;
        self.extract_targets
            .lock()
            .unwrap()
            .push(input.target_folder_id);
        Box::pin(async move { Ok(OperationId(format!("op-{n}"))) })
    }

    fn start_extract(
        &self,
        _session_id: &str,
        input: ExtractInput,
    ) -> BoxFuture<'_, Result<ExtractStart, DomainError>> {
        self.extract_calls.fetch_add(1, Ordering::Relaxed);
        self.extract_inputs
            .lock()
            .unwrap()
            .push(input.selected_paths);
        let result = self
            .extract_start_result
            .lock()
            .unwrap()
            .take()
            .unwrap_or(Ok(ExtractStart {
                operation_id: input.operation_id,
                extract_id: Some("ex-1".into()),
                state: ArchiveExtractState::Extracting,
            }));
        Box::pin(async move { result })
    }

    fn extract_status(
        &self,
        _session_id: &str,
        _operation_id: &OperationId,
    ) -> BoxFuture<'_, Result<ExtractStatusView, DomainError>> {
        Box::pin(async {
            Ok(ExtractStatusView {
                state: ArchiveExtractState::Completed,
                completed_count: 2,
                total_count: 2,
                extract_id: Some("ex-1".into()),
                result_folder_id: None,
                error_code: None,
                progress: Some(100),
                refresh_archive_id: None,
            })
        })
    }

    fn watch_extract(
        &self,
        _session_id: String,
        _account_scope: String,
        operation_id: OperationId,
    ) {
        self.watched_ops.lock().unwrap().push(operation_id);
    }

    fn list_history_page(
        &self,
        _session_id: &str,
        _page_token: Option<&str>,
    ) -> BoxFuture<'_, Result<ServerPlayPage, DomainError>> {
        let page = self
            .history_pages
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(ServerPlayPage {
                events: Vec::new(),
                next_page_token: None,
            });
        Box::pin(async move { Ok(page) })
    }

    fn poll_wait(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

fn call() -> Call<'static> {
    Call {
        session_id: "s-1",
        account_scope: "acct-1",
    }
}

fn write(dry_run: bool) -> ControlWrite {
    ControlWrite {
        request_id: "req-1".into(),
        dry_run,
    }
}

#[tokio::test]
async fn cli_r18_star_and_unstar() {
    let ctx = FakeExtrasContext::default();
    let mut sink = CollectingSink::default();

    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Star {
            write: write(false),
            items: vec!["id:a".into(), "id:b".into()],
            starred: true,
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

    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Star {
            write: write(false),
            items: vec!["id:a".into()],
            starred: false,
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

    {
        let calls = ctx.star_calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(calls[0].2);
        assert!(!calls[1].2);
    }

    // B1: more than WRITE_BATCH_MAX is a usage error before anything is done.
    let too_many: Vec<String> = (0..=WRITE_BATCH_MAX).map(|i| format!("id:{i}")).collect();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Star {
            write: write(false),
            items: too_many,
            starred: true,
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => {
            assert_eq!(error.code, ControlErrorCode::Usage);
            assert!(error.message.contains(&WRITE_BATCH_MAX.to_string()));
        }
        ControlOutcome::Data(_) => panic!("expected usage error"),
    }
    assert_eq!(ctx.star_calls.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn cli_r18_duplicates_deletes_nothing() {
    let ctx = FakeExtrasContext::default();
    *ctx.keep_rules.lock().unwrap() = default_keep_rules();
    *ctx.duplicate_result.lock().unwrap() = Some(DuplicateResult {
        generation: Some(1),
        coverage: DuplicateCoverage::default(),
        groups: vec![DuplicateGroup {
            content_hash: "h1".into(),
            size_bytes: 2 * 1024 * 1024,
            entries: vec![
                DuplicateEntry {
                    id: EntryId("orig".into()),
                    parent_id: Some(EntryId("dir".into())),
                    name: "movie.mkv".into(),
                    parent_path: "/Movies".into(),
                    modified_at_ms: Some(1_000),
                    created_at_ms: Some(1_000),
                    starred: false,
                    in_collections: 0,
                },
                DuplicateEntry {
                    id: EntryId("copy".into()),
                    parent_id: Some(EntryId("dir".into())),
                    name: "movie (1).mkv".into(),
                    parent_path: "/Movies".into(),
                    modified_at_ms: Some(2_000),
                    created_at_ms: Some(2_000),
                    starred: false,
                    in_collections: 0,
                },
            ],
        }],
        folders: Vec::new(),
    });

    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Duplicates {
            folder: None,
            larger: None,
            verify: true,
            limit: Some(10),
        },
        &mut sink,
    )
    .await;
    assert_eq!(
        outcome,
        ControlOutcome::Data(ControlData::Listed {
            rows: 2,
            more: false,
        })
    );
    assert_eq!(sink.rows.len(), 2);
    match (&sink.rows[0], &sink.rows[1]) {
        (ControlRow::Duplicate(a), ControlRow::Duplicate(b)) => {
            assert_eq!(a.entry.id.as_deref(), Some("orig"));
            assert!(a.keep);
            assert_eq!(a.verified, Some(true));
            assert_eq!(b.entry.id.as_deref(), Some("copy"));
            assert!(!b.keep);
            assert_eq!(b.verified, Some(true));
        }
        _ => panic!("expected duplicate rows"),
    }
    assert!(ctx.star_calls.lock().unwrap().is_empty());
    assert_eq!(ctx.verify_calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn cli_r18_unpack_is_submitted_once() {
    let ctx = FakeExtrasContext::default();
    *ctx.extract_start_result.lock().unwrap() = Some(Ok(ExtractStart {
        operation_id: OperationId("op-1".into()),
        extract_id: None,
        state: ArchiveExtractState::OutcomeUnknown,
    }));
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Unpack {
            write: write(false),
            archive: "id:arc-1".into(),
            folder: None,
            inner: vec!["a/b.txt".into()],
            password: None,
            wait: ControlWait::Done,
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => {
            assert_eq!(error.code, ControlErrorCode::OutcomeUnknown);
            assert_eq!(error.details, vec!["op-1".to_owned()]);
        }
        ControlOutcome::Data(_) => panic!("expected outcome_unknown"),
    }
    assert_eq!(ctx.extract_calls.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn cli_r18_unpack_of_all_lists_every_page() {
    let ctx = FakeExtrasContext::default();
    ctx.resolved_entries.lock().unwrap().insert(
        "dst".into(),
        DriveEntry {
            id: EntryId("dst".into()),
            name: "dst".into(),
            kind: EntryKind::Folder,
            category: EntryCategory::Other,
            size_bytes: None,
            content_hash: None,
            modified_at: None,
            created_at: None,
            width: None,
            height: None,
            starred: false,
        },
    );
    ctx.archive_pages.lock().unwrap().push_back(ArchiveListing {
        archive_name: "a.zip".into(),
        encrypted: false,
        uses_default_destination: false,
        entries: vec![ArchiveEntry {
            path: "p1/one.txt".into(),
            is_directory: false,
            size_bytes: 1,
            modified_at_unix_ms: None,
        }],
        next_cursor: Some("c-2".into()),
    });
    ctx.archive_pages.lock().unwrap().push_back(ArchiveListing {
        archive_name: "a.zip".into(),
        encrypted: false,
        uses_default_destination: false,
        entries: vec![ArchiveEntry {
            path: "p2/two.txt".into(),
            is_directory: false,
            size_bytes: 2,
            modified_at_unix_ms: None,
        }],
        next_cursor: None,
    });

    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Unpack {
            write: write(false),
            archive: "id:arc-1".into(),
            folder: Some("id:dst".into()),
            inner: Vec::new(),
            password: None,
            wait: ControlWait::Queued,
        },
        &mut sink,
    )
    .await;
    assert_eq!(
        outcome,
        ControlOutcome::Data(ControlData::Job {
            id: "op-1".into(),
            rows: 2,
            more: true,
        })
    );
    assert_eq!(
        *ctx.archive_requests.lock().unwrap(),
        vec![None, Some("c-2".to_owned())]
    );
    assert_eq!(
        *ctx.extract_inputs.lock().unwrap(),
        vec![vec!["p1/one.txt".to_owned(), "p2/two.txt".to_owned()]]
    );
    assert_eq!(
        *ctx.watched_ops.lock().unwrap(),
        vec![OperationId("op-1".into())]
    );
}

#[tokio::test]
async fn cli_r18_history_is_read_only() {
    let ctx = FakeExtrasContext::default();
    ctx.history_pages.lock().unwrap().push_back(ServerPlayPage {
        events: vec![ServerPlayEvent {
            event_id: "ev-1".into(),
            file_id: "f-1".into(),
            entry: Some(MediaEntryRef {
                width: None,
                height: None,
                entry_id: EntryId("f-1".into()),
                entry_name: "clip.mp4".into(),
                category: MediaCategory::Video,
                parent_id: None,
                size_bytes: Some(500),
                modified_at: None,
            }),
            play_seconds: 12,
            play_duration: 60,
            updated_time: "2026-01-01T00:00:00Z".into(),
            thumbnail: None,
            unavailable: false,
        }],
        next_page_token: None,
    });
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::HistoryList { limit: Some(10) },
        &mut sink,
    )
    .await;
    assert_eq!(
        outcome,
        ControlOutcome::Data(ControlData::Listed {
            rows: 1,
            more: false,
        })
    );
    match &sink.rows[0] {
        ControlRow::History(row) => {
            assert_eq!(row.entry.id.as_deref(), Some("f-1"));
            assert_eq!(row.position_ms, Some(12_000));
            assert_eq!(row.duration_ms, Some(60_000));
        }
        _ => panic!("expected history row"),
    }
    assert!(ctx.star_calls.lock().unwrap().is_empty());
    assert_eq!(ctx.extract_calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn cli_unpack_beside_itself_takes_no_folder() {
    let ctx = FakeExtrasContext::default();
    ctx.archive_pages.lock().unwrap().push_back(ArchiveListing {
        archive_name: "a.zip".into(),
        encrypted: false,
        entries: vec![ArchiveEntry {
            path: "a.txt".into(),
            is_directory: false,
            size_bytes: 1,
            modified_at_unix_ms: None,
        }],
        next_cursor: None,
        uses_default_destination: true,
    });
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Unpack {
            write: ControlWrite {
                request_id: "req-u1".into(),
                dry_run: false,
            },
            archive: "id:arc-1".into(),
            folder: Some("id:target-dir".into()),
            inner: vec!["a.txt".into()],
            password: None,
            wait: ControlWait::Queued,
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => {
            assert_eq!(error.code, ControlErrorCode::Usage);
            assert!(error.message.contains("beside itself"));
        }
        ControlOutcome::Data(_) => panic!("expected usage error"),
    }
    assert_eq!(ctx.extract_calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn cli_unpack_without_a_folder_takes_the_folder_of_the_archive() {
    let ctx = FakeExtrasContext::default();
    ctx.archive_pages.lock().unwrap().push_back(ArchiveListing {
        archive_name: "a.zip".into(),
        encrypted: false,
        entries: vec![ArchiveEntry {
            path: "a.txt".into(),
            is_directory: false,
            size_bytes: 1,
            modified_at_unix_ms: None,
        }],
        next_cursor: None,
        uses_default_destination: false,
    });
    ctx.entry_details.lock().unwrap().insert(
        "arc-1".into(),
        DriveEntryDetail {
            entry: DriveEntry {
                id: EntryId("arc-1".into()),
                name: "arc.zip".into(),
                kind: EntryKind::File,
                category: EntryCategory::Archive,
                size_bytes: Some(10),
                content_hash: None,
                modified_at: None,
                created_at: None,
                width: None,
                height: None,
                starred: false,
            },
            location_path: vec![DriveAncestor {
                id: Some(EntryId("parent-9".into())),
                name: "Archives".into(),
            }],
            created_at: None,
            folder_stats: None,
            add_source: None,
            source_link: None,
        },
    );
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Unpack {
            write: ControlWrite {
                request_id: "req-u2".into(),
                dry_run: false,
            },
            archive: "id:arc-1".into(),
            folder: None,
            inner: vec!["a.txt".into()],
            password: None,
            wait: ControlWait::Queued,
        },
        &mut sink,
    )
    .await;
    assert!(matches!(
        outcome,
        ControlOutcome::Data(ControlData::Job { .. })
    ));
    assert_eq!(
        *ctx.extract_targets.lock().unwrap(),
        vec![Some("parent-9".to_owned())]
    );
}

#[tokio::test]
async fn cli_unpack_into_a_file_is_refused() {
    let ctx = FakeExtrasContext::default();
    ctx.archive_pages.lock().unwrap().push_back(ArchiveListing {
        archive_name: "a.zip".into(),
        encrypted: false,
        entries: vec![ArchiveEntry {
            path: "a.txt".into(),
            is_directory: false,
            size_bytes: 1,
            modified_at_unix_ms: None,
        }],
        next_cursor: None,
        uses_default_destination: false,
    });
    ctx.resolved_entries.lock().unwrap().insert(
        "not-a-folder".into(),
        DriveEntry {
            id: EntryId("not-a-folder".into()),
            name: "plain.txt".into(),
            kind: EntryKind::File,
            category: EntryCategory::Doc,
            size_bytes: Some(10),
            content_hash: None,
            modified_at: None,
            created_at: None,
            width: None,
            height: None,
            starred: false,
        },
    );
    let mut sink = CollectingSink::default();
    let (outcome, _) = run(
        &ctx,
        &call(),
        &ControlRequest::Unpack {
            write: ControlWrite {
                request_id: "req-u3".into(),
                dry_run: false,
            },
            archive: "id:arc-1".into(),
            folder: Some("id:not-a-folder".into()),
            inner: vec!["a.txt".into()],
            password: None,
            wait: ControlWait::Queued,
        },
        &mut sink,
    )
    .await;
    match outcome {
        ControlOutcome::Error(error) => {
            assert_eq!(error.code, ControlErrorCode::Usage);
        }
        ControlOutcome::Data(_) => panic!("expected usage error"),
    }
    assert_eq!(ctx.extract_calls.load(Ordering::Relaxed), 0);
}
