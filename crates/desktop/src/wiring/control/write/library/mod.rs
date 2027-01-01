//! CLI-R18 library roots, works, entities, tags, manual code and sync.
//! Scrape and organize live in sibling modules and reuse [`find_works`].

use std::sync::Arc;

use mypikpak_core::{
    drive::{
        DriveService,
        resolve::{PathResolver, ResolveError, ResolvedPath},
    },
    library::{
        LIBRARY_ROOT_BATCH_MAX, LIBRARY_TAG_WORKS_MAX, LibraryService, WorksPage, write::WritePorts,
    },
    search::SearchService,
    tasks::TaskRegistry,
    transfers::ports::Clock,
};
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow,
        NameRow, RootRow, WorkMore, WorkRow,
    },
    drive::{DriveEntryDetail, EntryId, EntryKind},
    error::DomainError,
    library::{
        EntityPage, FacetFilter, LibraryRoot, TagEditResult, TagRenameResult, WorkDetail, WorkSort,
        WorkState,
    },
    limits::{
        CONTROL_LIST_DEFAULT_ROWS, CONTROL_WRITE_MAX_ITEMS,
        LIBRARY_ENTITY_PAGE_MAX as ENTITY_PAGE_MAX, LIBRARY_WORKS_PAGE_MAX as WORKS_PAGE_MAX,
    },
};

use super::super::{
    areas::Call,
    errors::{fixed_error, to_control_error},
    read::{BoxFuture, EventSink, emit_rows_in_chunks, resolve_error_to_control},
};
use crate::{commands::library::entities::schedule_nfo_writes, wiring::AppState};

