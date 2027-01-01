#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

//! CLI-R8 integration tests over a real named pipe.
//! Checks that every writing `ControlRequest` variant is covered by the
//! dry-run test list and that every writing command with `dry_run: true`
//! invokes zero writing service methods when sent over the pipe.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{
    cloud::{
        ArchiveIssueInput, ArchiveListInput, ArchiveListing, ExtractInput, ExtractStart,
        ExtractStatusView,
    },
    drive::{
        MoveHints,
        resolve::{ResolveError, ResolvedPath, WriteFolderCache},
    },
    duplicates::DuplicateVerification,
    library::{
        ScrapeJobEvent, ScrapeJobStart, ScrapeResultsPage, ScrapeStatus, WorksPage,
        organize::OrganizePlanStart,
    },
    share::{ResolvedShare, SavedShare},
    tasks::{TaskRegistry, TaskScope},
    transfers::{
        ControlAction, Destination, EnqueueOutcome, FolderControlAction, TransferEvent,
        TransferSnapshot, UploadFolderTotalView, UploadFoldersView, UploadPaceView,
    },
    trash::TrashListOutcome,
};
use mypikpak_desktop::wiring::control::{
    BoxFuture, NoopSink,
    areas::Call,
    command_op, new_instance_id, request_write,
    write::{
        cloud::{self, CloudContext},
        collections::{self, CollectionsContext},
        drive::{self, DriveContext},
        extras::{self, ExtrasContext},
        library::{self, LibraryContext},
        organize::{self, OrganizeContext},
        scrape::{self, ScrapeContext},
        shares::{self, SharesContext},
        subtitle::{self, SubtitleContext},
        transfers::{self, TransfersContext},
        trash::{self, TrashContext},
        upload::{self, PlannedUpload, UploadContext},
    },
};
use mypikpak_domain::{
    cloud::{CloudAdmission, CloudTaskKind},
    collections::{CollectionItem, CollectionNode},
    control::{
        AppFrame, ClientFrame, ClientHello, ControlError, ControlErrorCode, ControlOutcome,
        ControlReply, ControlRequest, ControlWait, ControlWrite, FindSort, OnConflict,
        PROTOCOL_VERSION, RenamePair, TaskRow, TransferSelection,
    },
    drive::{
        BatchItemResult, DriveEntry, DriveEntryDetail, DrivePage, EntryCategory, EntryId,
        EntryKind, FolderCreateOutcome, MutationReceiptId, RenameOutcome,
    },
    duplicates::{DuplicateQuery, DuplicateResult, KeepRule},
    error::DomainError,
    library::{
        EntityPage, FacetFilter, LibraryRoot, OrganizePlanPage, OrganizeProgressEvent,
        OrganizeStatusView, TagEditResult, TagRenameResult, WorkDetail, WorkSort, WriteOp,
        WriteProgressEvent,
    },
    playback::ServerPlayPage,
    settings::TerminalEvent,
    share::{
        CreatedShare, SaveTarget, ShareDetail, ShareExpiration, ShareId, ShareListPage,
        ShareListQuery,
    },
    transfers::{OperationId, TransferId},
    trash::{RestoreOutcome, TrashListQuery},
};
use tokio::sync::mpsc::{self, UnboundedSender};

fn dry_write(id: &str) -> ControlWrite {
    ControlWrite {
        request_id: id.to_owned(),
        dry_run: true,
    }
}

fn sample_file(id: &str, name: &str) -> DriveEntry {
    DriveEntry {
        id: EntryId(id.to_owned()),
        name: name.to_owned(),
        kind: EntryKind::File,
        category: EntryCategory::Other,
        size_bytes: Some(12),
        content_hash: None,
        modified_at: None,
        created_at: None,
        width: None,
        height: None,
        starred: false,
    }
}

fn sample_folder(id: &str, name: &str) -> DriveEntry {
    DriveEntry {
        id: EntryId(id.to_owned()),
        name: name.to_owned(),
        kind: EntryKind::Folder,
        category: EntryCategory::Folder,
        size_bytes: None,
        content_hash: None,
        modified_at: None,
        created_at: None,
        width: None,
        height: None,
        starred: false,
    }
}

fn sample_detail(entry: DriveEntry) -> DriveEntryDetail {
    DriveEntryDetail {
        entry,
        location_path: Vec::new(),
        created_at: None,
        folder_stats: None,
        add_source: None,
        source_link: None,
    }
}

