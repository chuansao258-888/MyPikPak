use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

use mypikpak_core::{
    search::SearchClock,
    session::{AuthLaunchTicket, AuthRemote, CredentialStore, StoredCredential},
};
use mypikpak_domain::session::{AccountScope, AttemptId};

// ---------------------------------------------------------------- session

#[derive(Default)]
pub struct Identity {
    pub account: Mutex<String>,
}

impl Identity {
    fn credentials(&self) -> StoredCredential {
        let account = self.account.lock().unwrap().clone();
        StoredCredential {
            account_scope: account.clone(),
            account_label: account,
            access_token: "fake".into(),
            refresh_token: "fake".into(),
        }
    }
}

impl AuthRemote for Identity {
    fn begin_login<'a>(
        &'a self,
        _: &'a AttemptId,
    ) -> mypikpak_core::session::PortResult<'a, AuthLaunchTicket> {
        Box::pin(async {
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async {}),
            })
        })
    }
    fn verify_login<'a>(
        &'a self,
        _: &'a AttemptId,
    ) -> mypikpak_core::session::PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credentials()) })
    }
    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> mypikpak_core::session::PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn refresh_tokens<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
    ) -> mypikpak_core::session::PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credentials()) })
    }
    fn revoke_tokens<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
    ) -> mypikpak_core::session::PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

impl CredentialStore for Identity {
    fn load(&self) -> mypikpak_core::session::PortResult<'_, Option<StoredCredential>> {
        Box::pin(async { Ok(None) })
    }
    fn save(&self, _: &StoredCredential) -> mypikpak_core::session::PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn clear(&self) -> mypikpak_core::session::PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn read_revocation(&self) -> mypikpak_core::session::PortResult<'_, Option<AccountScope>> {
        Box::pin(async { Ok(None) })
    }
    fn write_revocation<'a>(
        &'a self,
        _: &'a AccountScope,
    ) -> mypikpak_core::session::PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn remove_revocation(&self) -> mypikpak_core::session::PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

// ---------------------------------------------------------------- clock

pub struct TickClock(pub AtomicUsize);

impl SearchClock for TickClock {
    fn now_ms(&self) -> i64 {
        // Strictly increasing fake clock (TEST-01: no wall clock reads).
        (self.0.fetch_add(1, Relaxed) + 1) as i64 * 1_000
    }
}
