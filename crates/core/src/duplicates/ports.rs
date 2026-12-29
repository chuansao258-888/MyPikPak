use mypikpak_domain::{
    duplicates::{DuplicateQuery, DuplicateResult, KeepRule},
    error::DomainError,
};

/// Read-side storage contract for duplicate group discovery.
pub trait DuplicateRulesStore: Send + Sync {
    fn keep_rules(&self, account: &str) -> Result<Vec<KeepRule>, DomainError>;
    fn set_keep_rules(&self, account: &str, rules: &[KeepRule]) -> Result<(), DomainError>;
}

pub trait DuplicatesStore: DuplicateRulesStore {
    fn duplicates(
        &self,
        account: &str,
        query: &DuplicateQuery,
    ) -> Result<DuplicateResult, DomainError>;
}