/// Exhaustive list of every `ControlRequest` variant in the contract.
fn all_requests(upload_path: &str) -> Vec<ControlRequest> {
    use ControlRequest::*;
    vec![
        AppStatus,
        Quota,
        Ls {
            folder: None,
            limit: None,
        },
        Info { item: "/a".into() },
        Search {
            text: "a".into(),
            filter: None,
            limit: None,
        },
        Mkdir {
            write: dry_write("dry-mkdir"),
            path: "/new".into(),
            parents: false,
        },
        Mv {
            write: dry_write("dry-mv"),
            items: vec!["/a".into()],
            folder: "/b".into(),
        },
        Cp {
            write: dry_write("dry-cp"),
            items: vec!["/a".into()],
            folder: "/b".into(),
        },
        Rename {
            write: dry_write("dry-rename"),
            item: "/a".into(),
            name: "b".into(),
        },
        Rm {
            write: dry_write("dry-rm"),
            items: vec!["/a".into()],
            confirmed: true,
        },
        TrashList { limit: None },
        TrashRestore {
            write: dry_write("dry-trash-restore"),
            ids: vec!["id-1".into()],
        },
        Upload {
            write: dry_write("dry-upload"),
            local_paths: vec![upload_path.to_owned()],
            folder: "/".into(),
            on_conflict: OnConflict::Fail,
            wait: ControlWait::Queued,
        },
        Download {
            write: dry_write("dry-download"),
            items: vec!["/a".into()],
            local_folder: None,
            wait: ControlWait::Queued,
        },
        TransfersList {
            state: None,
            limit: None,
        },
        TransfersPause {
            write: dry_write("dry-tr-pause"),
            transfers: TransferSelection::All,
        },
        TransfersResume {
            write: dry_write("dry-tr-resume"),
            transfers: TransferSelection::All,
        },
        TransfersCancel {
            write: dry_write("dry-tr-cancel"),
            transfers: TransferSelection::All,
            confirmed: true,
        },
        Add {
            write: dry_write("dry-add"),
            links: vec!["https://example.com/file.bin".into()],
            folder: None,
            wait: ControlWait::Queued,
        },
        TasksList {
            state: None,
            limit: None,
        },
        Find {
            folder: None,
            name: None,
            filter: None,
            larger: None,
            smaller: None,
            older: None,
            newer: None,
            sort: FindSort::Name,
            limit: None,
        },
        RenameMany {
            write: dry_write("dry-rename-many"),
            pairs: vec![RenamePair {
                item: "/a".into(),
                name: "a2".into(),
            }],
        },
        Star {
            write: dry_write("dry-star"),
            items: vec!["/a".into()],
            starred: true,
        },
        Duplicates {
            folder: None,
            larger: None,
            verify: false,
            limit: None,
        },
        ArchiveList {
            archive: "/a.zip".into(),
            inner: None,
            password: None,
            limit: None,
        },
        ArchiveStatus {
            operation: "op-1".into(),
        },
        Unpack {
            write: dry_write("dry-unpack"),
            archive: "/a.zip".into(),
            folder: None,
            inner: vec![],
            password: None,
            wait: ControlWait::Queued,
        },
        HistoryList { limit: None },
        LibraryRoots,
        LibraryRootAdd {
            write: dry_write("dry-lib-root-add"),
            folders: vec!["/lib".into()],
        },
        LibraryRootRemove {
            write: dry_write("dry-lib-root-remove"),
            folder: "/lib".into(),
            confirmed: true,
        },
        LibraryWorks {
            text: None,
            actor: None,
            tag: None,
            director: None,
            series: None,
            studio: None,
            label: None,
            state: None,
            subtitle: None,
            sort: None,
            limit: None,
        },
        LibraryInfo {
            work: "id:1".into(),
        },
        LibraryNames {
            kind: "actor".into(),
            text: None,
            limit: None,
        },
        LibraryTag {
            write: dry_write("dry-lib-tag"),
            works: vec!["id:1".into()],
            add: vec!["t".into()],
            remove: vec![],
        },
        LibraryTagRename {
            write: dry_write("dry-lib-tag-rename"),
            tag: "id:1".into(),
            name: "new".into(),
            confirmed: true,
        },
        LibraryCode {
            write: dry_write("dry-lib-code"),
            work: "id:1".into(),
            code: Some("ABC-1".into()),
        },
        LibrarySync {
            write: dry_write("dry-lib-sync"),
        },
        ScrapePreview {
            write: dry_write("dry-scrape-preview"),
            works: vec!["id:1".into()],
            wait: ControlWait::Queued,
        },
        ScrapeResults {
            job: None,
            limit: None,
        },
        ScrapeChoose {
            write: dry_write("dry-scrape-choose"),
            job: "j-1".into(),
            work: "id:1".into(),
            candidate: "c-1".into(),
        },
        ScrapeApply {
            write: dry_write("dry-scrape-apply"),
            job: "j-1".into(),
            works: vec![],
            overwrite_cover: false,
            subtitles: false,
            confirmed: true,
            wait: ControlWait::Queued,
        },
        OrganizePlan {
            write: dry_write("dry-org-plan"),
            works: vec!["id:1".into()],
            folder: "/org".into(),
            all_together: false,
        },
        OrganizeRun {
            write: dry_write("dry-org-run"),
            plan: "p-1".into(),
            rows: None,
            confirmed: true,
            wait: ControlWait::Queued,
        },
        OrganizeStatus,
        OrganizeStop {
            write: dry_write("dry-org-stop"),
        },
        OrganizeResume {
            write: dry_write("dry-org-resume"),
        },
        OrganizeUndo {
            write: dry_write("dry-org-undo"),
            confirmed: true,
            wait: ControlWait::Queued,
        },
        CollectionsList,
        CollectionItems {
            collection: "c".into(),
            below: false,
            limit: None,
        },
        CollectionCreate {
            write: dry_write("dry-col-create"),
            name: "c".into(),
            parent: None,
        },
        CollectionRename {
            write: dry_write("dry-col-rename"),
            collection: "c".into(),
            name: "c2".into(),
        },
        CollectionMove {
            write: dry_write("dry-col-move"),
            collection: "c".into(),
            parent: None,
        },
        CollectionAdd {
            write: dry_write("dry-col-add"),
            collection: "c".into(),
            items: vec!["/a".into()],
        },
        CollectionRemove {
            write: dry_write("dry-col-remove"),
            collection: "c".into(),
            items: vec!["/a".into()],
        },
        SharesList { limit: None },
        ShareInfo {
            share: "s-1".into(),
        },
        ShareCreate {
            write: dry_write("dry-share-create"),
            items: vec!["/a".into()],
            days: Some(7),
            until: None,
            password: false,
            confirmed: true,
        },
        ShareView {
            link: "https://example.invalid/s".into(),
            passcode: None,
            folder: None,
            limit: None,
        },
        ShareSave {
            write: dry_write("dry-share-save"),
            link: "https://example.invalid/s".into(),
            passcode: None,
            ids: vec![],
            folder: None,
        },
        Subtitle {
            write: dry_write("dry-subtitle"),
            video: "/a.mkv".into(),
            to_lang: "zh".into(),
            from_lang: None,
            wait: ControlWait::Queued,
        },
    ]
}

