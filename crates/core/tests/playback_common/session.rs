use mypikpak_core::session::{
    AuthLaunchTicket, AuthRemote, CredentialStore, PortResult, SessionService, StoredCredential,
};
use mypikpak_domain::session::{AccountScope, AttemptId};
use std::sync::{Arc, Mutex};

/// Scriptable auth + credential surface supporting account switches: set the
/// account, then log in again through the harness.
#[derive(Default)]
pub struct Identity {
    pub account: Mutex<String>,
}

impl Identity {
    pub fn shared(account: &str) -> Arc<Self> {
        Arc::new(Self {
            account: Mutex::new(account.to_owned()),
        })
    }

    pub fn set_account(&self, account: &str) {
        *self.account.lock().unwrap() = account.to_owned();
    }

    fn credential(&self) -> StoredCredential {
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
    fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        Box::pin(async {
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async {}),
            })
        })
    }
    fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credential()) })
    }
    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn refresh_tokens<'a>(
        &'a self,
        _: &'a AccountScope,
        _: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        Box::pin(async { Ok(self.credential()) })
    }
    fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

impl CredentialStore for Identity {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        Box::pin(async { Ok(None) })
    }
    fn save(&self, _: &StoredCredential) -> PortResult<'_, ()> {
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

/// Runs a full fake login and returns the new committed session id.
pub async fn login(session: &Arc<SessionService>) -> String {
    let started = session.start_login().await.expect("start login");
    session.run_login(&started.attempt_id).await;
    session
        .restore_or_get_session()
        .await
        .expect("projection")
        .session
        .expect("authenticated")
        .session_id
}

pub fn session_service(
    instance: &str,
    capabilities: Arc<mypikpak_core::capability::CapabilityService>,
    identity: Arc<Identity>,
) -> Arc<SessionService> {
    Arc::new(SessionService::new(
        instance.to_owned(),
        capabilities,
        Some(identity.clone()),
        identity,
    ))
}
