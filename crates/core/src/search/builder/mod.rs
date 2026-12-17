mod catchup;
mod pass;
mod run;
mod state;

pub(super) use state::{BuildRun, Building};

pub(super) async fn store_call<T>(
    job: impl FnOnce() -> Result<T, mypikpak_domain::error::DomainError> + Send + 'static,
) -> Result<T, mypikpak_domain::error::DomainError>
where
    T: Send + 'static,
{
    crate::tasks::spawn_blocking(job)
        .await
        .map_err(|_| mypikpak_domain::error::DomainError::StorageFailed)?
}