/// Narrow services backing the CLI library commands.
pub trait LibraryContext: Send + Sync {
    // reuse-ignore: LibraryContext adapter over DriveService/SearchService PathResolver::for_read
    fn resolve_for_read(
        &self,
        session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>>;

    // reuse-ignore: LibraryContext adapter over DriveService/SearchService PathResolver::for_write
    fn resolve_for_write(
        &self,
        session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>>;

    // reuse-ignore: LibraryContext adapter over DriveService::get_entry for work/root paths
    fn get_entry(
        &self,
        session_id: &str,
        id: &EntryId,
    ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>>;

    // reuse-ignore: LibraryContext adapter over LibraryService::roots
    fn roots(&self, session_id: &str) -> BoxFuture<'_, Result<Vec<LibraryRoot>, DomainError>>;

    // reuse-ignore: LibraryContext adapter over LibraryService::import_roots
    fn import_roots(
        &self,
        session_id: &str,
        folder_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<(usize, usize, usize), DomainError>>;

    // reuse-ignore: LibraryContext adapter over LibraryService::remove_root
    fn remove_root(
        &self,
        session_id: &str,
        root_id: &str,
    ) -> BoxFuture<'_, Result<(), DomainError>>;

    // reuse-ignore: LibraryContext adapter over LibraryService::works_page
    fn works_page(
        &self,
        session_id: &str,
        filter: FacetFilter,
        sort: WorkSort,
        cursor: Option<String>,
        limit: u32,
    ) -> BoxFuture<'_, Result<WorksPage, DomainError>>;

    // reuse-ignore: LibraryContext adapter over LibraryService::work_detail
    fn work_detail(
        &self,
        session_id: &str,
        folder_id: &str,
    ) -> BoxFuture<'_, Result<WorkDetail, DomainError>>;

    // reuse-ignore: LibraryContext adapter over LibraryService::entities_page
    fn entities_page(
        &self,
        session_id: &str,
        kind: String,
        sort: String,
        cursor: Option<String>,
        query: Option<String>,
        limit: u32,
    ) -> BoxFuture<'_, Result<EntityPage, DomainError>>;

    // reuse-ignore: LibraryContext adapter over LibraryService::tags_edit
    fn tags_edit(
        &self,
        session_id: &str,
        request_id: &str,
        folder_ids: Vec<String>,
        add: Vec<String>,
        remove: Vec<i64>,
    ) -> BoxFuture<'_, Result<TagEditResult, DomainError>>;

    // reuse-ignore: LibraryContext adapter over LibraryService::tag_rename
    fn tag_rename(
        &self,
        session_id: &str,
        entity_id: i64,
        name: String,
        confirm_merge: bool,
    ) -> BoxFuture<'_, Result<TagRenameResult, DomainError>>;

    // reuse-ignore: LibraryContext adapter over LibraryService::set_manual_code
    fn set_manual_code(
        &self,
        session_id: &str,
        folder_id: &str,
        code: Option<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>>;

    // reuse-ignore: LibraryContext adapter over LibraryService::request_sync
    fn request_sync(&self, session_id: &str) -> BoxFuture<'_, Result<(), DomainError>>;

    // reuse-ignore: B4 schedules NFO rewrites through the page's shared helper
    fn schedule_nfo_writes(&self, session_id: &str, op_ids: Vec<String>);
}

type WritePortParts = (
    Arc<dyn mypikpak_core::library::ports::StagingPort>,
    Arc<dyn mypikpak_core::library::ports::CloudWritePort>,
    Arc<mypikpak_core::library::PreviewQueue>,
);

/// `AppState` adapter for CLI library commands.
pub struct AppLibrary {
    library: Option<Arc<LibraryService>>,
    drive: Arc<DriveService>,
    search: Arc<SearchService>,
    clock: Arc<dyn Clock>,
    tasks: TaskRegistry,
    write_ports: Option<WritePortParts>,
}

impl AppLibrary {
    // reuse-ignore: clones only the Arcs needed by write::library
    pub fn from_state(state: &AppState) -> Self {
        let write_ports = state.scrape.as_ref().map(|runtime| {
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let ports = runtime.ports(tx);
            (ports.staging, ports.cloud, ports.queue)
        });
        Self {
            library: state.library.clone(),
            drive: Arc::clone(&state.drive),
            search: Arc::clone(&state.search),
            clock: Arc::clone(&state.clock),
            tasks: state.tasks.clone(),
            write_ports,
        }
    }

    fn require_library(&self) -> Result<Arc<LibraryService>, DomainError> {
        self.library.clone().ok_or(DomainError::StorageFailed)
    }
}

impl LibraryContext for AppLibrary {
    // reuse-ignore: CLI control handler/adapter for resolve_for_read; distinct from resolve_for_read
    fn resolve_for_read(
        &self,
        session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        let drive = Arc::clone(&self.drive);
        let search = Arc::clone(&self.search);
        let session_id = session_id.to_owned();
        let address = address.to_owned();
        Box::pin(async move {
            PathResolver {
                drive: drive.as_ref(),
                search: search.as_ref(),
            }
            .for_read(&session_id, &address)
            .await
        })
    }

    fn resolve_for_write(
        &self,
        session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
        let drive = Arc::clone(&self.drive);
        let search = Arc::clone(&self.search);
        let session_id = session_id.to_owned();
        let address = address.to_owned();
        Box::pin(async move {
            PathResolver {
                drive: drive.as_ref(),
                search: search.as_ref(),
            }
            .for_write(&session_id, &address)
            .await
        })
    }

    fn get_entry(
        &self,
        session_id: &str,
        id: &EntryId,
    ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>> {
        let drive = Arc::clone(&self.drive);
        let session_id = session_id.to_owned();
        let id = id.clone();
        Box::pin(async move { drive.get_entry(&session_id, &id).await })
    }

    fn roots(&self, session_id: &str) -> BoxFuture<'_, Result<Vec<LibraryRoot>, DomainError>> {
        let svc = match self.require_library() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || svc.roots(&session_id))
                .await
                .map_err(|_| DomainError::StorageFailed)?
        })
    }

    // reuse-ignore: CLI control handler/adapter for import_roots; distinct from add_members
    fn import_roots(
        &self,
        session_id: &str,
        folder_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<(usize, usize, usize), DomainError>> {
        let svc = match self.require_library() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let clock = Arc::clone(&self.clock);
        let session_id = session_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                let now = i64::try_from(clock.unix_ms()).unwrap_or(0);
                let imported = svc.import_roots(&session_id, &folder_ids, now)?;
                svc.request_sync(&session_id).map(|()| imported)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn remove_root(
        &self,
        session_id: &str,
        root_id: &str,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        let svc = match self.require_library() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        let root_id = root_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || svc.remove_root(&session_id, &root_id))
                .await
                .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn works_page(
        &self,
        session_id: &str,
        filter: FacetFilter,
        sort: WorkSort,
        cursor: Option<String>,
        limit: u32,
    ) -> BoxFuture<'_, Result<WorksPage, DomainError>> {
        let svc = match self.require_library() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                svc.works_page(&session_id, &filter, sort, cursor.as_deref(), limit)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn work_detail(
        &self,
        session_id: &str,
        folder_id: &str,
    ) -> BoxFuture<'_, Result<WorkDetail, DomainError>> {
        let svc = match self.require_library() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        let folder_id = folder_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || svc.work_detail(&session_id, &folder_id))
                .await
                .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn entities_page(
        &self,
        session_id: &str,
        kind: String,
        sort: String,
        cursor: Option<String>,
        query: Option<String>,
        limit: u32,
    ) -> BoxFuture<'_, Result<EntityPage, DomainError>> {
        let svc = match self.require_library() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                svc.entities_page(
                    &session_id,
                    &kind,
                    &sort,
                    cursor.as_deref(),
                    query.as_deref(),
                    limit,
                )
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn tags_edit(
        &self,
        session_id: &str,
        request_id: &str,
        folder_ids: Vec<String>,
        add: Vec<String>,
        remove: Vec<i64>,
    ) -> BoxFuture<'_, Result<TagEditResult, DomainError>> {
        let svc = match self.require_library() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        let request_id = request_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                svc.tags_edit(&session_id, &request_id, &folder_ids, &add, &remove)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn tag_rename(
        &self,
        session_id: &str,
        entity_id: i64,
        name: String,
        confirm_merge: bool,
    ) -> BoxFuture<'_, Result<TagRenameResult, DomainError>> {
        let svc = match self.require_library() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                svc.tag_rename(&session_id, entity_id, &name, confirm_merge)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    // reuse-ignore: CLI control handler/adapter for set_manual_code; distinct from create
    fn set_manual_code(
        &self,
        session_id: &str,
        folder_id: &str,
        code: Option<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        let svc = match self.require_library() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let clock = Arc::clone(&self.clock);
        let session_id = session_id.to_owned();
        let folder_id = folder_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                let now = i64::try_from(clock.unix_ms()).unwrap_or(0);
                svc.set_manual_code(&session_id, &folder_id, code.as_deref(), now)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn request_sync(&self, session_id: &str) -> BoxFuture<'_, Result<(), DomainError>> {
        let svc = match self.require_library() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        Box::pin(async move { svc.request_sync(&session_id) })
    }

    fn schedule_nfo_writes(&self, session_id: &str, op_ids: Vec<String>) {
        if op_ids.is_empty() {
            return;
        }
        let (Some(svc), Some((staging, cloud, queue))) =
            (self.library.clone(), self.write_ports.clone())
        else {
            return;
        };
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let ports = WritePorts {
            staging,
            cloud,
            queue,
            events: tx,
        };
        schedule_nfo_writes(&self.tasks, session_id.to_owned(), svc, ports, op_ids);
    }
}

/// Resolves a list of works (folder path, `id:<id>`, or code) to folder ids in
/// the exact order given. Shared with scrape and organize.
pub async fn find_works(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    works: &[String],
) -> Result<Vec<String>, ControlError> {
    let mut ids = Vec::with_capacity(works.len());
    for work in works {
        ids.push(find_one_work(ctx, call, work).await?);
    }
    Ok(ids)
}

/// Boxed wrapper for `find_works` shared by scrape and organize context impls.
pub fn find_works_boxed<'a>(
    ctx: &'a dyn LibraryContext,
    call: &'a Call<'_>,
    works: &'a [String],
) -> BoxFuture<'a, Result<Vec<String>, ControlError>> {
    Box::pin(find_works(ctx, call, works))
}

// reuse-ignore: CLI control handler/adapter for find_one_work; distinct from resolve_folder
async fn find_one_work(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    work: &str,
) -> Result<String, ControlError> {
    let trimmed = work.trim();
    if trimmed.is_empty() {
        return Err(fixed_error(ControlErrorCode::Usage));
    }
    if let Some(id) = trimmed.strip_prefix("id:") {
        if id.is_empty() {
            return Err(fixed_error(ControlErrorCode::Usage));
        }
        return Ok(id.to_owned());
    }
    if trimmed.starts_with('/') {
        return match ctx.resolve_for_read(call.session_id, trimmed).await {
            Ok(ResolvedPath::Entry(entry)) if entry.kind == EntryKind::Folder => Ok(entry.id.0),
            Ok(ResolvedPath::Entry(_)) | Ok(ResolvedPath::Root) => {
                Err(fixed_error(ControlErrorCode::Usage))
            }
            Err(error) => Err(resolve_error_to_control(error)),
        };
    }

    let wanted = trimmed.to_ascii_lowercase();
    let filter = FacetFilter {
        query: Some(trimmed.to_owned()),
        ..Default::default()
    };
    let mut matches = Vec::new();
    let mut cursor = None;
    loop {
        let (works, next_cursor, _) = ctx
            .works_page(
                call.session_id,
                filter.clone(),
                WorkSort::Added,
                cursor,
                WORKS_PAGE_MAX,
            )
            .await
            .map_err(to_control_error)?;
        for item in works {
            let code_match = item
                .code
                .as_deref()
                .is_some_and(|code| code.eq_ignore_ascii_case(&wanted));
            let manual_match = item
                .manual_code
                .as_deref()
                .is_some_and(|code| code.eq_ignore_ascii_case(&wanted));
            if code_match || manual_match {
                matches.push(item.folder_id);
            }
        }
        cursor = next_cursor;
        if cursor.is_none() || matches.len() > 1 {
            break;
        }
    }
    match matches.len() {
        0 => Err(fixed_error(ControlErrorCode::NotFound)),
        1 => Ok(matches.remove(0)),
        _ => Err(ambiguous_error(
            "More than one work has this code.",
            matches,
        )),
    }
}

async fn resolve_entity_id(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    kind: &str,
    value: &str,
) -> Result<i64, ControlError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(fixed_error(ControlErrorCode::Usage));
    }
    if let Some(raw_id) = trimmed.strip_prefix("id:") {
        let id = raw_id
            .parse::<i64>()
            .ok()
            .filter(|id| *id > 0)
            .ok_or_else(|| fixed_error(ControlErrorCode::Usage))?;
        return Ok(id);
    }

    let wanted = trimmed.to_lowercase();
    let mut matches = Vec::new();
    let mut cursor = None;
    loop {
        let page = ctx
            .entities_page(
                call.session_id,
                kind.to_owned(),
                "name".to_owned(),
                cursor,
                Some(trimmed.to_owned()),
                ENTITY_PAGE_MAX,
            )
            .await
            .map_err(to_control_error)?;
        for item in page.items {
            if item.name.to_lowercase() == wanted {
                matches.push(item.entity_id);
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() || matches.len() > 1 {
            break;
        }
    }
    match matches.len() {
        0 => Err(fixed_error(ControlErrorCode::NotFound)),
        1 => Ok(matches.remove(0)),
        _ => {
            let ids = matches.into_iter().map(|id| id.to_string()).collect();
            Err(ambiguous_error("More than one name matches.", ids))
        }
    }
}

fn ambiguous_error(message: &str, ids: Vec<String>) -> ControlError {
    let joined = ids.join(", ");
    let mut error = ControlError::new(
        ControlErrorCode::AmbiguousPath,
        format!("{message} (ids: {joined})."),
        "Specify the item by id:<id>.",
    );
    error.details = ids;
    error
}

use super::common::limit_error;

fn work_state_label(state: WorkState) -> &'static str {
    match state {
        WorkState::Unscraped => "unscraped",
        WorkState::NoCode => "noCode",
        WorkState::Scraped => "scraped",
        WorkState::Nfo => "nfo",
        WorkState::NfoInvalid => "nfoInvalid",
        WorkState::Failed => "failed",
        WorkState::Missing => "missing",
        WorkState::Outside => "outside",
    }
}

