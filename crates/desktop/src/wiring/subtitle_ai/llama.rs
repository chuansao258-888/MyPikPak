//! Wires `LlamaEngine` to `provider-pikpak`'s loopback HTTP client factory
//! (no proxy, no redirects; BE-R9, SAI-R8).
#![cfg(windows)]

use crate::{
    limits::{
        SAI_LLAMA_CONNECT_TIMEOUT_MS, SAI_LLAMA_HEALTH_RETRY, SAI_LLAMA_REQUEST_TIMEOUT_MS,
        SAI_LLAMA_START_TIMEOUT,
    },
    platform::subtitle_ai::{
        llama::{
            LlamaEngine,
            chat::{ApiKey, ChatFuture, HealthFuture, LlamaHttp},
            server::ProcessStarter,
        },
        store::EnginePaths,
    },
};
use mypikpak_domain::{
    error::DomainError,
    http::{ClientPolicy, RedirectMode},
};
use mypikpak_provider_pikpak::{
    SecretText,
    http_port::{HttpPort, HttpRequest, ReqwestHttpPort},
    transport::{planes::Planes, proxy::ProxyRule, tuning},
};
use serde_json::Value;
use std::sync::Arc;

struct ReqwestLlamaHttp {
    http: Arc<dyn HttpPort>,
}

impl LlamaHttp for ReqwestLlamaHttp {
    fn health<'a>(&'a self, port: u16) -> HealthFuture<'a> {
        Box::pin(async move {
            let request = HttpRequest {
                method: "GET".to_owned(),
                url: format!("http://127.0.0.1:{port}/health"),
                headers: Vec::new(),
                body: None,
            };
            let response = self
                .http
                .request(request)
                .await
                .map_err(|_| DomainError::NetworkFailed)?;
            Ok(response.status)
        })
    }

    fn chat<'a>(&'a self, port: u16, key: &'a ApiKey, body: Value) -> ChatFuture<'a> {
        Box::pin(async move {
            let request = HttpRequest {
                method: "POST".to_owned(),
                url: format!("http://127.0.0.1:{port}/v1/chat/completions"),
                headers: vec![
                    (
                        "Authorization".to_owned(),
                        SecretText::new(format!("Bearer {}", key.expose())),
                    ),
                    (
                        "Content-Type".to_owned(),
                        SecretText::new("application/json"),
                    ),
                ],
                body: Some(body),
            };
            let response = self
                .http
                .request(request)
                .await
                .map_err(|_| DomainError::NetworkFailed)?;
            Ok((response.status, response.body))
        })
    }
}

/// Builds the loopback HTTP client through `Planes::from_policies` with
/// `ProxyRule::Direct` and `RedirectMode::None` (BE-R9, SAI-R8).
// reuse-ignore: configures the shared ClientPolicy type with loopback-only timeouts and no redirects for Planes::from_policies.
pub fn build_http_port() -> Result<Arc<dyn LlamaHttp>, DomainError> {
    let mut policies = tuning::plane_policies();
    policies.json = ClientPolicy {
        connect_timeout_ms: SAI_LLAMA_CONNECT_TIMEOUT_MS,
        request_timeout_ms: Some(SAI_LLAMA_REQUEST_TIMEOUT_MS),
        read_timeout_ms: None,
        redirect: RedirectMode::None,
        user_agent: None,
    };
    let planes = Planes::from_policies(&ProxyRule::Direct, &policies)
        .map_err(|_| DomainError::NetworkFailed)?;
    Ok(Arc::new(ReqwestLlamaHttp {
        http: Arc::new(ReqwestHttpPort::with_planes(planes)),
    }))
}

/// Constructs a `LlamaEngine` backed by `engine_process` and the loopback HTTP client.
// reuse-ignore: wiring facade that supplies ProcessStarter, build_http_port, and limits to LlamaEngine::with_deps.
pub fn new_engine(paths: Arc<dyn EnginePaths>) -> Result<LlamaEngine, DomainError> {
    Ok(LlamaEngine::with_deps(
        paths,
        Arc::new(ProcessStarter),
        build_http_port()?,
        SAI_LLAMA_START_TIMEOUT,
        SAI_LLAMA_HEALTH_RETRY,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{Shutdown, TcpListener},
    };

    #[tokio::test]
    async fn sai_r8_reqwest_llama_http_sends_direct_to_loopback() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut auth = None;
                let mut content_length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 {
                        break;
                    }
                    let trimmed = line.trim_end_matches(['\r', '\n']);
                    if trimmed.is_empty() {
                        break;
                    }
                    if let Some((name, value)) = trimmed.split_once(':') {
                        let lower = name.trim().to_ascii_lowercase();
                        if lower == "authorization" {
                            auth = Some(value.trim().to_owned());
                        } else if lower == "content-length" {
                            content_length = value.trim().parse().unwrap_or(0);
                        }
                    }
                }
                let mut buf = vec![0u8; content_length];
                if content_length > 0 {
                    reader.read_exact(&mut buf).unwrap();
                }
                seen.push((first.trim().to_owned(), auth));
                let body = if first.starts_with("GET /health ") {
                    r#"{"status":"ok"}"#.to_owned()
                } else {
                    r#"{"choices":[{"message":{"content":"[1] ok"}}]}"#.to_owned()
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(body.as_bytes()).unwrap();
                let _ = stream.shutdown(Shutdown::Write);
            }
            seen
        });

        let http = build_http_port().unwrap();
        assert_eq!(http.health(port).await.unwrap(), 200);
        let key = ApiKey::new("test-key");
        let (status, body) = http
            .chat(port, &key, serde_json::json!({"messages": []}))
            .await
            .unwrap();
        assert_eq!(status, 200);
        assert_eq!(body["choices"][0]["message"]["content"], "[1] ok");

        let seen = handle.join().unwrap();
        assert_eq!(seen[0].0, "GET /health HTTP/1.1");
        assert_eq!(seen[1].0, "POST /v1/chat/completions HTTP/1.1");
        assert_eq!(seen[1].1.as_deref(), Some("Bearer test-key"));
    }
}
