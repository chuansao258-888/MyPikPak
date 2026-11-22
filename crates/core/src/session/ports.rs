use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, AttemptId, CredentialRecord},
};
use std::{future::Future, pin::Pin};

pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type PortResult<'a, T> = PortFuture<'a, Result<T, DomainError>>;
pub type VerifiedAccountTokens = CredentialRecord;
pub type StoredCredential = CredentialRecord;

pub struct AuthLaunchTicket {
    pub browser_return: PortFuture<'static, ()>,
}

pub trait AuthRemote: Send + Sync {
    fn begin_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket>;
    fn verify_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
    ) -> PortResult<'a, VerifiedAccountTokens>;
    fn cancel_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, ()>;
    fn refresh_tokens<'a>(
        &'a self,
        scope: &'a AccountScope,
        refresh_token: &'a str,
    ) -> PortResult<'a, VerifiedAccountTokens>;
    fn revoke_tokens<'a>(
        &'a self,
        scope: &'a AccountScope,
        access_token: &'a str,
    ) -> PortResult<'a, ()>;
}

pub trait CredentialStore: Send + Sync {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>>;
    fn save<'a>(&'a self, credential: &'a StoredCredential) -> PortResult<'a, ()>;
    fn clear(&self) -> PortResult<'_, ()>;
    fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>>;
    fn write_revocation<'a>(&'a self, scope: &'a AccountScope) -> PortResult<'a, ()>;
    fn remove_revocation(&self) -> PortResult<'_, ()>;
}
