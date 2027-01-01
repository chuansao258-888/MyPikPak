//! CLI-R18 collections commands. Collections are never deleted here;
//! `collections remove` only removes members and leaves drive files untouched.

use std::{collections::HashMap, sync::Arc};

use mypikpak_core::{
    collections::CollectionService,
    drive::{
        DriveService,
        resolve::{ResolveError, ResolvedPath},
    },
    search::SearchService,
    transfers::ports::Clock,
};
use mypikpak_domain::{
    collections::{CollectionItem, CollectionNode},
    control::{
        CollectionRow, ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest,
        ControlRow,
    },
    error::DomainError,
    limits::{CONTROL_LIST_DEFAULT_ROWS, CONTROL_WRITE_MAX_ITEMS},
};

use super::super::{
    areas::Call,
    errors::{fixed_error, to_control_error},
    read::{BoxFuture, EventSink, emit_rows_in_chunks, entry_to_row, resolve_error_to_control},
};
use crate::wiring::AppState;

/// Narrow services backing the CLI collections commands.
pub trait CollectionsContext: Send + Sync {
    // reuse-ignore: CollectionsContext adapter over CollectionService::list_tree
    fn list_tree(
        &self,
        session_id: &str,
    ) -> BoxFuture<'_, Result<Vec<CollectionNode>, DomainError>>;

    // reuse-ignore: CollectionsContext adapter over CollectionService::list_items
    fn list_items(
        &self,
        session_id: &str,
        collection_id: &str,
        include_descendants: bool,
    ) -> BoxFuture<'_, Result<Vec<CollectionItem>, DomainError>>;

    // reuse-ignore: CollectionsContext adapter over CollectionService::create
    fn create(
        &self,
        session_id: &str,
        parent_id: Option<String>,
        name: String,
    ) -> BoxFuture<'_, Result<CollectionNode, DomainError>>;

    // reuse-ignore: CollectionsContext adapter over CollectionService::rename
    fn rename(
        &self,
        session_id: &str,
        collection_id: &str,
        name: String,
    ) -> BoxFuture<'_, Result<CollectionNode, DomainError>>;

