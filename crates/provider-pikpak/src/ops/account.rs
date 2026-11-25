use mypikpak_core::account::{AccountFuture, AccountRemote, RemoteAccountSummary};
use mypikpak_domain::{account::AccountQuota, error::DomainError, session::AccountScope};
use serde_json::Value;

use crate::{
    ops::client::{Client, request},
    transport::{ApiTransport, Sleeper, TokioSleeper},
    wire::{account_fields, space_quota, transfer_quota, vip_tier},
};

pub struct PikPakAccount<T: ApiTransport, S: Sleeper = TokioSleeper> {
    pub(crate) client: Client<T, S>,
}

impl<T: ApiTransport> PikPakAccount<T, TokioSleeper> {
    pub fn new(transport: T) -> Self {
        Self {
            client: Client::new(transport),
        }
    }
}
impl<T: ApiTransport, S: Sleeper> PikPakAccount<T, S> {
    pub fn with_sleeper(transport: T, sleeper: S) -> Self {
        Self {
            client: Client::with_sleeper(transport, sleeper),
        }
    }

    async fn read(
        &self,
        host: crate::transport::ApiHost,
        path: &str,
        query: Vec<(String, String)>,
    ) -> Result<Value, DomainError> {
        let mut req = request("GET", path, query, None);
        req.host = host;
        Ok(self.client.read(req).await?.body)
    }

    fn capture(
        result: Result<Value, DomainError>,
        failures: &mut usize,
        last_error: &mut DomainError,
    ) -> Result<Option<Value>, DomainError> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(DomainError::AuthExpired) => Err(DomainError::AuthExpired),
            Err(error) => {
                *failures = failures.saturating_add(1);
                *last_error = error;
                Ok(None)
            }
        }
    }

    async fn summary(&self) -> Result<RemoteAccountSummary, DomainError> {
        let mut result = RemoteAccountSummary::default();
        let mut failures = 0usize;
        let mut last_error = DomainError::DriveInvalidResponse;
        if let Some(value) = Self::capture(
            self.read(crate::transport::ApiHost::User, "/v1/user/me", vec![])
                .await,
            &mut failures,
            &mut last_error,
        )? {
            let fields = account_fields(&value);
            result.raw_phone = fields.phone;
            result.raw_email = fields.email;
            result.facebook_label = fields.facebook_label;
        }
        if let Some(value) = Self::capture(
            self.read(crate::transport::ApiHost::Drive, "/drive/v1/about", vec![])
                .await,
            &mut failures,
            &mut last_error,
        )? {
            result.quota = Some(space_quota(&value));
        }
        if let Some(value) = Self::capture(
            self.read(crate::transport::ApiHost::Drive, "/vip/v1/vip/info", vec![])
                .await,
            &mut failures,
            &mut last_error,
        )? {
            result.tier_label = vip_tier(&value);
        }
        if let Some(value) = Self::capture(
            self.read(
                crate::transport::ApiHost::Drive,
                "/vip/v1/quantity/list",
                vec![
                    ("type".into(), "transfer".into()),
                    ("limit".into(), "200".into()),
                ],
            )
            .await,
            &mut failures,
            &mut last_error,
        )? {
            let (used, total) = transfer_quota(&value);
            let quota = result.quota.get_or_insert_with(AccountQuota::default);
            quota.transfer_quota_used_bytes = used;
            quota.transfer_quota_total_bytes = total;
        }
        if failures == 4 {
            Err(last_error)
        } else {
            Ok(result)
        }
    }
}

impl<T: ApiTransport, S: Sleeper> AccountRemote for PikPakAccount<T, S> {
    fn get_summary<'a>(
        &'a self,
        _account: &'a AccountScope,
    ) -> AccountFuture<'a, RemoteAccountSummary> {
        Box::pin(async move { self.summary().await })
    }
}
