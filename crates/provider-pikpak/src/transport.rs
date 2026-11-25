use std::{future::Future, pin::Pin};

use serde_json::Value;
use tokio::time::{Duration, sleep};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiHost {
    Drive,
    User,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SecretText(String);

impl SecretText {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretText([REDACTED])")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiRequest {
    pub method: String,
    pub host: ApiHost,
    pub path: String,
    /// Raw (unencoded) id segments appended by `push_segment`; the base `path`
    /// is code-authored and never carries user data.
    pub segments: Vec<String>,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, SecretText)>,
    pub body: Option<Value>,
}

impl ApiRequest {
    pub fn push_segment(&mut self, segment: &str) {
        self.segments.push(segment.to_owned());
    }

    pub fn path_and_query(&self) -> String {
        let mut parts = self
            .path
            .split('/')
            .map(percent_encode_path_segment)
            .collect::<Vec<_>>();
        parts.extend(self.segments.iter().map(|s| percent_encode_path_segment(s)));
        let path = parts.join("/");
        let query = self
            .query
            .iter()
            .map(|(key, value)| format!("{}={}", percent_encode(key), percent_encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        if query.is_empty() {
            path
        } else {
            format!("{path}?{query}")
        }
    }
}

pub fn percent_encode(value: &str) -> String {
    value
        .bytes()
        .flat_map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                vec![byte as char]
            } else {
                format!("%{byte:02X}").chars().collect()
            }
        })
        .collect()
}

fn percent_encode_path_segment(value: &str) -> String {
    value
        .bytes()
        .flat_map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&byte) {
                vec![byte as char]
            } else {
                format!("%{byte:02X}").chars().collect()
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct ApiResponse {
    pub status: u16,
    pub body: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransportError;

pub type TransportFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ApiResponse, TransportError>> + Send + 'a>>;

pub trait ApiTransport: Send + Sync {
    fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a>;
}

pub trait Sleeper: Send + Sync {
    fn sleep<'a>(&'a self, millis: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
}

pub struct TokioSleeper;
impl Sleeper for TokioSleeper {
    fn sleep<'a>(&'a self, millis: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(sleep(Duration::from_millis(millis)))
    }
}
