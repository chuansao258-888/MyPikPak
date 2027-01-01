//! Request dispatch table for the control pipe.
//! Routes every `ControlRequest` to its reading handler or area `run` function.
//! Logs one line per command (CLI-R15).

use mypikpak_domain::{
    control::{ControlErrorCode, ControlOutcome, ControlReply, ControlRequest, ControlWrite},
    search::SearchIndexPhase,
};

use crate::platform::diag::{DiagEvent, LogLevel, log_event};

use super::{
    areas::{Areas, Call},
    errors::{control_error_code_label, fixed_error},
    read::{self, EventSink, ReadContext},
    write,
};

/// Read-only index status snapshot returned by `status` (CLI-R16, F10).
/// Implementations must never trigger an index build or touch rebuild timestamps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexStatusSnapshot {
    pub index: SearchIndexPhase,
    pub indexed_entries: u64,
    pub index_updated_at: Option<String>,
}

/// Dispatches one validated request through the command table and logs one
/// summary line (CLI-R15).
// reuse-ignore: routes one control request to a reading command or area; IPC command shells serve the page
pub async fn dispatch(
    request: &ControlRequest,
    account: Option<String>,
    session_id: Option<&str>,
    account_scope: Option<&str>,
    ctx: &dyn ReadContext,
    areas: &Areas,
    sink: &mut dyn EventSink,
) -> ControlReply {
    let started = crate::wiring::monotonic_now();
    let op = command_op(request);
    let (outcome, items) = match request {
        ControlRequest::AppStatus
        | ControlRequest::Quota
        | ControlRequest::Ls { .. }
        | ControlRequest::Info { .. }
        | ControlRequest::Search { .. } => dispatch_read(request, session_id, ctx, sink).await,
        ControlRequest::Mkdir { .. }
        | ControlRequest::Mv { .. }
        | ControlRequest::Cp { .. }
        | ControlRequest::Rename { .. }
        | ControlRequest::RenameMany { .. } => match call_for(session_id, account_scope) {
            Ok(call) => write::drive::run(areas.drive.as_ref(), &call, request, sink).await,
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
        ControlRequest::Rm { .. }
        | ControlRequest::TrashList { .. }
        | ControlRequest::TrashRestore { .. } => match call_for(session_id, account_scope) {
            Ok(call) => write::trash::run(areas.trash.as_ref(), &call, request, sink).await,
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
        ControlRequest::Find { .. } => match call_for(session_id, account_scope) {
            Ok(call) => write::find::run(areas.find.as_ref(), &call, request, sink).await,
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
        ControlRequest::Star { .. }
        | ControlRequest::Duplicates { .. }
        | ControlRequest::ArchiveList { .. }
        | ControlRequest::ArchiveStatus { .. }
        | ControlRequest::Unpack { .. }
        | ControlRequest::HistoryList { .. } => match call_for(session_id, account_scope) {
            Ok(call) => write::extras::run(areas.extras.as_ref(), &call, request, sink).await,
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
        ControlRequest::TransfersList { .. }
        | ControlRequest::TransfersPause { .. }
        | ControlRequest::TransfersResume { .. }
        | ControlRequest::TransfersCancel { .. }
        | ControlRequest::Download { .. } => match call_for(session_id, account_scope) {
            Ok(call) => write::transfers::run(areas.transfers.as_ref(), &call, request, sink).await,
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
        ControlRequest::Upload { .. } => match call_for(session_id, account_scope) {
            Ok(call) => write::upload::run(areas.upload.as_ref(), &call, request, sink).await,
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
        ControlRequest::Add { .. } | ControlRequest::TasksList { .. } => {
            match call_for(session_id, account_scope) {
                Ok(call) => write::cloud::run(areas.cloud.as_ref(), &call, request, sink).await,
                Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
            }
        }
        ControlRequest::LibraryRoots
        | ControlRequest::LibraryRootAdd { .. }
        | ControlRequest::LibraryRootRemove { .. }
        | ControlRequest::LibraryWorks { .. }
        | ControlRequest::LibraryInfo { .. }
        | ControlRequest::LibraryNames { .. }
        | ControlRequest::LibraryTag { .. }
        | ControlRequest::LibraryTagRename { .. }
        | ControlRequest::LibraryCode { .. }
        | ControlRequest::LibrarySync { .. } => match call_for(session_id, account_scope) {
            Ok(call) => write::library::run(areas.library.as_ref(), &call, request, sink).await,
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
        ControlRequest::ScrapePreview { .. }
        | ControlRequest::ScrapeResults { .. }
        | ControlRequest::ScrapeChoose { .. }
        | ControlRequest::ScrapeApply { .. } => match call_for(session_id, account_scope) {
            Ok(call) => write::scrape::run(areas.scrape.as_ref(), &call, request, sink).await,
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
        ControlRequest::OrganizePlan { .. }
        | ControlRequest::OrganizeRun { .. }
        | ControlRequest::OrganizeStatus
        | ControlRequest::OrganizeStop { .. }
        | ControlRequest::OrganizeResume { .. }
        | ControlRequest::OrganizeUndo { .. } => match call_for(session_id, account_scope) {
            Ok(call) => write::organize::run(areas.organize.as_ref(), &call, request, sink).await,
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
        ControlRequest::CollectionsList
        | ControlRequest::CollectionItems { .. }
        | ControlRequest::CollectionCreate { .. }
        | ControlRequest::CollectionRename { .. }
        | ControlRequest::CollectionMove { .. }
        | ControlRequest::CollectionAdd { .. }
        | ControlRequest::CollectionRemove { .. } => match call_for(session_id, account_scope) {
            Ok(call) => {
                write::collections::run(areas.collections.as_ref(), &call, request, sink).await
            }
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
        ControlRequest::SharesList { .. }
        | ControlRequest::ShareInfo { .. }
        | ControlRequest::ShareCreate { .. }
        | ControlRequest::ShareView { .. }
        | ControlRequest::ShareSave { .. } => match call_for(session_id, account_scope) {
            Ok(call) => write::shares::run(areas.shares.as_ref(), &call, request, sink).await,
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
        ControlRequest::Subtitle { .. } => match call_for(session_id, account_scope) {
            Ok(call) => write::subtitle::run(areas.subtitle.as_ref(), &call, request, sink).await,
            Err(code) => (ControlOutcome::Error(fixed_error(code)), 0),
        },
    };
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let code = match &outcome {
        ControlOutcome::Data(_) => "ok",
        ControlOutcome::Error(error) => control_error_code_label(error.code),
    };
    log_command(op, code, elapsed_ms, items);
    ControlReply { account, outcome }
}

fn call_for<'a>(
    session_id: Option<&'a str>,
    account_scope: Option<&'a str>,
) -> Result<Call<'a>, ControlErrorCode> {
    match (session_id, account_scope) {
        (Some(session_id), Some(account_scope)) => Ok(Call {
            session_id,
            account_scope,
        }),
        _ => Err(ControlErrorCode::NotLoggedIn),
    }
}

// reuse-ignore: CLI control handler/adapter for dispatch_read_reply; distinct from handle
pub(super) async fn dispatch_read_reply(
    request: &ControlRequest,
    account: Option<String>,
    session_id: Option<&str>,
    ctx: &dyn ReadContext,
    sink: &mut dyn EventSink,
) -> ControlReply {
    let started = crate::wiring::monotonic_now();
    let op = command_op(request);
    let (outcome, items) = dispatch_read(request, session_id, ctx, sink).await;
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let code = match &outcome {
        ControlOutcome::Data(_) => "ok",
        ControlOutcome::Error(error) => control_error_code_label(error.code),
    };
    log_command(op, code, elapsed_ms, items);
    ControlReply { account, outcome }
}

// reuse-ignore: CLI control handler/adapter for dispatch_read; distinct from run
async fn dispatch_read(
    request: &ControlRequest,
    session_id: Option<&str>,
    ctx: &dyn ReadContext,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    match request {
        ControlRequest::AppStatus => read::status::run(ctx, session_id).await,
        ControlRequest::Quota => match session_id {
            Some(sid) => read::quota::run(ctx, sid).await,
            None => (
                ControlOutcome::Error(fixed_error(ControlErrorCode::NotLoggedIn)),
                0,
            ),
        },
        ControlRequest::Ls { folder, limit } => match session_id {
            Some(sid) => read::ls::run(ctx, sid, folder.as_deref(), *limit, sink).await,
            None => (
                ControlOutcome::Error(fixed_error(ControlErrorCode::NotLoggedIn)),
                0,
            ),
        },
        ControlRequest::Info { item } => match session_id {
            Some(sid) => read::info::run(ctx, sid, item).await,
            None => (
                ControlOutcome::Error(fixed_error(ControlErrorCode::NotLoggedIn)),
                0,
            ),
        },
        ControlRequest::Search {
            text,
            filter,
            limit,
        } => match session_id {
            Some(sid) => read::search::run(ctx, sid, text, *filter, *limit, sink).await,
            None => (
                ControlOutcome::Error(fixed_error(ControlErrorCode::NotLoggedIn)),
                0,
            ),
        },
        _ => (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        ),
    }
}

/// Writes the single summary log line for one control command (CLI-R15).
/// Callers must never pass names, paths, links or ids.
// reuse-ignore: CLI-R15 summary line through log_event; dispatch writes the reply
pub fn log_command(op: &'static str, code: &'static str, elapsed_ms: u64, items: u64) {
    let items_text = items.to_string();
    log_event(
        LogLevel::Info,
        "control",
        &DiagEvent {
            op,
            code,
            elapsed_ms: Some(elapsed_ms),
            fields: &[("items", items_text.as_str())],
        },
    );
}

/// Returns the `ControlWrite` metadata for writing commands, or `None` for reads.
/// Exhaustive match so new variants must be classified.
// reuse-ignore: classifies a ControlRequest as a write; command_op names the log op
pub fn request_write(request: &ControlRequest) -> Option<&ControlWrite> {
    match request {
        ControlRequest::AppStatus
        | ControlRequest::Quota
        | ControlRequest::Ls { .. }
        | ControlRequest::Info { .. }
        | ControlRequest::Search { .. }
        | ControlRequest::TrashList { .. }
        | ControlRequest::TransfersList { .. }
        | ControlRequest::TasksList { .. }
        | ControlRequest::Find { .. }
        | ControlRequest::Duplicates { .. }
        | ControlRequest::ArchiveList { .. }
        | ControlRequest::ArchiveStatus { .. }
        | ControlRequest::HistoryList { .. }
        | ControlRequest::LibraryRoots
        | ControlRequest::LibraryWorks { .. }
        | ControlRequest::LibraryInfo { .. }
        | ControlRequest::LibraryNames { .. }
        | ControlRequest::ScrapeResults { .. }
        | ControlRequest::OrganizeStatus
        | ControlRequest::CollectionsList
        | ControlRequest::CollectionItems { .. }
        | ControlRequest::SharesList { .. }
        | ControlRequest::ShareInfo { .. }
        | ControlRequest::ShareView { .. } => None,
        ControlRequest::Mkdir { write, .. }
        | ControlRequest::Mv { write, .. }
        | ControlRequest::Cp { write, .. }
        | ControlRequest::Rename { write, .. }
        | ControlRequest::Rm { write, .. }
        | ControlRequest::TrashRestore { write, .. }
        | ControlRequest::Upload { write, .. }
        | ControlRequest::Download { write, .. }
        | ControlRequest::TransfersPause { write, .. }
        | ControlRequest::TransfersResume { write, .. }
        | ControlRequest::TransfersCancel { write, .. }
        | ControlRequest::Add { write, .. }
        | ControlRequest::RenameMany { write, .. }
        | ControlRequest::Star { write, .. }
        | ControlRequest::Unpack { write, .. }
        | ControlRequest::LibraryRootAdd { write, .. }
        | ControlRequest::LibraryRootRemove { write, .. }
        | ControlRequest::LibraryTag { write, .. }
        | ControlRequest::LibraryTagRename { write, .. }
        | ControlRequest::LibraryCode { write, .. }
        | ControlRequest::LibrarySync { write, .. }
        | ControlRequest::ScrapePreview { write, .. }
        | ControlRequest::ScrapeChoose { write, .. }
        | ControlRequest::ScrapeApply { write, .. }
        | ControlRequest::OrganizePlan { write, .. }
        | ControlRequest::OrganizeRun { write, .. }
        | ControlRequest::OrganizeStop { write, .. }
        | ControlRequest::OrganizeResume { write, .. }
        | ControlRequest::OrganizeUndo { write, .. }
        | ControlRequest::CollectionCreate { write, .. }
        | ControlRequest::CollectionRename { write, .. }
        | ControlRequest::CollectionMove { write, .. }
        | ControlRequest::CollectionAdd { write, .. }
        | ControlRequest::CollectionRemove { write, .. }
        | ControlRequest::ShareCreate { write, .. }
        | ControlRequest::ShareSave { write, .. }
        | ControlRequest::Subtitle { write, .. } => Some(write),
    }
}

// reuse-ignore: CLI-R15 op name of a ControlRequest; request_write classifies writes
pub fn command_op(request: &ControlRequest) -> &'static str {
    match request {
        ControlRequest::AppStatus => "cli.status",
        ControlRequest::Quota => "cli.quota",
        ControlRequest::Ls { .. } => "cli.ls",
        ControlRequest::Info { .. } => "cli.info",
        ControlRequest::Search { .. } => "cli.search",
        ControlRequest::Mkdir { .. } => "cli.mkdir",
        ControlRequest::Mv { .. } => "cli.mv",
        ControlRequest::Cp { .. } => "cli.cp",
        ControlRequest::Rename { .. } => "cli.rename",
        ControlRequest::Rm { .. } => "cli.rm",
        ControlRequest::TrashList { .. } => "cli.trash.list",
        ControlRequest::TrashRestore { .. } => "cli.trash.restore",
        ControlRequest::Upload { .. } => "cli.upload",
        ControlRequest::Download { .. } => "cli.download",
        ControlRequest::TransfersList { .. } => "cli.transfers.list",
        ControlRequest::TransfersPause { .. } => "cli.transfers.pause",
        ControlRequest::TransfersResume { .. } => "cli.transfers.resume",
        ControlRequest::TransfersCancel { .. } => "cli.transfers.cancel",
        ControlRequest::Add { .. } => "cli.add",
        ControlRequest::TasksList { .. } => "cli.tasks.list",
        ControlRequest::Find { .. } => "cli.find",
        ControlRequest::RenameMany { .. } => "cli.rename.many",
        ControlRequest::Star { .. } => "cli.star",
        ControlRequest::Duplicates { .. } => "cli.duplicates",
        ControlRequest::ArchiveList { .. } => "cli.archive.list",
        ControlRequest::ArchiveStatus { .. } => "cli.archive.status",
        ControlRequest::Unpack { .. } => "cli.unpack",
        ControlRequest::HistoryList { .. } => "cli.history.list",
        ControlRequest::LibraryRoots => "cli.library.roots",
        ControlRequest::LibraryRootAdd { .. } => "cli.library.root.add",
        ControlRequest::LibraryRootRemove { .. } => "cli.library.root.remove",
        ControlRequest::LibraryWorks { .. } => "cli.library.works",
        ControlRequest::LibraryInfo { .. } => "cli.library.info",
        ControlRequest::LibraryNames { .. } => "cli.library.names",
        ControlRequest::LibraryTag { .. } => "cli.library.tag",
        ControlRequest::LibraryTagRename { .. } => "cli.library.tag.rename",
        ControlRequest::LibraryCode { .. } => "cli.library.code",
        ControlRequest::LibrarySync { .. } => "cli.library.sync",
        ControlRequest::ScrapePreview { .. } => "cli.scrape.preview",
        ControlRequest::ScrapeResults { .. } => "cli.scrape.results",
        ControlRequest::ScrapeChoose { .. } => "cli.scrape.choose",
        ControlRequest::ScrapeApply { .. } => "cli.scrape.apply",
        ControlRequest::OrganizePlan { .. } => "cli.organize.plan",
        ControlRequest::OrganizeRun { .. } => "cli.organize.run",
        ControlRequest::OrganizeStatus => "cli.organize.status",
        ControlRequest::OrganizeStop { .. } => "cli.organize.stop",
        ControlRequest::OrganizeResume { .. } => "cli.organize.resume",
        ControlRequest::OrganizeUndo { .. } => "cli.organize.undo",
        ControlRequest::CollectionsList => "cli.collections.list",
        ControlRequest::CollectionItems { .. } => "cli.collection.items",
        ControlRequest::CollectionCreate { .. } => "cli.collection.create",
        ControlRequest::CollectionRename { .. } => "cli.collection.rename",
        ControlRequest::CollectionMove { .. } => "cli.collection.move",
        ControlRequest::CollectionAdd { .. } => "cli.collection.add",
        ControlRequest::CollectionRemove { .. } => "cli.collection.remove",
        ControlRequest::SharesList { .. } => "cli.shares.list",
        ControlRequest::ShareInfo { .. } => "cli.share.info",
        ControlRequest::ShareCreate { .. } => "cli.share.create",
        ControlRequest::ShareView { .. } => "cli.share.view",
        ControlRequest::ShareSave { .. } => "cli.share.save",
        ControlRequest::Subtitle { .. } => "cli.subtitle",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::diag::capture_events;
    use crate::wiring::control::read::{BoxFuture, NoopSink};
    use mypikpak_core::drive::resolve::{ResolveError, ResolvedPath};
    use mypikpak_domain::{
        account::AccountQuota,
        control::{ControlData, ControlRow, ControlWait},
        drive::{DriveEntry, DriveEntryDetail, DrivePage, EntryCategory, EntryId, EntryKind},
        error::DomainError,
        limits::CONTROL_EVENT_MAX_ROWS,
        search::{SearchCoverage, SearchFilter, SearchPage},
    };
    use std::collections::VecDeque;
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    #[derive(Default)]
    struct FakeReadContext {
        status: IndexStatusSnapshot,
        status_calls: AtomicUsize,
        pages: Mutex<VecDeque<DrivePage>>,
        resolve_result: Mutex<Option<Result<ResolvedPath, ResolveError>>>,
        search_page: Mutex<Option<SearchPage>>,
    }

    impl Default for IndexStatusSnapshot {
        fn default() -> Self {
            Self {
                index: SearchIndexPhase::Active,
                indexed_entries: 42,
                index_updated_at: None,
            }
        }
    }

    impl ReadContext for FakeReadContext {
        fn index_status(
            &self,
            _session_id: Option<&str>,
        ) -> BoxFuture<'_, Result<IndexStatusSnapshot, DomainError>> {
            self.status_calls.fetch_add(1, Ordering::Relaxed);
            let status = self.status.clone();
            Box::pin(async move { Ok(status) })
        }

        fn quota(&self, _session_id: &str) -> BoxFuture<'_, Result<AccountQuota, DomainError>> {
            Box::pin(async { Ok(AccountQuota::default()) })
        }

        fn resolve_for_read(
            &self,
            _session_id: &str,
            _address: &str,
        ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
            let result = self
                .resolve_result
                .lock()
                .unwrap()
                .take()
                .unwrap_or(Ok(ResolvedPath::Root));
            Box::pin(async move { result })
        }

        fn list_folder_live(
            &self,
            _session_id: &str,
            _folder: Option<&EntryId>,
        ) -> BoxFuture<'_, Result<Vec<DriveEntry>, DomainError>> {
            let items = self
                .pages
                .lock()
                .unwrap()
                .drain(..)
                .flat_map(|page| page.items)
                .collect();
            Box::pin(async move { Ok(items) })
        }

        fn get_entry(
            &self,
            _session_id: &str,
            _id: &EntryId,
        ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>> {
            Box::pin(async { Err(DomainError::DriveNotFound) })
        }

        fn search_query(
            &self,
            _session_id: &str,
            _keyword: &str,
            _filter: Option<SearchFilter>,
            _cursor: Option<&str>,
        ) -> BoxFuture<'_, Result<SearchPage, DomainError>> {
            let page = self
                .search_page
                .lock()
                .unwrap()
                .take()
                .unwrap_or(SearchPage {
                    hits: Vec::new(),
                    next_cursor: None,
                    coverage: SearchCoverage::NOT_BUILT,
                    sort_applied: true,
                });
            Box::pin(async move { Ok(page) })
        }
    }

    #[derive(Default)]
    struct CollectingSink {
        chunks: Vec<Vec<ControlRow>>,
    }

    impl EventSink for CollectingSink {
        fn send_rows(&mut self, rows: Vec<ControlRow>) -> BoxFuture<'_, bool> {
            self.chunks.push(rows);
            Box::pin(async { true })
        }
    }

    fn file_entry(id: usize, name: &str) -> DriveEntry {
        DriveEntry {
            width: None,
            height: None,
            id: EntryId(format!("e-{id}")),
            name: name.to_owned(),
            kind: EntryKind::File,
            category: EntryCategory::Doc,
            size_bytes: Some(id as u64),
            content_hash: None,
            modified_at: None,
            created_at: None,
            starred: false,
        }
    }

    #[tokio::test]
    async fn cli_r16_status_starts_no_build() {
        let ctx = FakeReadContext {
            status: IndexStatusSnapshot {
                index: SearchIndexPhase::NotBuilt,
                indexed_entries: 0,
                index_updated_at: None,
            },
            ..Default::default()
        };
        let mut sink = NoopSink;
        let (outcome, _) = dispatch_read(&ControlRequest::AppStatus, None, &ctx, &mut sink).await;
        assert_eq!(
            outcome,
            ControlOutcome::Data(ControlData::AppStatus {
                index: SearchIndexPhase::NotBuilt,
                indexed_entries: 0,
                index_updated_at: None,
            })
        );
        assert_eq!(ctx.status_calls.load(Ordering::Relaxed), 1);

        let (outcome, _) = dispatch_read(
            &ControlRequest::Search {
                text: "movie".into(),
                filter: None,
                limit: None,
            },
            Some("s-1"),
            &ctx,
            &mut sink,
        )
        .await;
        match outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::Failed);
                assert!(error.message.contains("not been built"));
            }
            ControlOutcome::Data(_) => panic!("expected not-built error"),
        }
    }

    #[tokio::test]
    async fn cli_r10_ten_thousand_rows_come_in_events_of_at_most_five_hundred() {
        let ctx = FakeReadContext::default();
        let first_page: Vec<DriveEntry> = (0..5_000)
            .map(|i| file_entry(i, &format!("f-{i}.txt")))
            .collect();
        let second_page: Vec<DriveEntry> = (5_000..10_000)
            .map(|i| file_entry(i, &format!("f-{i}.txt")))
            .collect();
        ctx.pages.lock().unwrap().push_back(DrivePage {
            items: first_page,
            next_cursor: Some("page-2".into()),
        });
        ctx.pages.lock().unwrap().push_back(DrivePage {
            items: second_page,
            next_cursor: None,
        });
        let mut sink = CollectingSink::default();
        let (outcome, _) = dispatch_read(
            &ControlRequest::Ls {
                folder: None,
                limit: Some(10_000),
            },
            Some("s-1"),
            &ctx,
            &mut sink,
        )
        .await;
        assert_eq!(
            outcome,
            ControlOutcome::Data(ControlData::Listed {
                rows: 10_000,
                more: false,
            })
        );
        assert_eq!(sink.chunks.len(), 20);
        assert!(
            sink.chunks
                .iter()
                .all(|chunk| !chunk.is_empty() && chunk.len() <= CONTROL_EVENT_MAX_ROWS)
        );
        let total: usize = sink.chunks.iter().map(Vec::len).sum();
        assert_eq!(total, 10_000);
    }

    #[tokio::test]
    async fn cli_r10_the_limit_cuts_and_says_more() {
        let ctx = FakeReadContext::default();
        let mut items: Vec<DriveEntry> = (0..120)
            .map(|i| file_entry(i, &format!("f-{i}.txt")))
            .collect();
        items.push(DriveEntry {
            width: None,
            height: None,
            id: EntryId("dir-1".into()),
            name: "AAA-folder".into(),
            kind: EntryKind::Folder,
            category: EntryCategory::Folder,
            size_bytes: None,
            content_hash: None,
            modified_at: None,
            created_at: None,
            starred: false,
        });
        ctx.pages.lock().unwrap().push_back(DrivePage {
            items,
            next_cursor: None,
        });
        let mut sink = CollectingSink::default();
        let (outcome, _) = dispatch_read(
            &ControlRequest::Ls {
                folder: None,
                limit: None,
            },
            Some("s-1"),
            &ctx,
            &mut sink,
        )
        .await;
        assert_eq!(
            outcome,
            ControlOutcome::Data(ControlData::Listed {
                rows: 100,
                more: true,
            })
        );
        match &sink.chunks[0][0] {
            ControlRow::Entry(row) => assert_eq!(row.id.as_deref(), Some("dir-1")),
            _ => panic!("expected entry row"),
        }
    }

    #[tokio::test]
    async fn cli_r9_ls_of_a_missing_folder_is_not_found() {
        let ctx = FakeReadContext::default();
        *ctx.resolve_result.lock().unwrap() = Some(Err(ResolveError::NotFound {
            segment: "missing".into(),
        }));
        let mut sink = NoopSink;
        let (outcome, _) = dispatch_read(
            &ControlRequest::Ls {
                folder: Some("/missing".into()),
                limit: None,
            },
            Some("s-1"),
            &ctx,
            &mut sink,
        )
        .await;
        match outcome {
            ControlOutcome::Error(error) => assert_eq!(error.code, ControlErrorCode::NotFound),
            ControlOutcome::Data(_) => panic!("expected not_found"),
        }
    }

    #[tokio::test]
    async fn cli_r9_info_of_two_of_the_same_name_is_ambiguous() {
        let ctx = FakeReadContext::default();
        *ctx.resolve_result.lock().unwrap() = Some(Err(ResolveError::Ambiguous {
            segment: "dup".into(),
            ids: vec![EntryId("id-1".into()), EntryId("id-2".into())],
        }));
        let mut sink = NoopSink;
        let (outcome, _) = dispatch_read(
            &ControlRequest::Info {
                item: "/dup".into(),
            },
            Some("s-1"),
            &ctx,
            &mut sink,
        )
        .await;
        match outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::AmbiguousPath);
                assert!(error.message.contains("id-1"));
                assert!(error.message.contains("id-2"));
            }
            ControlOutcome::Data(_) => panic!("expected ambiguous_path"),
        }
    }

    #[tokio::test]
    async fn status_answers_and_the_reading_table_refuses_a_writing_command() {
        let ctx = FakeReadContext::default();
        let mut sink = NoopSink;

        let reply = dispatch_read_reply(
            &ControlRequest::AppStatus,
            Some("me".into()),
            None,
            &ctx,
            &mut sink,
        )
        .await;
        assert_eq!(reply.account.as_deref(), Some("me"));
        assert_eq!(
            reply.outcome,
            ControlOutcome::Data(ControlData::AppStatus {
                index: SearchIndexPhase::Active,
                indexed_entries: 42,
                index_updated_at: None,
            })
        );

        let reply = dispatch_read_reply(
            &ControlRequest::Mkdir {
                write: ControlWrite {
                    request_id: "r-1".into(),
                    dry_run: false,
                },
                path: "/new".into(),
                parents: false,
            },
            Some("me".into()),
            Some("s-1"),
            &ctx,
            &mut sink,
        )
        .await;
        match reply.outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::UnknownRequest);
            }
            ControlOutcome::Data(_) => panic!("expected unknown_request"),
        }
    }

    #[test]
    fn cli_r15_the_log_line_holds_no_name_path_or_link() {
        let ctx = FakeReadContext::default();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let secret_name = "secret-movie-name";
        let secret_path = "/SecretFolder/secret.mkv";
        let secret_link = "magnet:?xt=urn:btih:secretlinkhash";
        let secret_id = "req-secret-id-99";

        let requests = [
            ControlRequest::Info {
                item: secret_path.to_owned(),
            },
            ControlRequest::Rename {
                write: ControlWrite {
                    request_id: secret_id.to_owned(),
                    dry_run: false,
                },
                item: secret_path.to_owned(),
                name: secret_name.to_owned(),
            },
            ControlRequest::Add {
                write: ControlWrite {
                    request_id: secret_id.to_owned(),
                    dry_run: false,
                },
                links: vec![secret_link.to_owned()],
                folder: Some(secret_path.to_owned()),
                wait: ControlWait::Queued,
            },
        ];

        for request in &requests {
            let (_reply, captured) = capture_events(|| {
                let mut sink = NoopSink;
                runtime.block_on(dispatch_read_reply(
                    request,
                    Some("secret-account".into()),
                    Some("s-1"),
                    &ctx,
                    &mut sink,
                ))
            });
            assert_eq!(captured.len(), 1);
            let line = &captured[0].2;
            let expected_op = format!("op={}", command_op(request));
            assert!(line.starts_with(&expected_op), "line: {line}");
            assert!(line.contains(" code="), "line: {line}");
            assert!(line.contains(" elapsed_ms="), "line: {line}");
            assert!(line.contains(" items="), "line: {line}");
            assert!(!line.contains(secret_name), "leaked name: {line}");
            assert!(!line.contains(secret_path), "leaked path: {line}");
            assert!(!line.contains(secret_link), "leaked link: {line}");
            assert!(!line.contains(secret_id), "leaked request_id: {line}");
            assert!(!line.contains("secret-account"), "leaked account: {line}");
        }
    }
}