fn parse_work_state(value: &str) -> Result<WorkState, ControlError> {
    match value {
        "unscraped" => Ok(WorkState::Unscraped),
        "noCode" | "no_code" => Ok(WorkState::NoCode),
        "scraped" => Ok(WorkState::Scraped),
        "nfo" => Ok(WorkState::Nfo),
        "nfoInvalid" | "nfo_invalid" => Ok(WorkState::NfoInvalid),
        "failed" => Ok(WorkState::Failed),
        "missing" => Ok(WorkState::Missing),
        "outside" => Ok(WorkState::Outside),
        _ => Err(fixed_error(ControlErrorCode::Usage)),
    }
}

fn parse_work_sort(value: Option<&str>) -> Result<WorkSort, ControlError> {
    match value {
        None | Some("added") => Ok(WorkSort::Added),
        Some("date") | Some("releaseDate") => Ok(WorkSort::ReleaseDate),
        Some("code") => Ok(WorkSort::Code),
        Some("title") => Ok(WorkSort::Title),
        Some(_) => Err(fixed_error(ControlErrorCode::Usage)),
    }
}

fn valid_entity_kind(kind: &str) -> bool {
    matches!(
        kind,
        "actor" | "tag" | "director" | "series" | "studio" | "label"
    )
}

fn detail_path(detail: &DriveEntryDetail) -> String {
    let mut path = String::new();
    for ancestor in &detail.location_path {
        path.push('/');
        path.push_str(&ancestor.name);
    }
    path.push('/');
    path.push_str(&detail.entry.name);
    path
}

