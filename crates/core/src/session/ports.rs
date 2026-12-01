use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, AttemptId, CredentialRecord, OAuthProvider},
};
use std::{future::Future, pin::Pin};

pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type PortResult<'a, T> = PortFuture<'a, Result<T, DomainError>>;
pub type VerifiedAccountTokens = CredentialRecord;
pub type StoredCredential = CredentialRecord;

pub struct AuthLaunchTicket {
    pub browser_return: PortFuture<'static, ()>,
}

pub struct DeviceLoginTicket {
    pub url: String,
    pub interval_secs: u64,
    pub expires_in_secs: u64,
}

pub enum DeviceLoginPoll {
    Pending,
    Scanned,
    SlowDown,
    Authenticated(VerifiedAccountTokens),
}

pub trait AuthRemote: Send + Sync {
    fn begin_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket>;
    fn begin_provider_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
        _provider: OAuthProvider,
    ) -> PortResult<'a, AuthLaunchTicket> {
        self.begin_login(attempt_id)
    }
    fn verify_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
    ) -> PortResult<'a, VerifiedAccountTokens>;
    fn cancel_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, ()>;
    fn sign_in_password<'a>(
        &'a self,
        _username: &'a str,
        _password: &'a str,
    ) -> PortResult<'a, VerifiedAccountTokens> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn send_phone_code<'a>(
        &'a self,
        _attempt_id: &'a AttemptId,
        _phone: &'a str,
    ) -> PortResult<'a, ()> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn sign_in_phone_code<'a>(
        &'a self,
        _attempt_id: &'a AttemptId,
        _code: &'a str,
    ) -> PortResult<'a, VerifiedAccountTokens> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn begin_device_login<'a>(
        &'a self,
        _attempt_id: &'a AttemptId,
    ) -> PortResult<'a, DeviceLoginTicket> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn poll_device_login<'a>(
        &'a self,
        _attempt_id: &'a AttemptId,
    ) -> PortResult<'a, DeviceLoginPoll> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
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
