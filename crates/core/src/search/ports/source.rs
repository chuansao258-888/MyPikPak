use super::types::*;
use mypikpak_domain::{drive::EntryId, error::DomainError, session::AccountScope};

pub trait SearchIndexSource: Send + Sync {
    fn list_children<'a>(
        &'a self,
        scope: &'a AccountScope,
        parent: Option<&'a EntryId>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage>;

    /// Full-drive paginated enumeration (`parent_id=*`, page size 500, API-I1).
    /// Builder tries this first and falls back to `list_children` only when
    /// this returns `DomainError::UnsupportedCapability`.
    fn list_all<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    /// Incremental change feed since `sync_time` (`modified_time > sync_time`,
    /// DRV-03 / API-I12). Defaults to unsupported.
    fn list_changes_since<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _sync_time: &'a str,
        _page_token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    /// Whether the source distinguishes shared/uploaded facts; when false the
    /// matching chips are not offered (M7-D01).
    fn supports_shared(&self) -> bool {
        false
    }

    fn supports_uploaded(&self) -> bool {
        false
    }
}