async fn folder_path(ctx: &dyn LibraryContext, call: &Call<'_>, id: &str) -> Option<String> {
    ctx.get_entry(call.session_id, &EntryId(id.to_owned()))
        .await
        .ok()
        .map(|detail| detail_path(&detail))
}

// reuse-ignore: CLI control handler/adapter for detail_to_work_row; distinct from WorkDetail
fn detail_to_work_row(detail: WorkDetail, path: Option<String>, include_more: bool) -> WorkRow {
    WorkRow {
        id: detail.folder_id,
        path,
        code: detail.manual_code.or(detail.code),
        title: detail.title,
        release_date: detail.release_date,
        state: work_state_label(detail.state).to_owned(),
        actors: detail.actors.into_iter().map(|item| item.name).collect(),
        tags: detail.tags.into_iter().map(|item| item.name).collect(),
        studio: detail.studio.map(|item| item.name),
        series: detail.series.map(|item| item.name),
        more: include_more.then(|| WorkMore {
            original_title: detail.original_title,
            label: detail.label.map(|item| item.name),
            directors: detail.directors.into_iter().map(|item| item.name).collect(),
            rating: detail.rating.map(|value| value.to_string()),
            plot: detail.plot,
            runtime_min: detail.runtime_min,
            source: detail.source,
        }),
    }
}

