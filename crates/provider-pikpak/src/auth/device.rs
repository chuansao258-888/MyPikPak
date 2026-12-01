//! LGN-05: QR (device authorization) login over
//! `POST /v1/auth/device/code` + `POST /v1/auth/token` (device_code grant).
//! The poll cadence lives in core; this file owns the request shapes.

use mypikpak_core::session::{DeviceLoginPoll, DeviceLoginTicket};
use mypikpak_domain::{
    error::DomainError,
    session::{AttemptId, CredentialRecord},
};
use serde_json::{Value, json};

use super::{
    password::map_login_status,
    provider_oauth::AuthInner,
    tokens::{account_label, from_response},
};

/// AUTH-03: the literal is the standard OAuth device grant; confirmed against
/// the official `_checkDeviceAuthorization` (2.16.1, read-only static check).
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

fn required_device_str(root: &Value, key: &str) -> Result<String, DomainError> {
    root.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or(DomainError::LaunchFailed)
}

impl AuthInner {
    pub(super) async fn begin_device_login(
        &self,
        attempt_id: &AttemptId,
    ) -> Result<DeviceLoginTicket, DomainError> {
        let response = self
            .post_json(
                "/v1/auth/device/code",
                json!({"client_id": self.identity.client_id, "scope": "user"}),
                None,
            )
            .await?;
        if !(200..=299).contains(&response.status) {
            return Err(match response.status {
                429 => DomainError::RateLimited,
                500..=599 => DomainError::NetworkFailed,
                _ => DomainError::LaunchFailed,
            });
        }
        let root = response.body.get("data").unwrap_or(&response.body);
        let device_code = required_device_str(root, "device_code")?;
        // R12b (LIVE 2026-12-01 + official `_startDeviceAuthorization`): the QR
        // payload is `verification_uri_complete`; the response has no `url`.
        let url = required_device_str(root, "verification_uri_complete")?;
        let interval_secs = root
            .get("interval")
            .and_then(Value::as_u64)
            .filter(|secs| *secs > 0)
            .unwrap_or(5);
        let expires_in_secs = root
            .get("expires_in")
            .and_then(Value::as_u64)
            .filter(|secs| *secs > 0)
            .ok_or(DomainError::LaunchFailed)?;
        self.device_attempts
            .lock()
            .await
            .insert(attempt_id.0.clone(), device_code);
        Ok(DeviceLoginTicket {
            url,
            interval_secs,
            expires_in_secs,
        })
    }

    /// Non-2xx token answers map the documented error literals: pending and
    /// slow_down keep the attempt alive, expired/denied end it (LGN-05).
    pub(super) async fn poll_device_login(
        &self,
        attempt_id: &AttemptId,
    ) -> Result<DeviceLoginPoll, DomainError> {
        let device_code = self
            .device_attempts
            .lock()
            .await
            .get(&attempt_id.0)
            .cloned()
            .ok_or(DomainError::Cancelled)?;
        let response = self
            .post_json(
                "/v1/auth/token",
                // R12c (LIVE 2026-12-01 + official `grantToken`): without client_id
                // the poll is 400 `invalid_argument` "client id not set".
                json!({
                    "grant_type": DEVICE_GRANT,
                    "device_code": device_code,
                    "client_id": self.identity.client_id,
                }),
                None,
            )
            .await?;
        if (200..=299).contains(&response.status) {
            let tokens = from_response(&response.body, true, self.clock.now_secs())?;
            let label =
                account_label(&*self.http, &self.identity, &self.device_id, &tokens.access).await;
            let record: CredentialRecord = self.record_of(&tokens, label.clone())?;
            self.hub.adopt(tokens, label).await;
            return Ok(DeviceLoginPoll::Authenticated(record));
        }
        match response
            .body
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or_default()
        {
            "authorization_pending"
                if response
                    .body
                    .pointer("/details/0/state")
                    .and_then(Value::as_str)
                    == Some("WAITING_CONSENT") =>
            {
                Ok(DeviceLoginPoll::Scanned)
            }
            "authorization_pending" => Ok(DeviceLoginPoll::Pending),
            "slow_down" => Ok(DeviceLoginPoll::SlowDown),
            "expired_token" => Err(DomainError::AuthExpired),
            "access_denied" => Err(DomainError::AuthDenied),
            _ => Err(map_login_status(response.status)),
        }
    }
}
