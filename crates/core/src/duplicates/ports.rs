use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_domain::{
    duplicates::{DuplicateQuery, DuplicateResult, KeepRule},
    error::DomainError,
};

/// Shared cooperative stop signal for a single duplicate search.
#[derive(Clone, Debug, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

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
        cancel: &CancelFlag,
    ) -> Result<DuplicateResult, DomainError>;
}