// reuse-ignore: dispatches the CLI library area onto LibraryContext
pub async fn run(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    match request {
        ControlRequest::LibraryRoots => run_roots(ctx, call, sink).await,
        ControlRequest::LibraryRootAdd { write, folders } => {
            run_root_add(ctx, call, write.dry_run, folders, sink).await
        }
        ControlRequest::LibraryRootRemove {
            write,
            folder,
            confirmed,
        } => run_root_remove(ctx, call, write.dry_run, folder, *confirmed, sink).await,
        ControlRequest::LibraryWorks {
            text,
            actor,
            tag,
            director,
            series,
            studio,
            label,
            state,
            subtitle,
            sort,
            limit,
        } => {
            run_works(
                ctx,
                call,
                WorkQuery {
                    text: text.as_deref(),
                    actor: actor.as_deref(),
                    tag: tag.as_deref(),
                    director: director.as_deref(),
                    series: series.as_deref(),
                    studio: studio.as_deref(),
                    label: label.as_deref(),
                    state: state.as_deref(),
                    subtitle: *subtitle,
                    sort: sort.as_deref(),
                    limit: *limit,
                },
                sink,
            )
            .await
        }
        ControlRequest::LibraryInfo { work } => run_info(ctx, call, work, sink).await,
        ControlRequest::LibraryNames { kind, text, limit } => {
            run_names(ctx, call, kind, text.as_deref(), *limit, sink).await
        }
        ControlRequest::LibraryTag {
            write,
            works,
            add,
            remove,
        } => {
            run_tag(
                ctx,
                call,
                &write.request_id,
                write.dry_run,
                works,
                add,
                remove,
                sink,
            )
            .await
        }
        ControlRequest::LibraryTagRename {
            write,
            tag,
            name,
            confirmed,
        } => run_tag_rename(ctx, call, write.dry_run, tag, name, *confirmed, sink).await,
        ControlRequest::LibraryCode { write, work, code } => {
            run_code(ctx, call, write.dry_run, work, code.as_deref(), sink).await
        }
        ControlRequest::LibrarySync { write } => run_sync(ctx, call, write.dry_run).await,
        _ => (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        ),
    }
}

// reuse-ignore: CLI control handler/adapter for run_roots; distinct from run_star
async fn run_roots(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let roots = match ctx.roots(call.session_id).await {
        Ok(roots) => roots,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let mut rows = Vec::with_capacity(roots.len());
    for root in roots {
        let path = folder_path(ctx, call, &root.root_id).await;
        rows.push(ControlRow::Root(RootRow {
            id: root.root_id,
            path,
            kind: "jav".to_owned(),
        }));
    }
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more: false,
        }),
        emitted,
    )
}

