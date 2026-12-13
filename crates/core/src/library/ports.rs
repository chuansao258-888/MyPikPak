use mypikpak_domain::{
    error::DomainError,
    library::{FacetFilter, FacetValue, LibraryRoot, LibraryWork, WorkSort},
};

/// Outcome of one LIB-B02 sync pass. `rows_written` counts the storage rows
/// actually changed (F17 proof: a diff-free sync writes 0 rows).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncStats {
    pub discovered: u64,
    pub added: u64,
    pub rows_written: u64,
}

pub trait LibraryStore: Send + Sync {
    fn roots(&self, account: &str) -> Result<Vec<LibraryRoot>, DomainError>;
    fn import_roots(
        &self,
        account: &str,
        root_ids: &[String],
        now_ms: i64,
    ) -> Result<(usize, usize, usize), DomainError>;
    fn remove_root(&self, account: &str, root_id: &str) -> Result<(), DomainError>;
    fn roots_contains(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<String>, DomainError>;
    fn works_page(
        &self,
        account: &str,
        filter: &FacetFilter,
        sort: WorkSort,
        after: Option<&str>,
        limit: u32,
    ) -> Result<(Vec<LibraryWork>, Option<String>, u64), DomainError>;
    fn facets(
        &self,
        account: &str,
        filter: &FacetFilter,
        kind: &str,
        query: Option<&str>,
        limit: u32,
    ) -> Result<Vec<FacetValue>, DomainError>;
    fn set_manual_code(
        &self,
        account: &str,
        folder_id: &str,
        code: Option<&str>,
        now_ms: i64,
    ) -> Result<(), DomainError>;
    fn sync_now(&self, account: &str) -> Result<SyncStats, DomainError>;
    fn sync_parents(
        &self,
        account: &str,
        _parent_ids: &[String],
    ) -> Result<SyncStats, DomainError> {
        self.sync_now(account)
    }
}
