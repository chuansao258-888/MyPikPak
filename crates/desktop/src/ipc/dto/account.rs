use mypikpak_domain::account::{AccountIntegrations, AccountQuota, AccountSecuritySummary};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AccountSummaryInputDto {
    pub expected_session_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountQuotaDto {
    #[specta(type = Option<Number>)]
    pub space_used_bytes: Option<u64>,
    #[specta(type = Option<Number>)]
    pub space_total_bytes: Option<u64>,
    #[specta(type = Option<Number>)]
    pub transfer_quota_used_bytes: Option<u64>,
    #[specta(type = Option<Number>)]
    pub transfer_quota_total_bytes: Option<u64>,
}

impl From<AccountQuota> for AccountQuotaDto {
    fn from(value: AccountQuota) -> Self {
        Self {
            space_used_bytes: value.space_used_bytes,
            space_total_bytes: value.space_total_bytes,
            transfer_quota_used_bytes: value.transfer_quota_used_bytes,
            transfer_quota_total_bytes: value.transfer_quota_total_bytes,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountIntegrationsDto {
    pub webdav: Option<String>,
    pub mcp: Option<String>,
    pub third_party: Option<String>,
    pub access_tokens: Option<String>,
}

impl From<AccountIntegrations> for AccountIntegrationsDto {
    fn from(value: AccountIntegrations) -> Self {
        Self {
            webdav: value.webdav,
            mcp: value.mcp,
            third_party: value.third_party,
            access_tokens: value.access_tokens,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountSecuritySummaryDto {
    pub account_label: String,
    pub tier_label: Option<String>,
    pub password_set: Option<bool>,
    pub phone_masked: Option<String>,
    pub email_masked: Option<String>,
    pub facebook_label: Option<String>,
    pub integrations: AccountIntegrationsDto,
    pub quota: Option<AccountQuotaDto>,
    pub summary_available: bool,
}

impl From<AccountSecuritySummary> for AccountSecuritySummaryDto {
    fn from(value: AccountSecuritySummary) -> Self {
        Self {
            account_label: value.account_label,
            tier_label: value.tier_label,
            password_set: value.password_set,
            phone_masked: value.phone_masked,
            email_masked: value.email_masked,
            facebook_label: value.facebook_label,
            integrations: value.integrations.into(),
            quota: value.quota.map(Into::into),
            summary_available: value.summary_available,
        }
    }
}
