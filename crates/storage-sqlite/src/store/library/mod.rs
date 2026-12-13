mod discover;
mod facets;
mod roots;
mod works;

use mypikpak_core::library::LibraryStore;

impl LibraryStore for super::SqliteTransferStore {
    fn roots(
        &self,
        account: &str,
    ) -> Result<Vec<mypikpak_domain::library::LibraryRoot>, mypikpak_domain::error::DomainError>
    {
        roots::roots(self, account)
    }
    fn import_roots(
        &self,
        account: &str,
        root_ids: &[String],
        now_ms: i64,
    ) -> Result<(usize, usize, usize), mypikpak_domain::error::DomainError> {
        roots::import_roots(self, account, root_ids, now_ms)
    }
    fn remove_root(
        &self,
        account: &str,
        root_id: &str,
    ) -> Result<(), mypikpak_domain::error::DomainError> {
        roots::remove_root(self, account, root_id)
    }
    fn roots_contains(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<String>, mypikpak_domain::error::DomainError> {
        roots::roots_contains(self, account, entry_ids)
    }
    fn works_page(
        &self,
        account: &str,
        filter: &mypikpak_domain::library::FacetFilter,
        sort: mypikpak_domain::library::WorkSort,
        after: Option<&str>,
        limit: u32,
    ) -> Result<
        (
            Vec<mypikpak_domain::library::LibraryWork>,
            Option<String>,
            u64,
        ),
        mypikpak_domain::error::DomainError,
    > {
        works::works_page(self, account, filter, sort, after, limit)
    }
    fn facets(
        &self,
        account: &str,
        filter: &mypikpak_domain::library::FacetFilter,
        kind: &str,
        query: Option<&str>,
        limit: u32,
    ) -> Result<Vec<mypikpak_domain::library::FacetValue>, mypikpak_domain::error::DomainError>
    {
        facets::facets(self, account, filter, kind, query, limit)
    }
    fn set_manual_code(
        &self,
        account: &str,
        folder_id: &str,
        code: Option<&str>,
        now_ms: i64,
    ) -> Result<(), mypikpak_domain::error::DomainError> {
        works::set_manual_code(self, account, folder_id, code, now_ms)
    }
    fn sync_now(
        &self,
        account: &str,
    ) -> Result<mypikpak_core::library::SyncStats, mypikpak_domain::error::DomainError> {
        discover::sync_now(self, account)
    }
    fn sync_parents(
        &self,
        account: &str,
        parent_ids: &[String],
    ) -> Result<mypikpak_core::library::SyncStats, mypikpak_domain::error::DomainError> {
        discover::sync_parents(self, account, parent_ids)
    }
}
