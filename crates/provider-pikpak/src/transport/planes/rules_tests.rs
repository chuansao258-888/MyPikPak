use mypikpak_domain::settings::{CustomProxyEndpoint, ProxyConfig, ProxyMode, ProxyProtocol};

fn custom(protocol: ProxyProtocol) -> ProxyConfig {
    ProxyConfig {
        mode: ProxyMode::Custom,
        custom: Some(CustomProxyEndpoint {
            protocol,
            host: "proxy.test".into(),
            port: 8443,
            username: None,
        }),
    }
}

#[test]
fn px_01_proxy_rule_per_mode() {
    assert_eq!(
        ProxyRule::from_config(&ProxyConfig::system(), None),
        ProxyRule::System
    );
    assert_eq!(
        ProxyRule::from_config(
            &ProxyConfig {
                mode: ProxyMode::None,
                custom: None
            },
            None
        ),
        ProxyRule::Direct
    );
    assert_eq!(
        ProxyRule::from_config(&custom(ProxyProtocol::Http), None)
            .proxy_url()
            .as_deref(),
        Some("http://proxy.test:8443")
    );
    assert_eq!(
        ProxyRule::from_config(&custom(ProxyProtocol::Socks5), None)
            .proxy_url()
            .as_deref(),
        Some("socks5h://proxy.test:8443")
    );
}

#[test]
fn px_02_single_client_construction_point() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut stack = vec![manifest.join("src"), manifest.join("../desktop/src")];
    while let Some(path) = stack.pop() {
        for entry in std::fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let builder_call = ["Client", "builder()"].join("::");
                if text.contains(&builder_call) {
                    assert!(
                        path.ends_with("transport/planes/client.rs")
                            || path.ends_with("proxy_probe.rs"),
                        "unexpected reqwest builder: {}",
                        path.display()
                    );
                }
            }
        }
    }
}

#[test]
fn px_08_credentials_with_special_chars() {
    use mypikpak_domain::settings::SecretText as DomainSecret;
    let config = ProxyConfig {
        mode: ProxyMode::Custom,
        custom: Some(CustomProxyEndpoint {
            protocol: ProxyProtocol::Http,
            host: "127.0.0.1".into(),
            port: 8080,
            username: Some("u@:/%#".into()),
        }),
    };
    let password = DomainSecret::new("p@:/%#");
    let rule = ProxyRule::from_config(&config, Some(&password));
    assert_eq!(rule.proxy_url().as_deref(), Some("http://127.0.0.1:8080"));
    assert!(!format!("{rule:?}").contains("p@:/%#"));
}

#[test]
fn px_15_socks_uses_remote_dns() {
    assert_eq!(
        ProxyRule::from_config(&custom(ProxyProtocol::Socks5), None)
            .proxy_url()
            .unwrap()
            .split(':')
            .next(),
        Some("socks5h")
    );
}
use crate::transport::proxy::ProxyRule;
