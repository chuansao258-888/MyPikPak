pub mod entities;
pub mod organize;
pub mod photos;
pub mod roots;
pub mod scrape;
pub mod sites;
pub mod works;
use crate::{
    ipc::{
        command::{WindowScope, require_scope},
        error::IpcError,
    },
    wiring::AppState,
};
pub use entities::{
    library_entities_page, library_tag_delete, library_tag_rename, library_tags_edit,
    library_work_detail, library_work_details,
};
use mypikpak_core::library::LibraryService;
use mypikpak_domain::{error::DomainError, session::AccountScope};
pub use roots::{
    library_root_remove, library_roots_contains, library_roots_import, library_roots_list,
    library_roots_merge_count,
};
use std::sync::Arc;
use tauri::{Runtime, State, WebviewWindow};
pub use works::{library_facets, library_set_manual_code, library_sync_now, library_works_page};
fn service<R: Runtime>(
    window: &WebviewWindow<R>,
    state: &State<'_, AppState>,
    expected: &str,
) -> Result<Arc<LibraryService>, IpcError> {
    service_of_account(window, state, expected).map(|(service, _)| service)
}

/// The same, with the account of the session, for commands that register a picture or ask PikPak.
fn service_of_account<R: Runtime>(
    window: &WebviewWindow<R>,
    state: &State<'_, AppState>,
    expected: &str,
) -> Result<(Arc<LibraryService>, AccountScope), IpcError> {
    require_scope(window, WindowScope::Workspace)?;
    let account = state
        .session
        .committed_account(expected)
        .map_err(IpcError::from)?;
    let service = state
        .library
        .clone()
        .ok_or_else(|| IpcError::from(DomainError::StorageFailed))?;
    Ok((service, account))
}
