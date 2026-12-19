pub mod items;
pub mod tree;
pub mod works;

pub use items::{
    collection_entry_memberships, collection_list_items, collection_remove_items,
    collection_set_memberships,
};
pub use tree::{
    collection_create, collection_delete, collection_delete_preview, collection_list_tree,
    collection_move, collection_rename, collection_restore,
};
pub use works::{
    collection_set_work_cover, collection_work_cover_image, collection_work_detail,
    collection_work_summaries,
};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, run_blocking, timed_command},
        dto::collections::*,
        error::{DriveContext, IpcError},
    },
    wiring::AppState,
};
use mypikpak_core::{collections::CollectionService, transfers::ports::Clock};
use mypikpak_domain::error::DomainError;
use std::sync::Arc;
use tauri::{Runtime, State, WebviewWindow};

pub(super) fn error(e: DomainError) -> IpcError {
    IpcError::drive(e, DriveContext::Initial, "drive.local_collections")
}
pub(super) fn service<R: Runtime>(
    window: &WebviewWindow<R>,
    state: &State<'_, AppState>,
    expected: &str,
) -> Result<Arc<CollectionService>, IpcError> {
    require_scope(window, WindowScope::Workspace)?;
    state.session.committed_account(expected).map_err(error)?;
    state
        .collections
        .clone()
        .ok_or_else(|| error(DomainError::StorageFailed))
}
pub(super) fn clock_now_ms(clock: &Arc<dyn Clock>) -> Result<i64, DomainError> {
    i64::try_from(clock.unix_ms())
        .ok()
        .ok_or(DomainError::StorageFailed)
}
pub(super) fn work_error(e: DomainError) -> IpcError {
    let e = match e {
        DomainError::SessionChanged => DomainError::StaleSession,
        other => other,
    };
    let mut mapped = IpcError::from(e);
    mapped.message_key = match e {
        DomainError::InvalidInput => "collections.invalid_input",
        DomainError::StorageFailed => "storage.failed",
        _ => mapped.message_key,
    };
    mapped
}