fn assert_classified(request: &ControlRequest) {
    use ControlRequest::*;
    match request {
        AppStatus
        | Quota
        | Ls { .. }
        | Info { .. }
        | Search { .. }
        | TrashList { .. }
        | TransfersList { .. }
        | TasksList { .. }
        | Find { .. }
        | Duplicates { .. }
        | ArchiveList { .. }
        | ArchiveStatus { .. }
        | HistoryList { .. }
        | LibraryRoots
        | LibraryWorks { .. }
        | LibraryInfo { .. }
        | LibraryNames { .. }
        | ScrapeResults { .. }
        | OrganizeStatus
        | CollectionsList
        | CollectionItems { .. }
        | SharesList { .. }
        | ShareInfo { .. }
        | ShareView { .. } => {
            assert!(request_write(request).is_none(), "{}", command_op(request));
        }
        Mkdir { .. }
        | Mv { .. }
        | Cp { .. }
        | Rename { .. }
        | Rm { .. }
        | TrashRestore { .. }
        | Upload { .. }
        | Download { .. }
        | TransfersPause { .. }
        | TransfersResume { .. }
        | TransfersCancel { .. }
        | Add { .. }
        | RenameMany { .. }
        | Star { .. }
        | Unpack { .. }
        | LibraryRootAdd { .. }
        | LibraryRootRemove { .. }
        | LibraryTag { .. }
        | LibraryTagRename { .. }
        | LibraryCode { .. }
        | LibrarySync { .. }
        | ScrapePreview { .. }
        | ScrapeChoose { .. }
        | ScrapeApply { .. }
        | OrganizePlan { .. }
        | OrganizeRun { .. }
        | OrganizeStop { .. }
        | OrganizeResume { .. }
        | OrganizeUndo { .. }
        | CollectionCreate { .. }
        | CollectionRename { .. }
        | CollectionMove { .. }
        | CollectionAdd { .. }
        | CollectionRemove { .. }
        | ShareCreate { .. }
        | ShareSave { .. }
        | Subtitle { .. } => {
            let write = request_write(request).expect("writing command must expose ControlWrite");
            assert!(write.dry_run, "{}", command_op(request));
        }
    }
}

/// Shared stand-in counter that records every writing method call across all areas.
struct DryRunStandIn {
    write_calls: Arc<AtomicUsize>,
    called_methods: Arc<Mutex<Vec<&'static str>>>,
}

impl DryRunStandIn {
    fn new(write_calls: Arc<AtomicUsize>, called_methods: Arc<Mutex<Vec<&'static str>>>) -> Self {
        Self {
            write_calls,
            called_methods,
        }
    }

    fn record_write(&self, method: &'static str) {
        self.write_calls.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut methods) = self.called_methods.lock() {
            methods.push(method);
        }
    }
}

impl DriveContext for DryRunStandIn {
    fn resolve_for_write_cached<'a>(
        &'a self,
        _session_id: &'a str,
        address: &'a str,
        _cache: &'a mut WriteFolderCache,
    ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
        let resolved = match address {
            "/" => ResolvedPath::Root,
            "/b" | "/new" => ResolvedPath::Entry(sample_folder("dir-b", "b")),
            other => ResolvedPath::Entry(sample_file("file-a", other.trim_start_matches('/'))),
        };
        Box::pin(async move { Ok(resolved) })
    }

    fn list_folder_strict<'a>(
        &'a self,
        _session_id: &'a str,
        _folder: Option<&'a EntryId>,
    ) -> BoxFuture<'a, Result<Vec<DriveEntry>, DomainError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn get_entry<'a>(
        &'a self,
        _session_id: &'a str,
        id: &'a EntryId,
    ) -> BoxFuture<'a, Result<DriveEntryDetail, DomainError>> {
        let entry = sample_file(&id.0, "a");
        Box::pin(async move { Ok(sample_detail(entry)) })
    }

    fn create_folder<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        _parent_id: Option<EntryId>,
        _name: String,
    ) -> BoxFuture<'a, Result<FolderCreateOutcome, DomainError>> {
        self.record_write("drive.create_folder");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn rename_entry<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        _entry_id: EntryId,
        _new_name: String,
    ) -> BoxFuture<'a, Result<RenameOutcome, DomainError>> {
        self.record_write("drive.rename_entry");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn move_entries_with_hints<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        _entry_ids: Vec<EntryId>,
        _target: Option<EntryId>,
        _hints: MoveHints,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>> {
        self.record_write("drive.move_entries_with_hints");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn copy_entries<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        _entry_ids: Vec<EntryId>,
        _target: Option<EntryId>,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>> {
        self.record_write("drive.copy_entries");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn pending_receipt<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
    ) -> BoxFuture<'a, Result<MutationReceiptId, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

impl TrashContext for DryRunStandIn {
    fn resolve_for_write_cached<'a>(
        &'a self,
        _session_id: &'a str,
        _address: &'a str,
        _cache: &'a mut WriteFolderCache,
    ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
        Box::pin(async { Ok(ResolvedPath::Entry(sample_file("file-a", "a"))) })
    }

    fn get_entry<'a>(
        &'a self,
        _session_id: &'a str,
        id: &'a EntryId,
    ) -> BoxFuture<'a, Result<DriveEntryDetail, DomainError>> {
        let entry = sample_file(&id.0, "a");
        Box::pin(async move { Ok(sample_detail(entry)) })
    }

    fn move_to_trash<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        _entry_ids: Vec<EntryId>,
    ) -> BoxFuture<'a, Result<Vec<BatchItemResult>, DomainError>> {
        self.record_write("trash.move_to_trash");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn list_trash<'a>(
        &'a self,
        _session_id: &'a str,
        _query: TrashListQuery,
    ) -> BoxFuture<'a, Result<TrashListOutcome, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn restore_entries<'a>(
        &'a self,
        _session_id: &'a str,
        _request_id: &'a str,
        _entry_ids: Vec<EntryId>,
        _target: Option<EntryId>,
    ) -> BoxFuture<'a, Result<RestoreOutcome, DomainError>> {
        self.record_write("trash.restore_entries");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn pending_receipt(
        &self,
        _session_id: &str,
        _request_id: &str,
    ) -> Result<MutationReceiptId, DomainError> {
        Err(DomainError::UnsupportedCapability)
    }
}