// reuse-ignore: CLI control handler/adapter for run_root_add; distinct from run_star
async fn run_root_add(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    dry_run: bool,
    folders: &[String],
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    if folders.is_empty() {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
            0,
        );
    }
    if folders.len() > LIBRARY_ROOT_BATCH_MAX {
        return (
            ControlOutcome::Error(limit_error(LIBRARY_ROOT_BATCH_MAX)),
            0,
        );
    }
    let mut resolved = Vec::with_capacity(folders.len());
    for folder in folders {
        let id = match ctx.resolve_for_write(call.session_id, folder).await {
            Ok(ResolvedPath::Entry(entry)) if entry.kind == EntryKind::Folder => entry.id.0,
            Ok(ResolvedPath::Entry(_)) | Ok(ResolvedPath::Root) => {
                return (
                    ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
                    0,
                );
            }
            Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
        };
        resolved.push((id, folder.clone()));
    }
    if !dry_run {
        let ids: Vec<String> = resolved.iter().map(|(id, _)| id.clone()).collect();
        if let Err(error) = ctx.import_roots(call.session_id, ids).await {
            return (ControlOutcome::Error(to_control_error(error)), 0);
        }
    }
    let rows = resolved
        .into_iter()
        .map(|(id, path)| {
            ControlRow::Root(RootRow {
                id,
                path: path.starts_with('/').then_some(path),
                kind: "jav".to_owned(),
            })
        })
        .collect();
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Written {
            rows: emitted,
            dry_run,
        }),
        emitted,
    )
}

// reuse-ignore: CLI control handler/adapter for run_root_remove; distinct from run_star
async fn run_root_remove(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    dry_run: bool,
    folder: &str,
    confirmed: bool,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    if let Some(outcome) = super::common::require_confirmed(dry_run, confirmed) {
        return (outcome, 0);
    }
    let root_id = match resolve_root_id(ctx, call, folder).await {
        Ok(id) => id,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    if !dry_run && let Err(error) = ctx.remove_root(call.session_id, &root_id).await {
        return (ControlOutcome::Error(to_control_error(error)), 0);
    }
    let path = folder_path(ctx, call, &root_id).await;
    let emitted = emit_rows_in_chunks(
        vec![ControlRow::Root(RootRow {
            id: root_id,
            path,
            kind: "jav".to_owned(),
        })],
        sink,
    )
    .await;
    (
        ControlOutcome::Data(ControlData::Written {
            rows: emitted,
            dry_run,
        }),
        emitted,
    )
}

async fn resolve_root_id(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    folder: &str,
) -> Result<String, ControlError> {
    if let Some(id) = folder.strip_prefix("id:") {
        if id.is_empty() {
            return Err(fixed_error(ControlErrorCode::Usage));
        }
        return Ok(id.to_owned());
    }
    match ctx.resolve_for_write(call.session_id, folder).await {
        Ok(ResolvedPath::Entry(entry)) if entry.kind == EntryKind::Folder => Ok(entry.id.0),
        Ok(ResolvedPath::Entry(_)) | Ok(ResolvedPath::Root) => {
            Err(fixed_error(ControlErrorCode::Usage))
        }
        Err(error) => Err(resolve_error_to_control(error)),
    }
}

struct WorkQuery<'a> {
    text: Option<&'a str>,
    actor: Option<&'a str>,
    tag: Option<&'a str>,
    director: Option<&'a str>,
    series: Option<&'a str>,
    studio: Option<&'a str>,
    label: Option<&'a str>,
    state: Option<&'a str>,
    subtitle: Option<bool>,
    sort: Option<&'a str>,
    limit: Option<u32>,
}

