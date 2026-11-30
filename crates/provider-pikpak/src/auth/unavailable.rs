use mypikpak_core::session::{AuthLaunchTicket, AuthRemote, PortResult, VerifiedAccountTokens};
use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, AttemptId},
};

/// Authentication adapter used when the official desktop client identity is absent.
pub struct IdentityUnavailableAuth;

impl AuthRemote for IdentityUnavailableAuth {
    fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        Box::pin(async { Err(DomainError::IdentityUnavailable) })
    }
    fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, VerifiedAccountTokens> {
        Box::pin(async { Err(DomainError::IdentityUnavailable) })
    }
    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
        Box::pin(async { Err(DomainError::IdentityUnavailable) })
    }
    fn refresh_tokens<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
    ) -> PortResult<'a, VerifiedAccountTokens> {
        Box::pin(async { Err(DomainError::IdentityUnavailable) })
    }
    fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Err(DomainError::IdentityUnavailable) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn idn06_missing_identity_login_reports_identity_unavailable() {
        assert!(matches!(
            IdentityUnavailableAuth
                .begin_login(&AttemptId("fixture".into()))
                .await,
            Err(DomainError::IdentityUnavailable)
        ));
    }
}