impl ExtrasContext for DryRunStandIn {
    fn resolve_for_read(
        &self,
        _session_id: &str,
        _address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        Box::pin(async { Ok(ResolvedPath::Entry(sample_file("arc-1", "a.zip"))) })
    }

    fn resolve_for_write(
        &self,
        _session_id: &str,
        _address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        Box::pin(async { Ok(ResolvedPath::Entry(sample_file("file-a", "a"))) })
    }

    fn get_entry(
        &self,
        _session_id: &str,
        id: &EntryId,
    ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>> {
        let entry = sample_file(&id.0, "a.zip");
        Box::pin(async move {
            Ok(DriveEntryDetail {
                entry,
                location_path: Vec::new(),
                created_at: None,
                folder_stats: None,
                add_source: None,
                source_link: None,
            })
        })
    }

    fn set_starred(
        &self,
        _session_id: &str,
        _request_id: &str,
        _entry_ids: Vec<EntryId>,
        _starred: bool,
    ) -> BoxFuture<'_, Result<Vec<BatchItemResult>, DomainError>> {
        self.record_write("extras.set_starred");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn find_duplicates(
        &self,
        _session_id: &str,
        _search_id: &str,
        _query: DuplicateQuery,
    ) -> BoxFuture<'_, Result<DuplicateResult, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn duplicate_keep_rules(
        &self,
        _session_id: &str,
    ) -> BoxFuture<'_, Result<Vec<KeepRule>, DomainError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn verify_duplicates(
        &self,
        _session_id: &str,
        _entry_ids: Vec<EntryId>,
    ) -> BoxFuture<'_, Result<Vec<DuplicateVerification>, DomainError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn list_archive(
        &self,
        _session_id: &str,
        _input: ArchiveListInput,
    ) -> BoxFuture<'_, Result<ArchiveListing, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn issue_extract_operation(
        &self,
        _session_id: &str,
        _input: ArchiveIssueInput,
    ) -> BoxFuture<'_, Result<OperationId, DomainError>> {
        self.record_write("extras.issue_extract_operation");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn start_extract(
        &self,
        _session_id: &str,
        _input: ExtractInput,
    ) -> BoxFuture<'_, Result<ExtractStart, DomainError>> {
        self.record_write("extras.start_extract");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn extract_status(
        &self,
        _session_id: &str,
        _operation_id: &OperationId,
    ) -> BoxFuture<'_, Result<ExtractStatusView, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn watch_extract(&self, _session_id: String, _account_scope: String, _op: OperationId) {
        self.record_write("extras.watch_extract");
    }

    fn list_history_page(
        &self,
        _session_id: &str,
        _page_token: Option<&str>,
    ) -> BoxFuture<'_, Result<ServerPlayPage, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn poll_wait(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

impl TransfersContext for DryRunStandIn {
    fn snapshot(&self, _session_id: &str) -> BoxFuture<'_, Result<TransferSnapshot, DomainError>> {
        Box::pin(async {
            Ok(TransferSnapshot {
                session_id: "s-dry".to_owned(),
                revision: 0,
                tasks: Vec::new(),
            })
        })
    }

    fn upload_folders(
        &self,
        _session_id: &str,
    ) -> BoxFuture<'_, Result<UploadFoldersView, DomainError>> {
        Box::pin(async {
            Ok(UploadFoldersView {
                revision: 0,
                jobs: Vec::new(),
                pace: UploadPaceView::default(),
                total: UploadFolderTotalView::default(),
            })
        })
    }

    fn control(
        &self,
        _session_id: &str,
        _action: ControlAction,
        _ids: Vec<TransferId>,
    ) -> BoxFuture<'_, Result<mypikpak_core::transfers::ControlOutcome, DomainError>> {
        self.record_write("transfers.control");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn control_upload_folders(
        &self,
        _session_id: &str,
        _action: FolderControlAction,
        _job_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<UploadFoldersView, DomainError>> {
        self.record_write("transfers.control_upload_folders");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn hold_restored_folders(&self, _hold: bool) {
        self.record_write("transfers.hold_restored_folders");
    }

    fn subscribe(
        &self,
        _session_id: &str,
    ) -> BoxFuture<'_, Result<mpsc::Receiver<TransferEvent>, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn list_folder_strict(
        &self,
        _session_id: &str,
        _folder: Option<EntryId>,
    ) -> BoxFuture<'_, Result<Vec<DriveEntry>, DomainError>> {
        Box::pin(async { Ok(vec![sample_file("file-a", "a")]) })
    }

    fn get_entry(
        &self,
        _session_id: &str,
        id: EntryId,
    ) -> BoxFuture<'_, Result<DriveEntry, DomainError>> {
        Box::pin(async move { Ok(sample_file(&id.0, "a")) })
    }

    fn enqueue_download(
        &self,
        _session_id: &str,
        _request_id: String,
        _entry_ids: Vec<EntryId>,
        _destination: Destination,
    ) -> BoxFuture<'_, Result<EnqueueOutcome, DomainError>> {
        self.record_write("transfers.enqueue_download");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn issue_destination(
        &self,
        _session_id: &str,
        _path: PathBuf,
        _label: String,
    ) -> BoxFuture<'_, Result<Destination, DomainError>> {
        self.record_write("transfers.issue_destination");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn default_download_folder(
        &self,
        _session_id: &str,
    ) -> BoxFuture<'_, Result<(PathBuf, String), DomainError>> {
        Box::pin(async { Ok((PathBuf::from("C:\\tmp"), "tmp".to_owned())) })
    }

    fn folder_exists(&self, _path: PathBuf) -> BoxFuture<'_, bool> {
        Box::pin(async { true })
    }

    fn monotonic_ms(&self) -> u64 {
        0
    }
}

