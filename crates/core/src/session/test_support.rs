//! Shared test double for the session auth and credential ports.

use mypikpak_domain::session::AccountScope;

use super::{AuthLaunchTicket, AuthRemote, CredentialStore, PortResult, StoredCredential};
use mypikpak_domain::session::AttemptId;

/// Test double for [`AuthRemote`] returning a fixed credential on login/refresh.
pub struct StubAuth {
    verified: StoredCredential,
    refresh_uses_scope: bool,
}

impl StubAuth {
    /// Creates a stub remote returning `verified` from login and refresh.
    pub fn new(verified: StoredCredential) -> Self {
        Self {
            verified,
            refresh_uses_scope: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn synthetic() -> Self {
        Self::new(StoredCredential {
            account_scope: "synthetic-account".into(),
            account_label: "Synthetic".into(),
            access_token: "synthetic-access".into(),
            refresh_token: "synthetic-refresh".into(),
        })
    }

    #[cfg(test)]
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

type LoadHook = dyn Fn() -> PortResult<'static, Option<StoredCredential>> + Send + Sync;

/// No-op credential store for tests: reads are empty and writes are discarded.
#[derive(Default)]
pub struct StubCredentialStore {
    on_drop: Option<Box<dyn Fn() + Send + Sync>>,
    on_load: Option<Box<LoadHook>>,
}

impl StubCredentialStore {
    /// Runs `on_drop` when the store is dropped.
    pub fn with_on_drop(mut self, on_drop: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_drop = Some(Box::new(on_drop));
        self
    }

    /// Overrides [`CredentialStore::load`] for tests that hold or script restore.
    pub fn with_load(
        mut self,
        on_load: impl Fn() -> PortResult<'static, Option<StoredCredential>> + Send + Sync + 'static,
    ) -> Self {
        self.on_load = Some(Box::new(on_load));
        self
    }
}

impl Drop for StubCredentialStore {
    fn drop(&mut self) {
        if let Some(on_drop) = &self.on_drop {
            on_drop();
        }
    }
}

impl CredentialStore for StubCredentialStore {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        match &self.on_load {
            Some(on_load) => on_load(),
            None => Box::pin(async { Ok(None) }),
        }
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
