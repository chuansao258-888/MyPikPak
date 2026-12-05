use mypikpak_domain::{
    duplicates::{DuplicateQuery, DuplicateResult},
    error::DomainError,
};

/// Read-side storage contract for duplicate group discovery.
pub trait DuplicatesStore: Send + Sync {
    fn duplicates(
        &self,
        account: &str,
        query: &DuplicateQuery,
    ) -> Result<DuplicateResult, DomainError>;
}
