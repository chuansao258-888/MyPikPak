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
        access,
        error::{DriveContext, IpcError},
    },
    wiring::AppState,
};
use mypikpak_core::collections::CollectionService;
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
    access::require_window(window.label(), &["workspace"])?;
    state.session.committed_account(expected).map_err(error)?;
    state
        .collections
        .clone()
        .ok_or_else(|| error(DomainError::StorageFailed))
}
pub(super) fn now_ms() -> Result<i64, DomainError> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|v| i64::try_from(v.as_millis()).ok())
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
