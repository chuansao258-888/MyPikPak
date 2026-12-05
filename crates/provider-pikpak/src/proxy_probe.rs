use std::time::Duration;

use mypikpak_core::settings::{ProxyTester, SettingsFuture};
use mypikpak_domain::settings::{ProxyConfig, SecretText};

use crate::transport::{
    proxy::{ProxyRule, proxied},
    tuning,
};

pub struct PikPakProxyTester {
    drive_host: String,
}

fn response_code(status: u16) -> Result<(), String> {
    match status {
        407 => Err("proxy_auth_failed".into()),
        502..=504 => Err("proxy_test_failed".into()),
        _ => Ok(()),
    }
}

fn error_code(error: &reqwest::Error) -> String {
    use std::error::Error;
    let mut messages = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        messages.push(' ');
        messages.push_str(&cause.to_string());
        source = cause.source();
    }
    let messages = messages.to_ascii_lowercase();
    if error.is_timeout() {
        "proxy_timeout".into()
    } else if error.status() == Some(reqwest::StatusCode::PROXY_AUTHENTICATION_REQUIRED)
        || messages.contains("407")
        || messages.contains("proxy authentication")
        || messages.contains("proxy authorization required")
    {
        "proxy_auth_failed".into()
    } else if error
        .status()
        .is_some_and(|s| (502..=504).contains(&s.as_u16()))
        || (502..=504).any(|status| messages.contains(&status.to_string()))
    {
        "proxy_test_failed".into()
    } else if error.is_connect() {
        "proxy_unreachable".into()
    } else {
        "proxy_test_failed".into()
    }
}

impl PikPakProxyTester {
    pub fn new(drive_host: impl Into<String>) -> Self {
        Self {
            drive_host: drive_host.into(),
        }
    }
    async fn probe(
        &self,
        config: &ProxyConfig,
        password: Option<&SecretText>,
    ) -> Result<(), String> {
        let rule = ProxyRule::from_config(config, password);
        let builder = tuning::apply(reqwest::Client::builder())
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(12));
        let client = proxied(builder, &rule)
            .map_err(|_| "proxy_test_failed".to_owned())?
            .build()
            .map_err(|_| "proxy_test_failed".to_owned())?;
        let url = format!("https://{}/", self.drive_host);
        let result = tokio::time::timeout(Duration::from_secs(12), client.head(url).send()).await;
        match result {
            Err(_) => Err("proxy_timeout".into()),
            Ok(Err(error)) => Err(error_code(&error)),
            Ok(Ok(response)) => response_code(response.status().as_u16()),
        }
    }
}

impl ProxyTester for PikPakProxyTester {
    fn test<'a>(
        &'a self,
        config: &'a ProxyConfig,
        password: Option<&'a SecretText>,
    ) -> SettingsFuture<'a, Result<(), String>> {
        Box::pin(async move { Ok(self.probe(config, password).await) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::settings::{CustomProxyEndpoint, ProxyMode, ProxyProtocol};

    fn config(host: String, port: u16) -> ProxyConfig {
        ProxyConfig {
            mode: ProxyMode::Custom,
            custom: Some(CustomProxyEndpoint {
                protocol: ProxyProtocol::Http,
                host,
                port,
                username: None,
            }),
        }
    }

    #[test]
    fn px_04_tester_maps_errors() {
        assert_eq!(response_code(200), Ok(()));
        assert_eq!(response_code(404), Ok(()));
        assert_eq!(response_code(407), Err("proxy_auth_failed".into()));
        assert_eq!(response_code(502), Err("proxy_test_failed".into()));
        assert_eq!(response_code(503), Err("proxy_test_failed".into()));
        assert_eq!(response_code(504), Err("proxy_test_failed".into()));
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = rt.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(14),
                PikPakProxyTester::new("drive.invalid")
                    .probe(&config("127.0.0.1".into(), addr.port()), None),
            )
            .await
            .unwrap()
        });
        assert_eq!(result, Err("proxy_unreachable".into()));

        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let stall_addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_secs(13));
        });
        let stalled = rt.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(14),
                PikPakProxyTester::new("drive.invalid")
                    .probe(&config("127.0.0.1".into(), stall_addr.port()), None),
            )
            .await
            .unwrap()
        });
        assert_eq!(stalled, Err("proxy_timeout".into()));
        server.join().unwrap();
    }

    #[test]
    fn px_04_tester_sends_no_credentials() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut bytes = [0; 2048];
            let n = stream.read(&mut bytes).unwrap_or(0);
            let request = String::from_utf8_lossy(&bytes[..n]).to_ascii_lowercase();
            assert!(request.starts_with("connect drive.invalid:443"));
            assert!(
                !request
                    .lines()
                    .any(|line| line.starts_with("authorization:"))
            );
            stream
                .write_all(
                    b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n",
                )
                .unwrap();
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = rt.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(4),
                PikPakProxyTester::new("drive.invalid")
                    .probe(&config("127.0.0.1".into(), addr.port()), None),
            )
            .await
            .unwrap()
        });
        assert_eq!(result, Err("proxy_auth_failed".into()));
        server.join().unwrap();
    }
}
