use std::sync::{Arc, RwLock};

use mypikpak_core::sync::{read, write};
use mypikpak_domain::http::ClientPolicy;

use crate::transport::{
    proxy::{ProxyBuildError, ProxyRule, proxied},
    tuning::{self, PlanePolicies},
};

#[derive(Clone, Copy)]
pub enum Plane {
    Json,
    Content,
    Oss,
    WebConfig,
}

#[derive(Clone)]
pub struct ClientSet {
    pub json: reqwest::Client,
    pub content: reqwest::Client,
    pub oss: reqwest::Client,
    pub web_config: reqwest::Client,
}

pub struct Planes {
    current: RwLock<Arc<ClientSet>>,
    policies: PlanePolicies,
}

impl Planes {
    /// Builds the four provider planes from domain client policies (BE-R9).
    pub fn from_policies(
        rule: &ProxyRule,
        policies: &PlanePolicies,
    ) -> Result<Arc<Self>, ProxyBuildError> {
        Ok(Arc::new(Self {
            current: RwLock::new(Arc::new(Self::build(rule, policies)?)),
            policies: policies.clone(),
        }))
    }
    pub fn new(rule: &ProxyRule) -> Result<Arc<Self>, ProxyBuildError> {
        Self::from_policies(rule, &tuning::plane_policies())
    }
    pub fn system() -> Arc<Self> {
        Self::from_policies(&ProxyRule::System, &tuning::plane_policies()).unwrap_or_else(|_| {
            Arc::new(Self {
                current: RwLock::new(Arc::new(ClientSet {
                    json: reqwest::Client::new(),
                    content: reqwest::Client::new(),
                    oss: reqwest::Client::new(),
                    web_config: reqwest::Client::new(),
                })),
                policies: tuning::plane_policies(),
            })
        })
    }
    pub fn client(&self, plane: Plane) -> reqwest::Client {
        let set = self.snapshot();
        match plane {
            Plane::Json => set.json.clone(),
            Plane::Content => set.content.clone(),
            Plane::Oss => set.oss.clone(),
            Plane::WebConfig => set.web_config.clone(),
        }
    }
    pub fn snapshot(&self) -> Arc<ClientSet> {
        read(&self.current).clone()
    }
    pub fn rebuild(&self, rule: &ProxyRule) -> Result<(), ProxyBuildError> {
        let next = Arc::new(Self::build(rule, &self.policies)?);
        *write(&self.current) = next;
        Ok(())
    }
    fn build(rule: &ProxyRule, policies: &PlanePolicies) -> Result<ClientSet, ProxyBuildError> {
        Ok(ClientSet {
            json: client_from_policy(rule, &policies.json)?,
            content: client_from_policy(rule, &policies.content)?,
            oss: client_from_policy(rule, &policies.oss)?,
            web_config: client_from_policy(rule, &policies.web_config)?,
        })
    }
    #[cfg(test)]
    pub fn rebuild_with(
        &self,
        build: impl FnOnce() -> Result<ClientSet, ProxyBuildError>,
    ) -> Result<(), ProxyBuildError> {
        let next = Arc::new(build()?);
        *write(&self.current) = next;
        Ok(())
    }
}

/// Builds one provider HTTP client from a domain [`ClientPolicy`] and the
/// proxy rule. The only `reqwest::Client` construction point in the provider
/// (BE-R9); timeouts are configured once on the client.
// reuse-ignore: BE-R9 provider client factory (Planes::from_policies); desktop scrape_client is scrape wiring
pub fn client_from_policy(
    rule: &ProxyRule,
    policy: &ClientPolicy,
) -> Result<reqwest::Client, ProxyBuildError> {
    let builder =
        mypikpak_domain::apply_client_policy!(tuning::apply(reqwest::Client::builder()), policy);
    proxied(builder, rule)?.build().map_err(|_| ProxyBuildError)
}
