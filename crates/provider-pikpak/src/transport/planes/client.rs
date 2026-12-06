use std::sync::{Arc, RwLock};
use std::time::Duration;

use crate::transport::{
    proxy::{ProxyBuildError, ProxyRule, proxied},
    tuning,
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
}

impl Planes {
    pub fn new(rule: &ProxyRule) -> Result<Arc<Self>, ProxyBuildError> {
        Ok(Arc::new(Self {
            current: RwLock::new(Arc::new(Self::build(rule)?)),
        }))
    }
    pub fn system() -> Arc<Self> {
        Self::new(&ProxyRule::System).expect("system clients build")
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
        self.current
            .read()
            .expect("proxy client lock poisoned")
            .clone()
    }
    pub fn rebuild(&self, rule: &ProxyRule) -> Result<(), ProxyBuildError> {
        let next = Arc::new(Self::build(rule)?);
        *self.current.write().expect("proxy client lock poisoned") = next;
        Ok(())
    }
    fn build(rule: &ProxyRule) -> Result<ClientSet, ProxyBuildError> {
        fn client(
            rule: &ProxyRule,
            timeout: Option<Duration>,
            connect: Option<Duration>,
            read: Option<Duration>,
        ) -> Result<reqwest::Client, ProxyBuildError> {
            let mut b = tuning::apply(reqwest::Client::builder());
            if let Some(v) = timeout {
                b = b.timeout(v);
            }
            if let Some(v) = connect {
                b = b.connect_timeout(v);
            }
            if let Some(v) = read {
                b = b.read_timeout(v);
            }
            proxied(b, rule)?.build().map_err(|_| ProxyBuildError)
        }
        Ok(ClientSet {
            json: client(
                rule,
                Some(Duration::from_secs(20)),
                Some(Duration::from_secs(10)),
                None,
            )?,
            content: client(
                rule,
                None,
                Some(Duration::from_secs(20)),
                Some(Duration::from_secs(60)),
            )?,
            oss: client(
                rule,
                Some(Duration::from_secs(600)),
                Some(Duration::from_secs(15)),
                Some(Duration::from_secs(60)),
            )?,
            web_config: client(
                rule,
                Some(Duration::from_secs(10)),
                Some(Duration::from_secs(5)),
                None,
            )?,
        })
    }
    #[cfg(test)]
    pub fn rebuild_with(
        &self,
        build: impl FnOnce() -> Result<ClientSet, ProxyBuildError>,
    ) -> Result<(), ProxyBuildError> {
        let next = Arc::new(build()?);
        *self.current.write().expect("proxy client lock poisoned") = next;
        Ok(())
    }
}
