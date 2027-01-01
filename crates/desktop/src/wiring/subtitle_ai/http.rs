//! Streaming part downloads through the user's proxy.

use crate::{
    limits::{SAI_FETCH_CONNECT_TIMEOUT_MS, SAI_FETCH_HEAD_TIMEOUT},
    platform::subtitle_ai::fetch::{PartBody, PartHttp, PartResponse},
};
use mypikpak_core::playback::PinFuture;
use mypikpak_domain::{
    error::DomainError,
    http::{ClientPolicy, RedirectMode},
};
use mypikpak_provider_pikpak::transport::{
    content_http::{AnonymousBody, AnonymousContent},
    planes::Planes,
    proxy::ProxyRule,
    tuning,
};
use std::sync::Arc;

struct Http(AnonymousContent);
struct Body(AnonymousBody);

impl PartHttp for Http {
    fn get<'a>(
        &'a self,
        address: &'a str,
        from: u64,
    ) -> PinFuture<'a, Result<PartResponse, DomainError>> {
        Box::pin(async move {
            let response = tokio::time::timeout(SAI_FETCH_HEAD_TIMEOUT, self.0.get(address, from))
                .await
                .map_err(|_| DomainError::NetworkFailed)?
                .map_err(|_| DomainError::NetworkFailed)?;
            Ok(PartResponse {
                status: response.status,
                location: response.location,
                content_range: response.content_range,
                body: Box::new(Body(response.body)),
            })
        })
    }
}

impl PartBody for Body {
    fn next(&mut self) -> PinFuture<'_, Result<Option<Vec<u8>>, DomainError>> {
        Box::pin(async move { self.0.next().await.map_err(|_| DomainError::NetworkFailed) })
    }
}

/// Builds an anonymous streaming client using the selected proxy.
// reuse-ignore: configures the content plane for anonymous streaming; llama uses the loopback JSON plane.
pub fn build_part_http(rule: &ProxyRule) -> Result<Arc<dyn PartHttp>, DomainError> {
    Ok(Arc::new(Http(build_client(rule)?)))
}

// reuse-ignore: content streaming needs the user's proxy and no whole-request timeout.
fn build_client(rule: &ProxyRule) -> Result<AnonymousContent, DomainError> {
    let mut policies = tuning::plane_policies();
    policies.content = ClientPolicy {
        connect_timeout_ms: SAI_FETCH_CONNECT_TIMEOUT_MS,
        request_timeout_ms: None,
        read_timeout_ms: None,
        redirect: RedirectMode::None,
        user_agent: None,
    };
    let planes = Planes::from_policies(rule, &policies).map_err(|_| DomainError::NetworkFailed)?;
    Ok(AnonymousContent::new(planes))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sai_r4_the_client_of_the_parts_sends_no_account_data() {
        let client = build_client(&ProxyRule::Direct).unwrap();
        for from in [0, 42] {
            let request = client.request("https://example.com/model", from).unwrap();
            assert_eq!(request.headers().len(), usize::from(from > 0));
            if from > 0 {
                assert_eq!(request.headers().get("range").unwrap(), "bytes=42-");
            }
        }
        assert!(build_part_http(&ProxyRule::Direct).is_ok());
    }
}
