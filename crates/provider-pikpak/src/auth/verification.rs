//! LGN-04: phone verification-code sign-in
//! (`POST /v1/auth/verification` → `/verification/verify` → captcha'd signin).

use mypikpak_domain::{
    error::DomainError,
    session::{AttemptId, CredentialRecord},
};
use serde_json::{Value, json};

use super::{
    captcha::{action as captcha_action, looks_like_captcha_error},
    password::map_login_status,
    provider_oauth::{AuthInner, required_str},
};

/// One started phone attempt between `send_phone_code` and `sign_in_phone_code`.
#[derive(Clone)]
pub(super) struct PhoneAttempt {
    pub(super) verification_id: String,
    pub(super) phone: String,
    pub(super) is_user: bool,
}

impl AuthInner {
    /// LGN-04 (official `getVerification`, verified statically in 2.16.1):
    /// `client_id` is appended and the call carries the captcha with the
    /// `phone_number` meta.
    pub(super) async fn send_phone_code(
        &self,
        attempt_id: &AttemptId,
        phone: &str,
    ) -> Result<(), DomainError> {
        let action = captcha_action("POST", "/v1/auth/verification");
        let meta = json!({"phone_number": phone});
        let body = json!({
            "client_id": self.identity.client_id,
            "phone_number": phone,
            "target": "ANY",
            "usage": "SIGN_IN",
            "locale": "en-US",
        });
        let mut resent = false;
        let response = loop {
            let token = self
                .captcha
                .token_for_meta(&action, "", Some(&meta))
                .await?;
            let response = self
                .post_json_captcha("/v1/auth/verification", body.clone(), None, Some(&token))
                .await?;
            if (200..=299).contains(&response.status) {
                break response;
            }
            if !resent && looks_like_captcha_error(&response.body) {
                self.captcha.invalidate_meta(&action, &meta).await;
                resent = true;
                continue;
            }
            return Err(map_login_status(response.status));
        };
        let root = response.body.get("data").unwrap_or(&response.body);
        let verification_id = required_str(root, "verification_id")?;
        let is_user = root
            .get("is_user")
            .and_then(Value::as_bool)
            .ok_or(DomainError::AuthDenied)?;
        self.phone_attempts.lock().await.insert(
            attempt_id.0.clone(),
            PhoneAttempt {
                verification_id,
                phone: phone.into(),
                is_user,
            },
        );
        Ok(())
    }

    /// `is_user=false` fails with `PhoneNotRegistered` before any verify call;
    /// the official client would auto-signup here — ruling R2 forbids it.
    /// Ruling R8: the attempt (and its `verification_id`) survives a failed
    /// verify/signin — the official UI keeps `phoneVerificationResponseData`
    /// and retries with the SAME verification_id; `cancel_login` clears it.
    pub(super) async fn sign_in_phone_code(
        &self,
        attempt_id: &AttemptId,
        code: &str,
    ) -> Result<CredentialRecord, DomainError> {
        let attempt = {
            let mut attempts = self.phone_attempts.lock().await;
            match attempts.get(&attempt_id.0) {
                Some(attempt) if attempt.is_user => attempt.clone(),
                Some(_) => {
                    attempts.remove(&attempt_id.0);
                    return Err(DomainError::PhoneNotRegistered);
                }
                None => return Err(DomainError::Cancelled),
            }
        };
        let response = self
            .post_json(
                "/v1/auth/verification/verify",
                json!({
                    "client_id": self.identity.client_id,
                    "verification_id": attempt.verification_id,
                    "verification_code": code,
                }),
                None,
            )
            .await?;
        if !(200..=299).contains(&response.status) {
            return Err(map_login_status(response.status));
        }
        let root = response.body.get("data").unwrap_or(&response.body);
        let verification_token = required_str(root, "verification_token")?;
        // Official `signInByVerifyCode` ends in the regular captcha'd signin
        // for the phone username (LGN-03 meta shape).
        let record = self
            .post_signin_with_captcha(
                json!({
                    "client_id": self.identity.client_id,
                    "username": attempt.phone,
                    "verification_code": code,
                    "verification_token": verification_token,
                }),
                &attempt.phone,
            )
            .await?;
        // Terminal for this verification: only a success consumes the attempt.
        self.phone_attempts.lock().await.remove(&attempt_id.0);
        Ok(record)
    }
}
