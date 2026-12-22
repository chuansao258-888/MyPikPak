//! QR-W1: the one blocking-pool entry for a synchronous store call made from
//! async code. Every store write reached from an async worker goes through
//! here (or `spawn_blocking`); the surface-bound wrappers in `transfers` and
//! `cloud` delegate to it. `search::builder` keeps its own copy: the full
//! rebuild stays untouched (user 2026-12-22 「全量重建不用动」).

use mypikpak_domain::error::DomainError;

// reuse-ignore: the one shared blocking-pool store entry; transfers::store_call and cloud::ledger_call are thin bound wrappers that delegate here
pub async fn store_call<T>(
    job: impl FnOnce() -> Result<T, DomainError> + Send + 'static,
) -> Result<T, DomainError>
where
    T: Send + 'static,
{
    crate::tasks::spawn_blocking(job)
        .await
        .map_err(|_| DomainError::StorageFailed)?
}