impl UploadContext for DryRunStandIn {
    fn resolve_folder<'a>(
        &'a self,
        _call: &'a Call<'a>,
        _folder: &'a str,
    ) -> BoxFuture<'a, Result<Option<EntryId>, ResolveError>> {
        Box::pin(async { Ok(None) })
    }

    fn list_folder_strict<'a>(
        &'a self,
        _call: &'a Call<'a>,
        _folder: Option<&'a EntryId>,
    ) -> BoxFuture<'a, Result<Vec<DriveEntry>, DomainError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn protected_roots(&self) -> &[PathBuf] {
        &[]
    }

    fn enqueue<'a>(
        &'a self,
        _call: &'a Call<'a>,
        _request_id: String,
        _target: Option<EntryId>,
        _plan: Vec<PlannedUpload>,
    ) -> BoxFuture<'a, Result<Vec<upload::EnqueuedPath>, DomainError>> {
        self.record_write("upload.enqueue");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn transfers(&self) -> Option<&dyn TransfersContext> {
        None
    }
}

impl CloudContext for DryRunStandIn {
    fn resolve_folder<'a>(
        &'a self,
        _call: &'a Call<'a>,
        _folder: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>, ResolveError>> {
        Box::pin(async { Ok(None) })
    }

    fn create_tasks<'a>(
        &'a self,
        _call: &'a Call<'a>,
        _request_id: String,
        _target_folder_id: Option<String>,
        _lines: Vec<(u32, CloudTaskKind, String)>,
    ) -> BoxFuture<'a, Result<Vec<CloudAdmission>, DomainError>> {
        self.record_write("cloud.create_tasks");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn list_tasks<'a>(
        &'a self,
        _call: &'a Call<'a>,
        _cursor: Option<String>,
    ) -> BoxFuture<'a, Result<(Vec<TaskRow>, Option<String>), DomainError>> {
        Box::pin(async { Ok((Vec::new(), None)) })
    }

    fn observe_terminal(&self) -> (Vec<TerminalEvent>, mpsc::UnboundedReceiver<TerminalEvent>) {
        let (_tx, rx) = mpsc::unbounded_channel();
        (Vec::new(), rx)
    }
}

impl LibraryContext for DryRunStandIn {
    fn resolve_for_read(
        &self,
        _session_id: &str,
        _address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        Box::pin(async { Ok(ResolvedPath::Entry(sample_folder("1", "lib"))) })
    }

    fn resolve_for_write(
        &self,
        _session_id: &str,
        _address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        Box::pin(async { Ok(ResolvedPath::Entry(sample_folder("1", "lib"))) })
    }

    fn get_entry(
        &self,
        _session_id: &str,
        id: &EntryId,
    ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>> {
        let entry = sample_folder(&id.0, "lib");
        Box::pin(async move { Ok(sample_detail(entry)) })
    }

    fn roots(&self, _session_id: &str) -> BoxFuture<'_, Result<Vec<LibraryRoot>, DomainError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn import_roots(
        &self,
        _session_id: &str,
        _folder_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<(usize, usize, usize), DomainError>> {
        self.record_write("library.import_roots");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn remove_root(
        &self,
        _session_id: &str,
        _root_id: &str,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        self.record_write("library.remove_root");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn works_page(
        &self,
        _session_id: &str,
        _filter: FacetFilter,
        _sort: WorkSort,
        _cursor: Option<String>,
        _limit: u32,
    ) -> BoxFuture<'_, Result<WorksPage, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn work_detail(
        &self,
        _session_id: &str,
        _folder_id: &str,
    ) -> BoxFuture<'_, Result<WorkDetail, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn entities_page(
        &self,
        _session_id: &str,
        _kind: String,
        _sort: String,
        _cursor: Option<String>,
        _query: Option<String>,
        _limit: u32,
    ) -> BoxFuture<'_, Result<EntityPage, DomainError>> {
        Box::pin(async {
            Ok(EntityPage {
                items: Vec::new(),
                next_cursor: None,
                total: Some(0),
                missing_photos: None,
            })
        })
    }

    fn tags_edit(
        &self,
        _session_id: &str,
        _request_id: &str,
        _folder_ids: Vec<String>,
        _add: Vec<String>,
        _remove: Vec<i64>,
    ) -> BoxFuture<'_, Result<TagEditResult, DomainError>> {
        self.record_write("library.tags_edit");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn tag_rename(
        &self,
        _session_id: &str,
        _entity_id: i64,
        _name: String,
        _confirm_merge: bool,
    ) -> BoxFuture<'_, Result<TagRenameResult, DomainError>> {
        self.record_write("library.tag_rename");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn set_manual_code(
        &self,
        _session_id: &str,
        _folder_id: &str,
        _code: Option<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        self.record_write("library.set_manual_code");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn request_sync(&self, _session_id: &str) -> BoxFuture<'_, Result<(), DomainError>> {
        self.record_write("library.request_sync");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn schedule_nfo_writes(&self, _session_id: &str, _op_ids: Vec<String>) {
        self.record_write("library.schedule_nfo_writes");
    }
}

impl ScrapeContext for DryRunStandIn {
    fn find_works<'a>(
        &'a self,
        _call: &'a Call<'_>,
        works: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<String>, ControlError>> {
        let out = works.to_vec();
        Box::pin(async move { Ok(out) })
    }

