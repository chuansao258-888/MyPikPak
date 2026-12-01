//! LGN-03: email/phone + password sign-in over `POST /v1/auth/signin`.

use mypikpak_domain::{error::DomainError, session::CredentialRecord};
use serde_json::{Value, json};

use super::{
    captcha::{action as captcha_action, looks_like_captcha_error},
    provider_oauth::AuthInner,
    tokens::{account_label, from_response},
};

/// LGN-03 (official `signIn`, verified statically in 2.16.1): the username
/// shape picks the captcha meta key — country-code prefix → `phone_number`,
/// an `@` → `email`, anything else → `username`.
pub(super) fn captcha_meta_for_username(username: &str) -> Value {
    if username.starts_with('+') {
        json!({"phone_number": username})
    } else if username.contains('@') {
        json!({"email": username})
    } else {
        json!({"username": username})
    }
}

/// LGN-03 displayable classification: rejected credentials → `AuthDenied`,
/// rate limit → `RateLimited`, server-side/transport → `NetworkFailed`.
/// "Captcha required" is not a terminal class here: CAP-01 resolves it through
/// the challenge window (`CaptchaCancelled` when the user quits it).
pub(super) fn map_login_status(status: u16) -> DomainError {
    if status == 429 {
        DomainError::RateLimited
    } else if (500..=599).contains(&status) {
        DomainError::NetworkFailed
    } else {
        DomainError::AuthDenied
    }
}

impl AuthInner {
    pub(super) async fn sign_in_password(
        &self,
        username: &str,
        password: &str,
    ) -> Result<CredentialRecord, DomainError> {
        self.post_signin_with_captcha(
            json!({
                "client_id": self.identity.client_id,
                "username": username,
                "password": password,
            }),
            username,
        )
        .await
    }

    /// `POST /v1/auth/signin` with the solved captcha token (LGN-03 + CAP-01).
    /// A captcha-class rejection invalidates the cached token and resends
    /// once (official `renewCaptchaTimes`), never more.
    pub(super) async fn post_signin_with_captcha(
        &self,
        body: Value,
        username: &str,
    ) -> Result<CredentialRecord, DomainError> {
        let action = captcha_action("POST", "/v1/auth/signin");
        let meta = captcha_meta_for_username(username);
        let mut resent = false;
        let response = loop {
            let token = self
                .captcha
                .token_for_meta(&action, "", Some(&meta))
                .await?;
            let response = self
                .post_json_captcha("/v1/auth/signin", body.clone(), None, Some(&token))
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
        let tokens = from_response(&response.body, true, self.clock.now_secs())?;
        let label =
            account_label(&*self.http, &self.identity, &self.device_id, &tokens.access).await;
        let record = self.record_of(&tokens, label.clone())?;
        self.hub.adopt(tokens, label).await;
        Ok(record)
    }
}