// reuse-ignore: CLI control handler/adapter for run_works; distinct from run
async fn run_works(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    query: WorkQuery<'_>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let sort = match parse_work_sort(query.sort) {
        Ok(sort) => sort,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let state = match query.state {
        Some(raw) => match parse_work_state(raw) {
            Ok(state) => Some(state),
            Err(error) => return (ControlOutcome::Error(error), 0),
        },
        None => None,
    };
    let actor_ids = match query.actor {
        Some(value) => match resolve_entity_id(ctx, call, "actor", value).await {
            Ok(id) => vec![id],
            Err(error) => return (ControlOutcome::Error(error), 0),
        },
        None => Vec::new(),
    };
    let tag_ids = match query.tag {
        Some(value) => match resolve_entity_id(ctx, call, "tag", value).await {
            Ok(id) => vec![id],
            Err(error) => return (ControlOutcome::Error(error), 0),
        },
        None => Vec::new(),
    };
    let director_ids = match query.director {
        Some(value) => match resolve_entity_id(ctx, call, "director", value).await {
            Ok(id) => vec![id],
            Err(error) => return (ControlOutcome::Error(error), 0),
        },
        None => Vec::new(),
    };
    let series_id = match query.series {
        Some(value) => match resolve_entity_id(ctx, call, "series", value).await {
            Ok(id) => Some(id),
            Err(error) => return (ControlOutcome::Error(error), 0),
        },
        None => None,
    };
    let studio_id = match query.studio {
        Some(value) => match resolve_entity_id(ctx, call, "studio", value).await {
            Ok(id) => Some(id),
            Err(error) => return (ControlOutcome::Error(error), 0),
        },
        None => None,
    };
    let label_id = match query.label {
        Some(value) => match resolve_entity_id(ctx, call, "label", value).await {
            Ok(id) => Some(id),
            Err(error) => return (ControlOutcome::Error(error), 0),
        },
        None => None,
    };

    let filter = FacetFilter {
        query: query
            .text
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned),
        actor_ids,
        tag_ids,
        director_ids,
        series_id,
        studio_id,
        label_id,
        state,
        subtitle: query.subtitle,
    };
    let cap = query.limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let mut rows = Vec::new();
    let mut cursor = None;
    let mut more = false;
    loop {
        let (works, next_cursor, _) = match ctx
            .works_page(
                call.session_id,
                filter.clone(),
                sort,
                cursor,
                WORKS_PAGE_MAX,
            )
            .await
        {
            Ok(page) => page,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        for work in works {
            if rows.len() >= cap {
                more = true;
                break;
            }
            let row = match ctx.work_detail(call.session_id, &work.folder_id).await {
                Ok(detail) => detail_to_work_row(detail, None, false),
                Err(_) => WorkRow {
                    id: work.folder_id,
                    path: None,
                    code: work.manual_code.or(work.code),
                    title: work.title,
                    release_date: work.release_date,
                    state: work_state_label(work.state).to_owned(),
                    actors: Vec::new(),
                    tags: Vec::new(),
                    studio: None,
                    series: None,
                    more: None,
                },
            };
            rows.push(ControlRow::Work(row));
        }
        if more {
            break;
        }
        cursor = next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more,
        }),
        emitted,
    )
}

// reuse-ignore: CLI control handler/adapter for run_info; distinct from run
async fn run_info(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    work: &str,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let folder_id = match find_one_work(ctx, call, work).await {
        Ok(id) => id,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let detail = match ctx.work_detail(call.session_id, &folder_id).await {
        Ok(detail) => detail,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let path = folder_path(ctx, call, &folder_id).await;
    let emitted = emit_rows_in_chunks(
        vec![ControlRow::Work(detail_to_work_row(detail, path, true))],
        sink,
    )
    .await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more: false,
        }),
        emitted,
    )
}

// reuse-ignore: CLI control handler/adapter for run_names; distinct from run
async fn run_names(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    kind: &str,
    text: Option<&str>,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    if !valid_entity_kind(kind) {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
            0,
        );
    }
    let cap = limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let query = text
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let mut rows = Vec::new();
    let mut cursor = None;
    let mut more = false;
    loop {
        let page = match ctx
            .entities_page(
                call.session_id,
                kind.to_owned(),
                "count".to_owned(),
                cursor,
                query.clone(),
                ENTITY_PAGE_MAX,
            )
            .await
        {
            Ok(page) => page,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        for item in page.items {
            if rows.len() >= cap {
                more = true;
                break;
            }
            rows.push(ControlRow::Name(NameRow {
                id: item.entity_id,
                name: item.name,
                count: item.count,
            }));
        }
        if more {
            break;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more,
        }),
        emitted,
    )
}

#[allow(clippy::too_many_arguments)]
// reuse-ignore: CLI control handler/adapter for run_tag; distinct from run_star
async fn run_tag(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    request_id: &str,
    dry_run: bool,
    works: &[String],
    add: &[String],
    remove: &[String],
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    if works.is_empty() || (add.is_empty() && remove.is_empty()) {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
            0,
        );
    }
    if works.len() > LIBRARY_TAG_WORKS_MAX {
        return (ControlOutcome::Error(limit_error(LIBRARY_TAG_WORKS_MAX)), 0);
    }
    if add.len() > CONTROL_WRITE_MAX_ITEMS || remove.len() > CONTROL_WRITE_MAX_ITEMS {
        return (
            ControlOutcome::Error(limit_error(CONTROL_WRITE_MAX_ITEMS)),
            0,
        );
    }
    let folder_ids = match find_works(ctx, call, works).await {
        Ok(ids) => ids,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let mut remove_ids = Vec::with_capacity(remove.len());
    for tag in remove {
        match resolve_entity_id(ctx, call, "tag", tag).await {
            Ok(id) => remove_ids.push(id),
            Err(error) => return (ControlOutcome::Error(error), 0),
        }
    }
    if !dry_run {
        let result = match ctx
            .tags_edit(
                call.session_id,
                request_id,
                folder_ids.clone(),
                add.to_vec(),
                remove_ids,
            )
            .await
        {
            Ok(result) => result,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        ctx.schedule_nfo_writes(call.session_id, result.op_ids);
    }
    let mut rows = Vec::with_capacity(folder_ids.len());
    for folder_id in folder_ids {
        let row = match ctx.work_detail(call.session_id, &folder_id).await {
            Ok(detail) => detail_to_work_row(detail, None, false),
            Err(_) => WorkRow {
                id: folder_id,
                path: None,
                code: None,
                title: None,
                release_date: None,
                state: "unknown".to_owned(),
                actors: Vec::new(),
                tags: Vec::new(),
                studio: None,
                series: None,
                more: None,
            },
        };
        rows.push(ControlRow::Work(row));
    }
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Written {
            rows: emitted,
            dry_run,
        }),
        emitted,
    )
}

