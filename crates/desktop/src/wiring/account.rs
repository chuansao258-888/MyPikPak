use std::sync::Arc;

use mypikpak_core::{
    account::{AccountRemote, AccountService},
    capability::CapabilityService,
    session::SessionService,
};

pub fn build_account_service(
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    remote: Option<Arc<dyn AccountRemote>>,
) -> Arc<AccountService> {
    Arc::new(AccountService::new(capability, session, remote))
}
