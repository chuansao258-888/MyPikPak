use std::sync::Arc;

use super::{
    oauth::{
        LoginBrowserEvent, LoginBrowserRequest, authorization_target,
        authorization_url_with_client_id, parse_callback, redirect_for, state, state_payload,
    },
    service::{Attempt, PikPakAuth},
};
use crate::auth::tokens::account_label;
use crate::transport::classify;
use mypikpak_core::session::{
    AuthLaunchTicket, AuthRemote, DeviceLoginPoll, DeviceLoginTicket, PortFuture, PortResult,
};
use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, AttemptId, CredentialRecord, OAuthProvider},
};

impl AuthRemote for PikPakAuth {
    fn begin_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        self.begin_provider_login(attempt_id, OAuthProvider::Google)
    }

    fn begin_provider_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
        provider: OAuthProvider,
    ) -> PortResult<'a, AuthLaunchTicket> {
        let inner = Arc::clone(&self.inner);
        let id = attempt_id.0.clone();
        Box::pin(async move {
            let client_id = if provider == OAuthProvider::Apple {
                inner.apple_web_client_id().await?
            } else {
                inner.identity.client_id.clone()
            };
            let redirect = redirect_for(&inner.identity, provider)?;
            let alt_redirect = match provider {
                OAuthProvider::Google => inner.identity.login_web_origin.clone(),
                OAuthProvider::Facebook | OAuthProvider::Apple => {
                    Some(inner.identity.redirect_uri.clone())
                }
            };
            let state = state()?;
            let payload = state_payload(&state, &redirect);
            let full_url = authorization_url_with_client_id(
                &inner.identity,
                provider.provider_id(),
                &payload,
                &redirect,
                &client_id,
            );
            let path = full_url
                .split_once("://")
                .and_then(|(_, rest)| rest.split_once('/'))
                .map(|(_, path_query)| format!("/{path_query}"))
                .ok_or(DomainError::LaunchFailed)?;
            let response = inner.get_json(&path).await?;
            classify::require_success(
                response.status,
                &response.body,
                classify::ErrorPolicy::LaunchFailed,
            )?;
            let authorization_url = authorization_target(&response.body)
                .ok_or(DomainError::LaunchFailed)?
                .to_string();
            let mut attempts = inner.attempts.lock().await;
            if attempts.len() >= 4 {
                attempts.clear();
            }
            attempts.insert(
                id.clone(),
                Attempt {
                    expected_state: payload,
                    provider,
                    redirect: redirect.clone(),
                    alt_redirect: alt_redirect.clone(),
                    callback: None,
                },
            );
            drop(attempts);
            let browser_return: PortFuture<'static, ()> = {
                let t = Arc::clone(&inner);
                let request = LoginBrowserRequest {
                    attempt_id: id.clone(),
                    authorization_url,
                    redirect_uri: redirect,
                    alt_redirect_uri: alt_redirect,
                    provider,
                };
                Box::pin(async move {
                    let event = t.browser.open(request);
                    let outcome = match event.await {
                        LoginBrowserEvent::Callback(url) => Ok(url),
                        LoginBrowserEvent::Cancelled => Err(DomainError::AuthDenied),
                    };
                    if let Some(attempt) = t.attempts.lock().await.get_mut(&id) {
                        attempt.callback = Some(outcome);
                    }
                })
            };
            Ok(AuthLaunchTicket { browser_return })
        })
    }

    fn verify_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, CredentialRecord> {
        let inner = Arc::clone(&self.inner);
        let id = attempt_id.0.clone();
        Box::pin(async move {
            let Some(attempt) = inner.attempts.lock().await.remove(&id) else {
                return Err(DomainError::Cancelled);
            };
            let url = attempt.callback.ok_or(DomainError::AuthDenied)??;
            let mut redirects = vec![attempt.redirect.as_str()];
            if let Some(alt) = &attempt.alt_redirect {
                redirects.push(alt);
            }
            let callback = redirects
                .iter()
                .find_map(|redirect| parse_callback(&url, redirect, &attempt.expected_state).ok())
                .ok_or(DomainError::AuthDenied)?;
            let now = inner.clock.now_secs();
            let tokens = inner
                .exchange_tokens(&callback, attempt.provider, &attempt.redirect, now)
                .await?;
            let label = account_label(
                &*inner.http,
                &inner.identity,
                &inner.device_id,
                &tokens.access,
            )
            .await;
            let record = inner.record_of(&tokens, label.clone())?;
            inner.hub.adopt(tokens, label).await;
            Ok(record)
        })
    }

    fn cancel_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, ()> {
        let inner = Arc::clone(&self.inner);
        let id = attempt_id.0.clone();
        Box::pin(async move {
            inner.attempts.lock().await.remove(&id);
            inner.phone_attempts.lock().await.remove(&id);
            inner.device_attempts.lock().await.remove(&id);
            let _ = inner.browser.close(&id).await;
            Ok(())
        })
    }

    fn sign_in_password<'a>(
        &'a self,
        username: &'a str,
        password: &'a str,
    ) -> PortResult<'a, CredentialRecord> {
        Box::pin(self.inner.sign_in_password(username, password))
    }

    fn send_phone_code<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
        phone: &'a str,
    ) -> PortResult<'a, ()> {
        Box::pin(self.inner.send_phone_code(attempt_id, phone))
    }

    fn sign_in_phone_code<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
        code: &'a str,
    ) -> PortResult<'a, CredentialRecord> {
        Box::pin(self.inner.sign_in_phone_code(attempt_id, code))
    }

    fn begin_device_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
    ) -> PortResult<'a, DeviceLoginTicket> {
        Box::pin(self.inner.begin_device_login(attempt_id))
    }

    fn poll_device_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
    ) -> PortResult<'a, DeviceLoginPoll> {
        Box::pin(self.inner.poll_device_login(attempt_id))
    }

    fn refresh_tokens<'a>(
        &'a self,
        scope: &'a AccountScope,
        refresh_token: &'a str,
    ) -> PortResult<'a, CredentialRecord> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.hub.refresh_for_port(scope, refresh_token).await })
    }

    fn revoke_tokens<'a>(
        &'a self,
        _scope: &'a AccountScope,
        access_token: &'a str,
    ) -> PortResult<'a, ()> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.revoke_access(access_token).await })
    }
}
