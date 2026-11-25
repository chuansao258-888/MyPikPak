use std::sync::Arc;

use serde_json::json;

use crate::{
    auth::{
        TokenHub,
        captcha::{CaptchaService, action as captcha_action, looks_like_captcha_error},
        looks_like_unauthenticated,
    },
    http_port::{HttpPort, HttpRequest},
    identity::Identity,
    transport::{ApiHost, ApiRequest, ApiResponse, ApiTransport, SecretText, TransportError},
};

/// The real `ApiTransport`: the single place where account headers
/// (`Authorization`, `x-device-id`, `x-captcha-token`) are attached. Ops keep
/// sending header-free requests, so the existing per-op header assertions stay
/// true below this seam.
pub struct HttpApiTransport {
    http: Arc<dyn HttpPort>,
    drive_base: String,
    user_base: String,
    device_id: String,
    client_id: String,
    client_version: String,
    hub: Arc<TokenHub>,
    captcha: Arc<CaptchaService>,
}

impl std::fmt::Debug for HttpApiTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpApiTransport")
            .field("device_id", &"[redacted]")
            .finish_non_exhaustive()
    }
}

impl HttpApiTransport {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        http: Arc<dyn HttpPort>,
        identity: &Identity,
        device_id: String,
        hub: Arc<TokenHub>,
        captcha: Arc<CaptchaService>,
    ) -> Self {
        Self {
            http,
            drive_base: format!("https://{}", identity.drive_host),
            user_base: format!("https://{}", identity.user_host),
            device_id,
            client_id: identity.client_id.clone(),
            client_version: identity.client_version.clone(),
            hub,
            captcha,
        }
    }

    fn build(
        &self,
        request: &ApiRequest,
        url: String,
        access: &str,
        captcha: Option<&str>,
    ) -> HttpRequest {
        let mut headers = request.headers.clone();
        headers.push((
            "authorization".into(),
            SecretText::new(format!("Bearer {access}")),
        ));
        headers.push(("x-device-id".into(), SecretText::new(&self.device_id)));
        // The LIVE-verified official request wrapper sends these on every API
        // call; the drive gateway answers differently without them.
        headers.push(("x-client-id".into(), SecretText::new(&self.client_id)));
        headers.push((
            "x-client-version".into(),
            SecretText::new(&self.client_version),
        ));
        if let Some(token) = captcha {
            headers.push(("x-captcha-token".into(), SecretText::new(token)));
        }
        HttpRequest {
            method: request.method.clone(),
            url,
            headers,
            body: request.body.clone(),
        }
    }

    async fn send_inner(&self, request: ApiRequest) -> Result<ApiResponse, TransportError> {
        let base = match request.host {
            ApiHost::Drive => &self.drive_base,
            ApiHost::User => &self.user_base,
        };
        let url = format!("{}{}", base, request.path_and_query());
        // No live session: answer like the server would (AUTH-04 `B1` shape) so
        // `wire::map_error` yields `AuthExpired`; never hit the network naked.
        let Ok(access) = self.hub.current_access().await else {
            return Ok(unauthenticated());
        };
        let captcha_needed = request.host == ApiHost::Drive;
        let action = captcha_action(&request.method, &request.path);
        let Ok(token) = self.captcha_token(captcha_needed, &action, &access).await else {
            return Err(TransportError);
        };
        let mut response = self
            .http
            .request(self.build(&request, url.clone(), &access, token.as_deref()))
            .await
            .map_err(|_| TransportError)?;

        if looks_like_unauthenticated(response.status, &response.body) {
            // 401 proved the call never executed; rotating and resending is the
            // safe one-shot recovery (A wave observed expiry mid-run).
            if self.hub.rotate_after(&access).await.is_ok()
                && let Ok(fresh) = self.hub.current_access().await
            {
                let token = self
                    .captcha_token(captcha_needed, &action, &fresh)
                    .await
                    .unwrap_or_default();
                response = self
                    .http
                    .request(self.build(&request, url, &fresh, token.as_deref()))
                    .await
                    .map_err(|_| TransportError)?;
            }
            // Still unauthenticated: pass the 401 through; ops map it to
            // `AuthExpired` and core owns the session decision.
            return Ok(ApiResponse {
                status: response.status,
                body: response.body,
            });
        }

        if captcha_needed
            && looks_like_captcha_error(&response.body)
            && let Ok(fresh) = self.hub.current_access().await
        {
            self.captcha.invalidate(&action).await;
            if let Ok(Some(token)) = self.captcha_token(true, &action, &fresh).await {
                response = self
                    .http
                    .request(self.build(&request, url, &fresh, Some(&token)))
                    .await
                    .map_err(|_| TransportError)?;
            }
        }
        Ok(ApiResponse {
            status: response.status,
            body: response.body,
        })
    }

    async fn captcha_token(
        &self,
        needed: bool,
        action: &str,
        access: &str,
    ) -> Result<Option<String>, TransportError> {
        if !needed {
            return Ok(None);
        }
        self.captcha
            .token_for(action, access)
            .await
            .map(Some)
            .map_err(|_| TransportError)
    }
}

pub fn unauthenticated() -> ApiResponse {
    ApiResponse {
        status: 401,
        body: json!({"error": "unauthenticated", "error_code": 16, "error_description": "Authorize failed"}),
    }
}

impl ApiTransport for HttpApiTransport {
    fn send<'a>(&'a self, request: ApiRequest) -> super::TransportFuture<'a> {
        Box::pin(async move { self.send_inner(request).await })
    }
}