    fn preview_start_cli<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _request_id: &'a str,
        _folder_ids: Vec<String>,
        _events: UnboundedSender<ScrapeJobEvent>,
    ) -> BoxFuture<'a, Result<ScrapeJobStart, DomainError>> {
        self.record_write("scrape.preview_start_cli");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn preview_status<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ScrapeStatus, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn preview_results<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: &'a str,
        _cursor: Option<&'a str>,
        _limit: u32,
    ) -> BoxFuture<'a, Result<ScrapeResultsPage, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn choose<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: &'a str,
        _folder_id: &'a str,
        _candidate_id: &'a str,
    ) -> BoxFuture<'a, Result<(), DomainError>> {
        self.record_write("scrape.choose");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn matched_ids<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: &'a str,
    ) -> BoxFuture<'a, Result<Vec<String>, DomainError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn commit<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: &'a str,
        _folder_ids: &'a [String],
        _overwrite_cover: bool,
        _with_subtitles: bool,
        _events: UnboundedSender<WriteProgressEvent>,
    ) -> BoxFuture<'a, Result<Vec<String>, DomainError>> {
        self.record_write("scrape.commit");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn spawn_commit<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _job: String,
        _folder_ids: Vec<String>,
        _overwrite_cover: bool,
        _with_subtitles: bool,
    ) -> BoxFuture<'a, Result<(), DomainError>> {
        self.record_write("scrape.spawn_commit");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn write_ops_list<'a>(
        &'a self,
        _call: &'a Call<'_>,
    ) -> BoxFuture<'a, Result<Vec<WriteOp>, DomainError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

impl OrganizeContext for DryRunStandIn {
    fn find_works<'a>(
        &'a self,
        _call: &'a Call<'_>,
        works: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<String>, ControlError>> {
        let out = works.to_vec();
        Box::pin(async move { Ok(out) })
    }

    fn resolve_folder<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _folder: &'a str,
    ) -> BoxFuture<'a, Result<String, ControlError>> {
        Box::pin(async { Ok("dir-org".to_owned()) })
    }

    fn organize_preview<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _folder_ids: Vec<String>,
        _destination_id: String,
        _all_together: bool,
    ) -> BoxFuture<'a, Result<OrganizePlanStart, DomainError>> {
        self.record_write("organize.organize_preview");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn organize_plan_page<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _plan_id: &'a str,
        _cursor: Option<&'a str>,
        _limit: u32,
    ) -> BoxFuture<'a, Result<OrganizePlanPage, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn organize_start<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _plan_id: &'a str,
        _selected_rows: Option<Vec<String>>,
        _events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>> {
        self.record_write("organize.organize_start");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn organize_status<'a>(
        &'a self,
        _call: &'a Call<'_>,
    ) -> BoxFuture<'a, Result<Option<OrganizeStatusView>, DomainError>> {
        Box::pin(async { Ok(None) })
    }

    fn organize_stop<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _run_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<(), DomainError>> {
        self.record_write("organize.organize_stop");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn organize_resume<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>> {
        self.record_write("organize.organize_resume");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn organize_undo<'a>(
        &'a self,
        _call: &'a Call<'_>,
        _events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> BoxFuture<'a, Result<String, DomainError>> {
        self.record_write("organize.organize_undo");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

impl CollectionsContext for DryRunStandIn {
    fn list_tree(
        &self,
        _session_id: &str,
    ) -> BoxFuture<'_, Result<Vec<CollectionNode>, DomainError>> {
        Box::pin(async {
            Ok(vec![CollectionNode {
                collection_id: "col-1".to_owned(),
                name: "c".to_owned(),
                parent_id: None,
                item_count: 0,
                direct_item_count: 0,
                created_at_ms: 0,
                updated_at_ms: 0,
            }])
        })
    }

    fn list_items(
        &self,
        _session_id: &str,
        _collection_id: &str,
        _include_descendants: bool,
    ) -> BoxFuture<'_, Result<Vec<CollectionItem>, DomainError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn create(
        &self,
        _session_id: &str,
        _parent_id: Option<String>,
        _name: String,
    ) -> BoxFuture<'_, Result<CollectionNode, DomainError>> {
        self.record_write("collections.create");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn rename(
        &self,
        _session_id: &str,
        _collection_id: &str,
        _name: String,
    ) -> BoxFuture<'_, Result<CollectionNode, DomainError>> {
        self.record_write("collections.rename");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn move_collection(
        &self,
        _session_id: &str,
        _collection_id: &str,
        _new_parent_id: Option<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        self.record_write("collections.move_collection");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn add_members(
        &self,
        _session_id: &str,
        _collection_id: &str,
        _entry_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        self.record_write("collections.add_members");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn remove_members(
        &self,
        _session_id: &str,
        _collection_id: &str,
        _entry_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        self.record_write("collections.remove_members");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn resolve_for_write(
        &self,
        _session_id: &str,
        _address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        Box::pin(async { Ok(ResolvedPath::Entry(sample_file("file-a", "a"))) })
    }
}

impl SharesContext for DryRunStandIn {
    fn resolve_for_write(
        &self,
        _session_id: &str,
        _address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        Box::pin(async { Ok(ResolvedPath::Entry(sample_file("file-a", "a"))) })
    }

    fn list(
        &self,
        _session_id: &str,
        _query: ShareListQuery,
    ) -> BoxFuture<'_, Result<ShareListPage, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn get(
        &self,
        _session_id: &str,
        _id: ShareId,
    ) -> BoxFuture<'_, Result<ShareDetail, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn create(
        &self,
        _session_id: &str,
        _request_id: &str,
        _entry_ids: Vec<String>,
        _expiration: ShareExpiration,
        _require_password: bool,
    ) -> BoxFuture<'_, Result<CreatedShare, DomainError>> {
        self.record_write("shares.create");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn resolve(
        &self,
        _session_id: &str,
        _link: &str,
        _passcode: Option<String>,
    ) -> BoxFuture<'_, Result<ResolvedShare, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn browse(
        &self,
        _session_id: &str,
        _handle: &str,
        _parent: Option<EntryId>,
        _cursor: Option<String>,
    ) -> BoxFuture<'_, Result<DrivePage, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn save(
        &self,
        _session_id: &str,
        _request_id: &str,
        _link: &str,
        _passcode: Option<String>,
        _ids: Vec<String>,
        _target: SaveTarget,
    ) -> BoxFuture<'_, Result<SavedShare, DomainError>> {
        self.record_write("shares.save");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn pending_receipt(&self, _session_id: &str, _request_id: &str) -> Option<String> {
        None
    }
}

