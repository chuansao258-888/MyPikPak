//! Shared test double for the session auth and credential ports.

use mypikpak_domain::session::{AccountScope, AttemptId};

use super::{
    AuthLaunchTicket, AuthRemote, CredentialStore, PortResult, StoredCredential,
};

pub(crate) struct StubAuth {
    verified: StoredCredential,
    refresh_uses_scope: bool,
}

impl StubAuth {
    pub(crate) fn synthetic() -> Self {
        Self {
            verified: StoredCredential {
                account_scope: "synthetic-account".into(),
                account_label: "Synthetic".into(),
                access_token: "synthetic-access".into(),
                refresh_token: "synthetic-refresh".into(),
            },
            refresh_uses_scope: false,
        }
    }

    pub(crate) fn runner() -> Self {
        Self {
            verified: StoredCredential {
                account_scope: "synthetic-a".into(),
                account_label: "synthetic-a".into(),
                access_token: "access".into(),
                refresh_token: "refresh".into(),
            },
            refresh_uses_scope: true,
        }
    }

    fn refreshed(&self, scope: &AccountScope) -> StoredCredential {
        if self.refresh_uses_scope {
            StoredCredential {
                account_scope: scope.clone(),
                account_label: scope.clone(),
                access_token: self.verified.access_token.clone(),
                refresh_token: self.verified.refresh_token.clone(),
            }
        } else {
            self.verified.clone()
        }
    }
}

impl AuthRemote for StubAuth {
    fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        Box::pin(async {
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async {}),
            })
        })
    }

    fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.verified.clone()) })
    }

    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn refresh_tokens<'a>(
        &'a self,
        scope: &'a AccountScope,
        _: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        let refreshed = self.refreshed(scope);
        Box::pin(async move { Ok(refreshed) })
    }

    fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

impl CredentialStore for StubAuth {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        Box::pin(async { Ok(None) })
    }

    fn save<'a>(&'a self, _: &'a StoredCredential) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn clear(&self) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
        Box::pin(async { Ok(None) })
    }

    fn write_revocation<'a>(&'a self, _: &'a AccountScope) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn remove_revocation(&self) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}
