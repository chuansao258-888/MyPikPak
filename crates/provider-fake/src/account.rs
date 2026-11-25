use std::{collections::HashMap, sync::Mutex};

use mypikpak_core::account::{AccountFuture, AccountRemote, RemoteAccountSummary};
use mypikpak_domain::{
    account::{AccountIntegrations, AccountQuota},
    error::DomainError,
    session::AccountScope,
    settings::SecretText,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FakeAccountScenario {
    AllValues,
    PartlyMissing,
    Unavailable,
}

#[derive(Default)]
pub struct FakeAccountRemote {
    summaries: Mutex<HashMap<AccountScope, Result<RemoteAccountSummary, DomainError>>>,
}

impl FakeAccountRemote {
    pub fn set_summary(&self, account: &str, summary: RemoteAccountSummary) {
        self.summaries
            .lock()
            .unwrap()
            .insert(account.to_owned(), Ok(summary));
    }

    pub fn set_error(&self, account: &str, error: DomainError) {
        self.summaries
            .lock()
            .unwrap()
            .insert(account.to_owned(), Err(error));
    }

    pub fn set_scenario(&self, account: &str, scenario: FakeAccountScenario) {
        match scenario {
            FakeAccountScenario::AllValues => {
                self.set_summary(account, Self::all_values_summary());
            }
            FakeAccountScenario::PartlyMissing => {
                self.set_summary(account, Self::partly_missing_summary());
            }
            FakeAccountScenario::Unavailable => {
                self.set_error(account, DomainError::UnsupportedCapability);
            }
        }
    }

    pub fn all_values_summary() -> RemoteAccountSummary {
        RemoteAccountSummary {
            tier_label: Some("Premium".to_owned()),
            password_set: Some(true),
            raw_phone: Some(SecretText::new("+8613800138042")),
            raw_email: Some(SecretText::new("synthetic@example.com")),
            facebook_label: Some("Synthetic FB".to_owned()),
            integrations: AccountIntegrations {
                webdav: Some("只读".to_owned()),
                mcp: Some("未连接".to_owned()),
                third_party: Some("已授权 1 个".to_owned()),
                access_tokens: Some("2 个有效".to_owned()),
            },
            quota: Some(AccountQuota {
                space_used_bytes: Some(1_024 * 1_024 * 100),
                space_total_bytes: Some(10 * 1_024 * 1_024 * 1_024),
                transfer_quota_used_bytes: Some(512 * 1_024 * 1_024),
                transfer_quota_total_bytes: Some(2 * 1_024 * 1_024 * 1_024),
            }),
        }
    }

    pub fn partly_missing_summary() -> RemoteAccountSummary {
        RemoteAccountSummary {
            tier_label: Some("Free".to_owned()),
            password_set: None,
            raw_phone: None,
            raw_email: Some(SecretText::new("a@example.com")),
            facebook_label: None,
            integrations: AccountIntegrations {
                webdav: Some("只读".to_owned()),
                mcp: None,
                third_party: None,
                access_tokens: None,
            },
            quota: Some(AccountQuota {
                space_used_bytes: Some(1_024),
                space_total_bytes: None,
                transfer_quota_used_bytes: None,
                transfer_quota_total_bytes: None,
            }),
        }
    }
}

impl AccountRemote for FakeAccountRemote {
    fn get_summary<'a>(
        &'a self,
        account: &'a AccountScope,
    ) -> AccountFuture<'a, RemoteAccountSummary> {
        Box::pin(async move {
            self.summaries
                .lock()
                .unwrap()
                .get(account)
                .cloned()
                .unwrap_or_else(|| Ok(Self::all_values_summary()))
        })
    }
}
