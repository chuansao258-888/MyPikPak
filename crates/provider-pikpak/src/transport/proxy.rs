use mypikpak_domain::settings::{ProxyConfig, ProxyMode, ProxyProtocol, SecretText};

#[derive(Clone, PartialEq, Eq)]
pub enum ProxyRule {
    System,
    Direct,
    Custom {
        scheme: &'static str,
        host: String,
        port: u16,
        username: Option<String>,
        password: Option<SecretText>,
    },
}

impl std::fmt::Debug for ProxyRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::System => f.write_str("System"),
            Self::Direct => f.write_str("Direct"),
            Self::Custom {
                scheme,
                host,
                port,
                username,
                ..
            } => f
                .debug_struct("Custom")
                .field("scheme", scheme)
                .field("host", host)
                .field("port", port)
                .field("username", username)
                .field("password", &"[REDACTED]")
                .finish(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyBuildError;

impl ProxyRule {
    pub fn from_config(config: &ProxyConfig, password: Option<&SecretText>) -> Self {
        match config.mode {
            ProxyMode::System => Self::System,
            ProxyMode::None => Self::Direct,
            ProxyMode::Custom => match &config.custom {
                Some(endpoint) => Self::Custom {
                    scheme: match endpoint.protocol {
                        ProxyProtocol::Http => "http",
                        ProxyProtocol::Https => "https",
                        ProxyProtocol::Socks5 => "socks5h",
                    },
                    host: endpoint.host.clone(),
                    port: endpoint.port,
                    username: endpoint.username.clone(),
                    password: password.cloned(),
                },
                None => Self::Direct,
            },
        }
    }

    pub fn proxy_url(&self) -> Option<String> {
        match self {
            Self::Custom {
                scheme, host, port, ..
            } => Some(format!("{scheme}://{host}:{port}")),
            _ => None,
        }
    }
}

pub fn proxied(
    builder: reqwest::ClientBuilder,
    rule: &ProxyRule,
) -> Result<reqwest::ClientBuilder, ProxyBuildError> {
    match rule {
        ProxyRule::System => Ok(builder),
        ProxyRule::Direct => Ok(builder.no_proxy()),
        ProxyRule::Custom {
            scheme,
            host,
            port,
            username,
            password,
        } => {
            let url = format!("{scheme}://{host}:{port}");
            let mut proxy = reqwest::Proxy::all(&url).map_err(|_| ProxyBuildError)?;
            if let Some(username) = username {
                proxy =
                    proxy.basic_auth(username, password.as_ref().map_or("", SecretText::expose));
            }
            Ok(builder.proxy(proxy))
        }
    }
}