impl SubtitleContext for DryRunStandIn {
    fn resolve_for_write<'a>(
        &'a self,
        _session_id: &'a str,
        _address: &'a str,
    ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
        let mut entry = sample_file("file-video", "a.mkv");
        entry.category = EntryCategory::Video;
        Box::pin(async move { Ok(ResolvedPath::Entry(entry)) })
    }

    fn get_entry<'a>(
        &'a self,
        _session_id: &'a str,
        id: &'a EntryId,
    ) -> BoxFuture<'a, Result<DriveEntryDetail, DomainError>> {
        let mut entry = sample_file(&id.0, "a.mkv");
        entry.category = EntryCategory::Video;
        Box::pin(async move {
            Ok(DriveEntryDetail {
                entry,
                location_path: Vec::new(),
                created_at: None,
                folder_stats: None,
                add_source: None,
                source_link: None,
            })
        })
    }

    fn watch(
        &self,
    ) -> tokio::sync::watch::Receiver<Vec<mypikpak_core::playback::subtitle_ai::RunSnapshot>> {
        tokio::sync::watch::channel(Vec::new()).1
    }

    fn start<'a>(
        &'a self,
        _session_id: &'a str,
        _request: mypikpak_core::playback::subtitle_ai::StartRequest,
    ) -> BoxFuture<'a, Result<mypikpak_core::playback::subtitle_ai::StartOutcome, DomainError>>
    {
        self.record_write("subtitle.start");
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

#[test]
fn cli_every_command_of_the_client_is_known_to_the_app() {
    for request in all_requests("C:\\tmp\\sample.bin") {
        let op = command_op(&request);
        assert!(op.starts_with("cli."), "unexpected op name: {op}");
        assert_classified(&request);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn cli_r8_every_writing_command_has_a_dry_run() {
    use mypikpak_desktop::platform::control_pipe::{
        Access, Connection, ControlHandler, ControlServer, read_frame, user_sid, write_frame,
    };
    use mypikpak_desktop::wiring::control::handshake;
    use tokio::net::windows::named_pipe::ClientOptions;

    let temp = tempfile::tempdir().unwrap();
    let sample = temp.path().join("dry.bin");
    std::fs::write(&sample, b"dry-run").unwrap();
    let sample_str = sample.to_string_lossy().into_owned();

    let write_calls = Arc::new(AtomicUsize::new(0));
    let called_methods = Arc::new(Mutex::new(Vec::new()));
    let stand_in = Arc::new(DryRunStandIn::new(
        Arc::clone(&write_calls),
        Arc::clone(&called_methods),
    ));

    struct DryRunHandler {
        stand_in: Arc<DryRunStandIn>,
    }

    impl ControlHandler for DryRunHandler {
        fn handle(
            &self,
            mut connection: Connection,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
            let stand_in = Arc::clone(&self.stand_in);
            Box::pin(async move {
                let timeout = Duration::from_secs(2);
                if !handshake(&mut connection, "0.0.0", "dry-run-inst", timeout).await {
                    return;
                }
                let Ok(ClientFrame::Request(request)) = connection.read(timeout).await else {
                    return;
                };
                let call = Call {
                    session_id: "s-dry",
                    account_scope: "acct-dry",
                };
                let mut sink = NoopSink;
                let (outcome, _) = match &request {
                    ControlRequest::Mkdir { .. }
                    | ControlRequest::Mv { .. }
                    | ControlRequest::Cp { .. }
                    | ControlRequest::Rename { .. }
                    | ControlRequest::RenameMany { .. } => {
                        drive::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    ControlRequest::Rm { .. } | ControlRequest::TrashRestore { .. } => {
                        trash::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    ControlRequest::Star { .. } | ControlRequest::Unpack { .. } => {
                        extras::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    ControlRequest::TransfersPause { .. }
                    | ControlRequest::TransfersResume { .. }
                    | ControlRequest::TransfersCancel { .. }
                    | ControlRequest::Download { .. } => {
                        transfers::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    ControlRequest::Upload { .. } => {
                        upload::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    ControlRequest::Add { .. } => {
                        cloud::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    ControlRequest::LibraryRootAdd { .. }
                    | ControlRequest::LibraryRootRemove { .. }
                    | ControlRequest::LibraryTag { .. }
                    | ControlRequest::LibraryTagRename { .. }
                    | ControlRequest::LibraryCode { .. }
                    | ControlRequest::LibrarySync { .. } => {
                        library::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    ControlRequest::ScrapePreview { .. }
                    | ControlRequest::ScrapeChoose { .. }
                    | ControlRequest::ScrapeApply { .. } => {
                        scrape::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    ControlRequest::OrganizePlan { .. }
                    | ControlRequest::OrganizeRun { .. }
                    | ControlRequest::OrganizeStop { .. }
                    | ControlRequest::OrganizeResume { .. }
                    | ControlRequest::OrganizeUndo { .. } => {
                        organize::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    ControlRequest::CollectionCreate { .. }
                    | ControlRequest::CollectionRename { .. }
                    | ControlRequest::CollectionMove { .. }
                    | ControlRequest::CollectionAdd { .. }
                    | ControlRequest::CollectionRemove { .. } => {
                        collections::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    ControlRequest::ShareCreate { .. } | ControlRequest::ShareSave { .. } => {
                        shares::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    ControlRequest::Subtitle { .. } => {
                        subtitle::run(stand_in.as_ref(), &call, &request, &mut sink).await
                    }
                    other => (
                        ControlOutcome::Error(ControlError::new(
                            ControlErrorCode::UnknownRequest,
                            command_op(other),
                            "non-write request reached dry-run handler",
                        )),
                        0,
                    ),
                };
                let _ = connection
                    .write(&AppFrame::Reply(ControlReply {
                        account: Some("acct-dry".into()),
                        outcome,
                    }))
                    .await;
            })
        }
    }

    let sid = user_sid().unwrap();
    let access = Arc::new(Access::new(&sid).unwrap());
    let pipe = format!(
        r"\\.\pipe\mypikpak.cli.dryrun.{}",
        new_instance_id().expect("random instance id")
    );
    let registry = TaskRegistry::new();
    let server = ControlServer::open(
        pipe.clone(),
        access,
        Arc::new(DryRunHandler { stand_in }),
        registry,
        TaskScope::named("test.cli_dry_run"),
    )
    .unwrap();

    let timeout = Duration::from_secs(2);
    let writes: Vec<ControlRequest> = all_requests(&sample_str)
        .into_iter()
        .filter(|req| request_write(req).is_some())
        .collect();
    assert!(!writes.is_empty());

    for request in writes {
        let mut client = ClientOptions::new().open(&pipe).unwrap();
        write_frame(
            &mut client,
            &ClientFrame::Hello(ClientHello {
                protocol: PROTOCOL_VERSION,
                client_version: "0.0.0".into(),
            }),
        )
        .await
        .unwrap();
        let hello: AppFrame = read_frame(&mut client, timeout).await.unwrap();
        assert!(matches!(hello, AppFrame::Hello(_)));
        write_frame(&mut client, &ClientFrame::Request(request.clone()))
            .await
            .unwrap();
        let reply: AppFrame = read_frame(&mut client, timeout).await.unwrap();
        match reply {
            AppFrame::Reply(ControlReply { outcome, .. }) => {
                assert!(
                    !matches!(
                        outcome,
                        ControlOutcome::Error(ControlError {
                            code: ControlErrorCode::UnknownRequest,
                            ..
                        })
                    ),
                    "dry-run returned UnknownRequest for {}",
                    command_op(&request)
                );
            }
            other => panic!("unexpected frame for {}: {other:?}", command_op(&request)),
        }
    }

    assert_eq!(
        called_methods.lock().unwrap().as_slice(),
        &[] as &[&str],
        "a dry-run command called writing service methods"
    );
    assert_eq!(
        write_calls.load(Ordering::Acquire),
        0,
        "a dry-run command called a writing service method"
    );
    server.close().await;
}

#[tokio::test]
async fn cli_r8_a_dry_run_needs_no_yes() {
    let write_calls = Arc::new(AtomicUsize::new(0));
    let called_methods = Arc::new(Mutex::new(Vec::new()));
    let stand_in = Arc::new(DryRunStandIn::new(
        Arc::clone(&write_calls),
        Arc::clone(&called_methods),
    ));
    let call = Call {
        session_id: "s-dry",
        account_scope: "acct-dry",
    };

    let cases: Vec<ControlRequest> = vec![
        ControlRequest::Rm {
            write: ControlWrite {
                request_id: "r-rm".into(),
                dry_run: true,
            },
            items: vec!["/a.mkv".into()],
            confirmed: false,
        },
        ControlRequest::TransfersCancel {
            write: ControlWrite {
                request_id: "r-tc".into(),
                dry_run: true,
            },
            transfers: TransferSelection::All,
            confirmed: false,
        },
        ControlRequest::LibraryRootRemove {
            write: ControlWrite {
                request_id: "r-lr".into(),
                dry_run: true,
            },
            folder: "id:root-1".into(),
            confirmed: false,
        },
        ControlRequest::LibraryTagRename {
            write: ControlWrite {
                request_id: "r-tr".into(),
                dry_run: true,
            },
            tag: "id:1".into(),
            name: "new-tag".into(),
            confirmed: false,
        },
        ControlRequest::ScrapeApply {
            write: ControlWrite {
                request_id: "r-sa".into(),
                dry_run: true,
            },
            job: "job-1".into(),
            works: vec!["id:w-1".into()],
            overwrite_cover: false,
            subtitles: false,
            confirmed: false,
            wait: ControlWait::Done,
        },
        ControlRequest::OrganizeRun {
            write: ControlWrite {
                request_id: "r-or".into(),
                dry_run: true,
            },
            plan: "plan-1".into(),
            rows: None,
            confirmed: false,
            wait: ControlWait::Done,
        },
        ControlRequest::OrganizeUndo {
            write: ControlWrite {
                request_id: "r-ou".into(),
                dry_run: true,
            },
            confirmed: false,
            wait: ControlWait::Done,
        },
        ControlRequest::ShareCreate {
            write: ControlWrite {
                request_id: "r-sc".into(),
                dry_run: true,
            },
            items: vec!["/a.mkv".into()],
            days: None,
            until: None,
            password: false,
            confirmed: false,
        },
    ];

    for request in cases {
        let mut sink = NoopSink;
        let (outcome, _) = match &request {
            ControlRequest::Rm { .. } => {
                trash::run(stand_in.as_ref(), &call, &request, &mut sink).await
            }
            ControlRequest::TransfersCancel { .. } => {
                transfers::run(stand_in.as_ref(), &call, &request, &mut sink).await
            }
            ControlRequest::LibraryRootRemove { .. } | ControlRequest::LibraryTagRename { .. } => {
                library::run(stand_in.as_ref(), &call, &request, &mut sink).await
            }
            ControlRequest::ScrapeApply { .. } => {
                scrape::run(stand_in.as_ref(), &call, &request, &mut sink).await
            }
            ControlRequest::OrganizeRun { .. } | ControlRequest::OrganizeUndo { .. } => {
                organize::run(stand_in.as_ref(), &call, &request, &mut sink).await
            }
            ControlRequest::ShareCreate { .. } => {
                shares::run(stand_in.as_ref(), &call, &request, &mut sink).await
            }
            other => panic!("unexpected variant: {}", command_op(other)),
        };
        assert!(
            !matches!(
                outcome,
                ControlOutcome::Error(ControlError {
                    code: ControlErrorCode::ConfirmationRequired,
                    ..
                })
            ),
            "dry-run {} must not require confirmation",
            command_op(&request)
        );
    }
    assert_eq!(called_methods.lock().unwrap().as_slice(), &[] as &[&str]);
    assert_eq!(write_calls.load(Ordering::Acquire), 0);
}