    // reuse-ignore: CollectionsContext adapter over CollectionService::move_collection
    fn move_collection(
        &self,
        session_id: &str,
        collection_id: &str,
        new_parent_id: Option<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>>;

    // reuse-ignore: CollectionsContext adapter over CollectionService::set_memberships
    fn add_members(
        &self,
        session_id: &str,
        collection_id: &str,
        entry_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>>;

    // reuse-ignore: CollectionsContext adapter over CollectionService::remove_items
    fn remove_members(
        &self,
        session_id: &str,
        collection_id: &str,
        entry_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>>;

    // reuse-ignore: CollectionsContext adapter over PathResolver::for_write
    fn resolve_for_write(
        &self,
        session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>>;
}

/// `AppState` adapter for CLI collections commands.
pub struct AppCollections {
    collections: Option<Arc<CollectionService>>,
    drive: Arc<DriveService>,
    search: Arc<SearchService>,
    clock: Arc<dyn Clock>,
}

impl AppCollections {
    // reuse-ignore: clones only the Arcs needed by write::collections
    pub fn from_state(state: &AppState) -> Self {
        Self {
            collections: state.collections.clone(),
            drive: Arc::clone(&state.drive),
            search: Arc::clone(&state.search),
            clock: Arc::clone(&state.clock),
        }
    }

    fn require_collections(&self) -> Result<Arc<CollectionService>, DomainError> {
        self.collections.clone().ok_or(DomainError::StorageFailed)
    }
}

impl CollectionsContext for AppCollections {
    fn list_tree(
        &self,
        session_id: &str,
    ) -> BoxFuture<'_, Result<Vec<CollectionNode>, DomainError>> {
        let svc = match self.require_collections() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || svc.list_tree(&session_id))
                .await
                .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn list_items(
        &self,
        session_id: &str,
        collection_id: &str,
        include_descendants: bool,
    ) -> BoxFuture<'_, Result<Vec<CollectionItem>, DomainError>> {
        let svc = match self.require_collections() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        let collection_id = collection_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                svc.list_items(&session_id, &collection_id, include_descendants)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    // reuse-ignore: CLI control handler/adapter for create; distinct from set_manual_code
    fn create(
        &self,
        session_id: &str,
        parent_id: Option<String>,
        name: String,
    ) -> BoxFuture<'_, Result<CollectionNode, DomainError>> {
        let svc = match self.require_collections() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let clock = Arc::clone(&self.clock);
        let session_id = session_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                let now = i64::try_from(clock.unix_ms()).unwrap_or(0);
                svc.create(&session_id, parent_id.as_deref(), &name, now)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    // reuse-ignore: CLI control handler/adapter for rename; distinct from import_roots
    fn rename(
        &self,
        session_id: &str,
        collection_id: &str,
        name: String,
    ) -> BoxFuture<'_, Result<CollectionNode, DomainError>> {
        let svc = match self.require_collections() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let clock = Arc::clone(&self.clock);
        let session_id = session_id.to_owned();
        let collection_id = collection_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                let now = i64::try_from(clock.unix_ms()).unwrap_or(0);
                svc.rename(&session_id, &collection_id, &name, now)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn move_collection(
        &self,
        session_id: &str,
        collection_id: &str,
        new_parent_id: Option<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        let svc = match self.require_collections() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        let collection_id = collection_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                svc.move_collection(&session_id, &collection_id, new_parent_id.as_deref(), None)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    // reuse-ignore: CLI control handler/adapter for add_members; distinct from import_roots
    fn add_members(
        &self,
        session_id: &str,
        collection_id: &str,
        entry_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        let svc = match self.require_collections() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let clock = Arc::clone(&self.clock);
        let session_id = session_id.to_owned();
        let collection_id = collection_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                let now = i64::try_from(clock.unix_ms()).unwrap_or(0);
                svc.set_memberships(&session_id, &entry_ids, &[collection_id], &[], now)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn remove_members(
        &self,
        session_id: &str,
        collection_id: &str,
        entry_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<(), DomainError>> {
        let svc = match self.require_collections() {
            Ok(svc) => svc,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let session_id = session_id.to_owned();
        let collection_id = collection_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                svc.remove_items(&session_id, &collection_id, &entry_ids)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn resolve_for_write(&self, session: &str, path: &str) -> super::common::ResolveFuture<'_> {
        super::common::resolve_for_write(&self.drive, &self.search, session, path)
    }
}

fn collection_paths(nodes: &[CollectionNode]) -> HashMap<String, String> {
    let by_id: HashMap<&str, &CollectionNode> = nodes
        .iter()
        .map(|node| (node.collection_id.as_str(), node))
        .collect();
    let mut paths = HashMap::with_capacity(nodes.len());
    for node in nodes {
        let mut parts = Vec::new();
        let mut current = Some(node);
        let mut steps = 0usize;
        while let Some(item) = current {
            if steps > nodes.len() {
                break;
            }
            parts.push(item.name.as_str());
            current = item
                .parent_id
                .as_deref()
                .and_then(|parent| by_id.get(parent).copied());
            steps += 1;
        }
        parts.reverse();
        paths.insert(node.collection_id.clone(), parts.join("/"));
    }
    paths
}

// reuse-ignore: CLI control handler/adapter for resolve_collection; distinct from resolve_error_to_control
fn resolve_collection(
    nodes: &[CollectionNode],
    target: &str,
) -> Result<(String, String), ControlError> {
    let trimmed = target.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Err(fixed_error(ControlErrorCode::Usage));
    }
    let paths = collection_paths(nodes);
    if let Some(id) = target.trim().strip_prefix("id:") {
        if id.is_empty() {
            return Err(fixed_error(ControlErrorCode::Usage));
        }
        let path = paths
            .get(id)
            .cloned()
            .ok_or_else(|| fixed_error(ControlErrorCode::NotFound))?;
        return Ok((id.to_owned(), path));
    }

    let wanted = trimmed.to_lowercase();
    let matches: Vec<(String, String)> = nodes
        .iter()
        .filter_map(|node| {
            let path = paths.get(&node.collection_id)?;
            let matched = if trimmed.contains('/') {
                path.to_lowercase() == wanted
            } else {
                node.name.to_lowercase() == wanted
            };
            matched.then(|| (node.collection_id.clone(), path.clone()))
        })
        .collect();
    match matches.len() {
        0 => Err(fixed_error(ControlErrorCode::NotFound)),
        1 => Ok(matches[0].clone()),
        _ => {
            let ids: Vec<String> = matches.into_iter().map(|(id, _)| id).collect();
            let joined = ids.join(", ");
            let mut error = ControlError::new(
                ControlErrorCode::AmbiguousPath,
                format!("More than one collection matches (ids: {joined})."),
                "Specify the collection by id:<id>.",
            );
            error.details = ids;
            Err(error)
        }
    }
}

// reuse-ignore: CLI control handler/adapter for resolve_items; distinct from run_star
async fn resolve_items(
    ctx: &dyn CollectionsContext,
    call: &Call<'_>,
    items: &[String],
) -> Result<Vec<String>, ControlError> {
    if items.is_empty() {
        return Err(fixed_error(ControlErrorCode::Usage));
    }
    if items.len() > CONTROL_WRITE_MAX_ITEMS {
        return Err(ControlError::new(
            ControlErrorCode::Usage,
            format!("At most {CONTROL_WRITE_MAX_ITEMS} items are allowed."),
            "Split the request into smaller batches.",
        ));
    }
    let mut ids = Vec::with_capacity(items.len());
    for item in items {
        let id = match ctx.resolve_for_write(call.session_id, item).await {
            Ok(ResolvedPath::Entry(entry)) => entry.id.0,
            Ok(ResolvedPath::Root) => return Err(fixed_error(ControlErrorCode::Usage)),
            Err(error) => return Err(resolve_error_to_control(error)),
        };
        ids.push(id);
    }
    Ok(ids)
}

// reuse-ignore: dispatches the CLI collections area onto CollectionsContext
pub async fn run(
    ctx: &dyn CollectionsContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    match request {
        ControlRequest::CollectionsList => run_list(ctx, call, sink).await,
        ControlRequest::CollectionItems {
            collection,
            below,
            limit,
        } => run_items(ctx, call, collection, *below, *limit, sink).await,
        ControlRequest::CollectionCreate {
            write,
            name,
            parent,
        } => run_create(ctx, call, write.dry_run, name, parent.as_deref(), sink).await,
        ControlRequest::CollectionRename {
            write,
            collection,
            name,
        } => run_rename(ctx, call, write.dry_run, collection, name, sink).await,
        ControlRequest::CollectionMove {
            write,
            collection,
            parent,
        } => {
            run_move(
                ctx,
                call,
                write.dry_run,
                collection,
                parent.as_deref(),
                sink,
            )
            .await
        }
        ControlRequest::CollectionAdd {
            write,
            collection,
            items,
        } => run_add(ctx, call, write.dry_run, collection, items, sink).await,
        ControlRequest::CollectionRemove {
            write,
            collection,
            items,
        } => run_remove(ctx, call, write.dry_run, collection, items, sink).await,
        _ => (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        ),
    }
}

// reuse-ignore: CLI control handler/adapter for run_list; distinct from run
async fn run_list(
    ctx: &dyn CollectionsContext,
    call: &Call<'_>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let nodes = match ctx.list_tree(call.session_id).await {
        Ok(nodes) => nodes,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let paths = collection_paths(&nodes);
    let rows = nodes
        .into_iter()
        .map(|node| {
            let path = paths
                .get(&node.collection_id)
                .cloned()
                .unwrap_or_else(|| node.name.clone());
            ControlRow::Collection(CollectionRow {
                id: node.collection_id,
                path,
                items: node.item_count,
            })
        })
        .collect();
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more: false,
        }),
        emitted,
    )
}

// reuse-ignore: CLI control handler/adapter for run_items; distinct from run
async fn run_items(
    ctx: &dyn CollectionsContext,
    call: &Call<'_>,
    collection: &str,
    below: bool,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let nodes = match ctx.list_tree(call.session_id).await {
        Ok(nodes) => nodes,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let (collection_id, _) = match resolve_collection(&nodes, collection) {
        Ok(resolved) => resolved,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let mut items = match ctx.list_items(call.session_id, &collection_id, below).await {
        Ok(items) => items,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let cap = limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let more = items.len() > cap;
    items.truncate(cap);
    let rows = items
        .into_iter()
        .filter_map(|item| {
            item.entry
                .as_ref()
                .map(|entry| ControlRow::Entry(entry_to_row(entry, None)))
        })
        .collect();
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more,
        }),
        emitted,
    )
}

// reuse-ignore: CLI control handler/adapter for run_create; distinct from run_star
async fn run_create(
    ctx: &dyn CollectionsContext,
    call: &Call<'_>,
    dry_run: bool,
    name: &str,
    parent: Option<&str>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
            0,
        );
    }
    let parent_resolved = if let Some(parent) = parent {
        let nodes = match ctx.list_tree(call.session_id).await {
            Ok(nodes) => nodes,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        match resolve_collection(&nodes, parent) {
            Ok(resolved) => Some(resolved),
            Err(error) => return (ControlOutcome::Error(error), 0),
        }
    } else {
        None
    };
    let (id, path, items) = if dry_run {
        let path = match parent_resolved {
            Some((_, parent_path)) => format!("{parent_path}/{trimmed}"),
            None => trimmed.to_owned(),
        };
        (String::new(), path, 0)
    } else {
        let parent_id = parent_resolved.as_ref().map(|(id, _)| id.clone());
        let node = match ctx
            .create(call.session_id, parent_id, trimmed.to_owned())
            .await
        {
            Ok(node) => node,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        let path = match parent_resolved {
            Some((_, parent_path)) => format!("{parent_path}/{}", node.name),
            None => node.name,
        };
        (node.collection_id, path, node.item_count)
    };
    let emitted = emit_rows_in_chunks(
        vec![ControlRow::Collection(CollectionRow { id, path, items })],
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

// reuse-ignore: CLI control handler/adapter for run_rename; distinct from run_star
async fn run_rename(
    ctx: &dyn CollectionsContext,
    call: &Call<'_>,
    dry_run: bool,
    collection: &str,
    name: &str,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
            0,
        );
    }
    let nodes = match ctx.list_tree(call.session_id).await {
        Ok(nodes) => nodes,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let (collection_id, old_path) = match resolve_collection(&nodes, collection) {
        Ok(resolved) => resolved,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let new_path = match old_path.rsplit_once('/') {
        Some((parent, _)) => format!("{parent}/{trimmed}"),
        None => trimmed.to_owned(),
    };
    let items = if dry_run {
        0
    } else {
        match ctx
            .rename(call.session_id, &collection_id, trimmed.to_owned())
            .await
        {
            Ok(node) => node.item_count,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        }
    };
    let emitted = emit_rows_in_chunks(
        vec![ControlRow::Collection(CollectionRow {
            id: collection_id,
            path: new_path,
            items,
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

// reuse-ignore: CLI control handler/adapter for run_move; distinct from run_star
async fn run_move(
    ctx: &dyn CollectionsContext,
    call: &Call<'_>,
    dry_run: bool,
    collection: &str,
    parent: Option<&str>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let nodes = match ctx.list_tree(call.session_id).await {
        Ok(nodes) => nodes,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let (collection_id, old_path) = match resolve_collection(&nodes, collection) {
        Ok(resolved) => resolved,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let name = old_path
        .rsplit_once('/')
        .map(|(_, leaf)| leaf)
        .unwrap_or(&old_path);
    let parent_resolved = if let Some(parent) = parent {
        match resolve_collection(&nodes, parent) {
            Ok(resolved) => Some(resolved),
            Err(error) => return (ControlOutcome::Error(error), 0),
        }
    } else {
        None
    };
    if !dry_run {
        let parent_id = parent_resolved.as_ref().map(|(id, _)| id.clone());
        if let Err(error) = ctx
            .move_collection(call.session_id, &collection_id, parent_id)
            .await
        {
            return (ControlOutcome::Error(to_control_error(error)), 0);
        }
    }
    let path = match parent_resolved {
        Some((_, parent_path)) => format!("{parent_path}/{name}"),
        None => name.to_owned(),
    };
    let emitted = emit_rows_in_chunks(
        vec![ControlRow::Collection(CollectionRow {
            id: collection_id,
            path,
            items: 0,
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

// reuse-ignore: CLI control handler/adapter for run_add; distinct from run_star
async fn run_add(
    ctx: &dyn CollectionsContext,
    call: &Call<'_>,
    dry_run: bool,
    collection: &str,
    items: &[String],
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let nodes = match ctx.list_tree(call.session_id).await {
        Ok(nodes) => nodes,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let (collection_id, path) = match resolve_collection(&nodes, collection) {
        Ok(resolved) => resolved,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let entry_ids = match resolve_items(ctx, call, items).await {
        Ok(ids) => ids,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let count = entry_ids.len() as u64;
    if !dry_run
        && let Err(error) = ctx
            .add_members(call.session_id, &collection_id, entry_ids)
            .await
    {
        return (ControlOutcome::Error(to_control_error(error)), 0);
    }
    let emitted = emit_rows_in_chunks(
        vec![ControlRow::Collection(CollectionRow {
            id: collection_id,
            path,
            items: count,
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

// reuse-ignore: CLI control handler/adapter for run_remove; distinct from run_star
async fn run_remove(
    ctx: &dyn CollectionsContext,
    call: &Call<'_>,
    dry_run: bool,
    collection: &str,
    items: &[String],
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let nodes = match ctx.list_tree(call.session_id).await {
        Ok(nodes) => nodes,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    let (collection_id, path) = match resolve_collection(&nodes, collection) {
        Ok(resolved) => resolved,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let entry_ids = match resolve_items(ctx, call, items).await {
        Ok(ids) => ids,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let count = entry_ids.len() as u64;
    if !dry_run
        && let Err(error) = ctx
            .remove_members(call.session_id, &collection_id, entry_ids)
            .await
    {
        return (ControlOutcome::Error(to_control_error(error)), 0);
    }
    let emitted = emit_rows_in_chunks(
        vec![ControlRow::Collection(CollectionRow {
            id: collection_id,
            path,
            items: count,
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

#[cfg(test)]
mod tests;
