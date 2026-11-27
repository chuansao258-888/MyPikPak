use super::ProbeTransport;
use crate::{
    auth::{captcha, tokens},
    model::{Error, Identity, Result, Tokens},
};
use mypikpak_provider_pikpak::http_port::ReqwestHttpPort;
use reqwest::{Client, StatusCode};
use serde_json::Value;

pub(super) struct LiveTransport {
    pub(super) client: Client,
    pub(super) identity: Identity,
    pub(super) device: String,
    pub(super) http: ReqwestHttpPort,
}

impl ProbeTransport for LiveTransport {
    async fn send(
        &self,
        method: &str,
        url: &str,
        body: Option<&Value>,
        access_token: &str,
        captcha_token: &str,
    ) -> Result<(StatusCode, String, Value)> {
        let mut request = match method {
            "POST" => self.client.post(url),
            "PATCH" => self.client.patch(url),
            "DELETE" => self.client.delete(url),
            _ => self.client.get(url),
        };
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .bearer_auth(access_token)
            .header("x-device-id", &self.device)
            .header("x-client-id", &self.identity.client_id)
            .header("x-client-version", &self.identity.client_version)
            .header("x-captcha-token", captcha_token)
            .send()
            .await
            .map_err(|_| Error("network request failed".into()))?;
        let status = response.status();
        let raw = response
            .text()
            .await
            .map_err(|_| Error("response read failed".into()))?;
        let value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Ok((status, raw, value))
    }

    async fn init_captcha(
        &self,
        access_token: &str,
        action: &str,
        previous_token: &str,
    ) -> Result<(String, u64)> {
        captcha::init(
            &self.client,
            &self.identity,
            &self.device,
            access_token,
            action,
            previous_token,
        )
        .await
    }

    async fn refresh_tokens(&self, previous: Tokens) -> Result<Tokens> {
        tokens::refresh_and_save(&self.http, &self.identity, &self.device, &previous).await
    }

    async fn send_range(&self, url: &str, range: &str) -> Result<(StatusCode, bool, usize)> {
        let response = self
            .client
            .get(url)
            .header("Range", range)
            .send()
            .await
            .map_err(|_| Error("range request failed".into()))?;
        let status = response.status();
        let has_content_range = response.headers().contains_key("content-range");
        let bytes = response
            .bytes()
            .await
            .map_err(|_| Error("range body read failed".into()))?;
        Ok((status, has_content_range, bytes.len()))
    }
}
