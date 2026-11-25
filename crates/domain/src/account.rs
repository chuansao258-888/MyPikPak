use std::fmt;

use serde::Serialize;
use specta::Type;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountQuota {
    pub space_used_bytes: Option<u64>,
    pub space_total_bytes: Option<u64>,
    pub transfer_quota_used_bytes: Option<u64>,
    pub transfer_quota_total_bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountIntegrations {
    pub webdav: Option<String>,
    pub mcp: Option<String>,
    pub third_party: Option<String>,
    pub access_tokens: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountSecuritySummary {
    pub account_label: String,
    pub tier_label: Option<String>,
    pub password_set: Option<bool>,
    pub phone_masked: Option<String>,
    pub email_masked: Option<String>,
    pub facebook_label: Option<String>,
    pub integrations: AccountIntegrations,
    pub quota: Option<AccountQuota>,
    pub summary_available: bool,
}

impl fmt::Debug for AccountSecuritySummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountSecuritySummary")
            .field("account_label", &self.account_label)
            .field("tier_label", &self.tier_label)
            .field("password_set", &self.password_set)
            .field("phone_masked", &self.phone_masked)
            .field("email_masked", &self.email_masked)
            .field(
                "facebook_label",
                &self.facebook_label.as_ref().map(|_| "[REDACTED]"),
            )
            .field("integrations", &self.integrations)
            .field("quota", &self.quota)
            .field("summary_available", &self.summary_available)
            .finish()
    }
}
