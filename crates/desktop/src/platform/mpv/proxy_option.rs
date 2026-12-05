use mypikpak_domain::settings::{ProxyConfig, ProxyMode, ProxyProtocol, SecretText};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct MpvProxyOption(pub String);

impl std::fmt::Debug for MpvProxyOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MpvProxyOption([REDACTED])")
    }
}

pub fn compute(config: &ProxyConfig, password: Option<&SecretText>) -> MpvProxyOption {
    let Some(endpoint) = config
        .custom
        .as_ref()
        .filter(|_| config.mode == ProxyMode::Custom)
    else {
        return MpvProxyOption::default();
    };
    if endpoint.protocol != ProxyProtocol::Http {
        return MpvProxyOption::default();
    }
    let host = if endpoint.host.contains(':') && !endpoint.host.starts_with('[') {
        format!("[{}]", endpoint.host)
    } else {
        endpoint.host.clone()
    };
    let auth = endpoint
        .username
        .as_ref()
        .map(|user| {
            format!(
                "{}:{}@",
                encode(user),
                password.map_or(String::new(), |v| encode(v.expose()))
            )
        })
        .unwrap_or_default();
    MpvProxyOption(format!("http://{auth}{host}:{}", endpoint.port))
}

fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::settings::{CustomProxyEndpoint, ProxyMode};

    #[test]
    fn px_07_mpv_proxy_option_follows_config() {
        let config = |mode, protocol| ProxyConfig {
            mode,
            custom: Some(CustomProxyEndpoint {
                protocol,
                host: "proxy.local".into(),
                port: 8080,
                username: Some("u".into()),
            }),
        };
        let pass = SecretText::new("p@:/%#");
        assert_eq!(
            compute(&config(ProxyMode::Custom, ProxyProtocol::Http), Some(&pass)).0,
            "http://u:p%40%3A%2F%25%23@proxy.local:8080"
        );
        assert_eq!(
            compute(
                &config(ProxyMode::Custom, ProxyProtocol::Socks5),
                Some(&pass)
            )
            .0,
            ""
        );
        assert_eq!(compute(&ProxyConfig::system(), Some(&pass)).0, "");
    }

    #[test]
    fn px_07_proxy_credentials_redacted_in_diag() {
        let cfg = ProxyConfig {
            mode: ProxyMode::Custom,
            custom: Some(CustomProxyEndpoint {
                protocol: ProxyProtocol::Http,
                host: "proxy.local".into(),
                port: 8080,
                username: Some("u".into()),
            }),
        };
        let option = compute(&cfg, Some(&SecretText::new("secret-value")));
        assert!(!format!("{option:?}").contains("secret-value"));
    }
}
