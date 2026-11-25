use std::{future::Future, pin::Pin};

use mypikpak_domain::{
    account::{AccountIntegrations, AccountQuota},
    error::DomainError,
    session::AccountScope,
    settings::SecretText,
};

pub type AccountFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteAccountSummary {
    pub tier_label: Option<String>,
    pub password_set: Option<bool>,
    pub raw_phone: Option<SecretText>,
    pub raw_email: Option<SecretText>,
    pub facebook_label: Option<String>,
    pub integrations: AccountIntegrations,
    pub quota: Option<AccountQuota>,
}

pub trait AccountRemote: Send + Sync {
    fn get_summary<'a>(
        &'a self,
        account: &'a AccountScope,
    ) -> AccountFuture<'a, RemoteAccountSummary>;
}