// reuse-ignore: CLI control handler/adapter for run_tag_rename; distinct from TagRenameResult
async fn run_tag_rename(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    dry_run: bool,
    tag: &str,
    name: &str,
    confirmed: bool,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
            0,
        );
    }
    let entity_id = match resolve_entity_id(ctx, call, "tag", tag).await {
        Ok(id) => id,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    if dry_run {
        let emitted = emit_rows_in_chunks(
            vec![ControlRow::Name(NameRow {
                id: entity_id,
                name: trimmed_name.to_owned(),
                count: 0,
            })],
            sink,
        )
        .await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }
    match ctx
        .tag_rename(
            call.session_id,
            entity_id,
            trimmed_name.to_owned(),
            confirmed,
        )
        .await
    {
        Ok(TagRenameResult::Renamed {
            affected_works,
            op_ids,
        }) => {
            ctx.schedule_nfo_writes(call.session_id, op_ids);
            let emitted = emit_rows_in_chunks(
                vec![ControlRow::Name(NameRow {
                    id: entity_id,
                    name: trimmed_name.to_owned(),
                    count: affected_works,
                })],
                sink,
            )
            .await;
            (
                ControlOutcome::Data(ControlData::Written {
                    rows: emitted,
                    dry_run: false,
                }),
                emitted,
            )
        }
        Ok(TagRenameResult::Merged {
            target_entity_id,
            target_name,
            affected_works,
            op_ids,
        }) => {
            ctx.schedule_nfo_writes(call.session_id, op_ids);
            let emitted = emit_rows_in_chunks(
                vec![ControlRow::Name(NameRow {
                    id: target_entity_id,
                    name: target_name,
                    count: affected_works,
                })],
                sink,
            )
            .await;
            (
                ControlOutcome::Data(ControlData::Written {
                    rows: emitted,
                    dry_run: false,
                }),
                emitted,
            )
        }
        Ok(TagRenameResult::MergeRequired(required)) => {
            let mut error = fixed_error(ControlErrorCode::ConfirmationRequired);
            error.details = vec![required.target_entity_id.to_string(), required.target_name];
            (ControlOutcome::Error(error), 0)
        }
        Err(error) => (ControlOutcome::Error(to_control_error(error)), 0),
    }
}

// reuse-ignore: CLI control handler/adapter for run_code; distinct from run_star
async fn run_code(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    dry_run: bool,
    work: &str,
    code: Option<&str>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let folder_id = match find_one_work(ctx, call, work).await {
        Ok(id) => id,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    if !dry_run
        && let Err(error) = ctx
            .set_manual_code(call.session_id, &folder_id, code.map(str::to_owned))
            .await
    {
        return (ControlOutcome::Error(to_control_error(error)), 0);
    }
    let detail = match ctx.work_detail(call.session_id, &folder_id).await {
        Ok(detail) => detail,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let emitted = emit_rows_in_chunks(
        vec![ControlRow::Work(detail_to_work_row(detail, None, false))],
        sink,
    )
    .await;
    (
        ControlOutcome::Data(ControlData::Written {
            rows: emitted,
            dry_run,
        }),
        emitted,
    )
}

async fn run_sync(
    ctx: &dyn LibraryContext,
    call: &Call<'_>,
    dry_run: bool,
) -> (ControlOutcome, u64) {
    if !dry_run && let Err(error) = ctx.request_sync(call.session_id).await {
        return (ControlOutcome::Error(to_control_error(error)), 0);
    }
    (
        ControlOutcome::Data(ControlData::Written { rows: 0, dry_run }),
        0,
    )
}

#[cfg(test)]
mod tests;
