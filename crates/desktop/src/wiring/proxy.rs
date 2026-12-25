use mypikpak_core::sync::write;
use std::sync::Arc;

use mypikpak_core::settings::{ProxyConsumer, ProxyTester, SettingsFuture};
use mypikpak_domain::{
    error::DomainError,
    settings::{ProxyConfig, SecretText},
};
use mypikpak_provider_pikpak::{
    proxy_probe::PikPakProxyTester,
    transport::{
        planes::Planes,
        proxy::{ProxyRule, proxied},
    },
};
use mypikpak_scrape::http::ReqwestScrapeHttp;

pub(crate) struct BootPreferences {
    pub render_flags: (bool, bool),
    pub proxy: ProxyConfig,
}

pub(crate) fn read_boot_preferences(path: Option<&std::path::Path>) -> BootPreferences {
    let stored = path
        .map(mypikpak_storage_sqlite::read_boot_preferences)
        .unwrap_or_default();
    BootPreferences {
        render_flags: stored.render_flags,
        proxy: boot_proxy_config(stored.proxy),
    }
}

pub(crate) fn boot_proxy_config(config: Option<ProxyConfig>) -> ProxyConfig {
    config
        .filter(|config| mypikpak_core::settings::registry::validate_proxy_config(config).is_ok())
        .unwrap_or_else(ProxyConfig::system)
}

pub(super) fn scrape_client(rule: &ProxyRule) -> Result<Arc<ReqwestScrapeHttp>, DomainError> {
    // ReqwestScrapeHttp::new applies domain::http::ClientPolicy through
    // scrape::http::client_from_policy (BE-R9).
    let builder = Default::default();
    let builder = proxied(builder, rule).map_err(|_| DomainError::NetworkFailed)?;
    ReqwestScrapeHttp::new(builder).map(Arc::new)
}

struct PikPakProxyConsumer {
    planes: Arc<Planes>,
    scrape: Arc<ReqwestScrapeHttp>,
    mpv: Arc<std::sync::RwLock<crate::platform::mpv::proxy_option::MpvProxyOption>>,
}

impl ProxyConsumer for PikPakProxyConsumer {
    fn apply<'a>(
        &'a self,
        config: &'a ProxyConfig,
        password: Option<&'a SecretText>,
    ) -> SettingsFuture<'a, ()> {
        let rule = ProxyRule::from_config(config, password);
        let mpv_option = crate::platform::mpv::proxy_option::compute(config, password);
        let planes = self.planes.clone();
        let mpv = self.mpv.clone();
        let scrape = self.scrape.clone();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || {
                // Build before publishing. Planes::rebuild leaves its snapshot intact
                // on failure. Only infallible swaps remain after it succeeds.
                let builder = Default::default();
                let next = ReqwestScrapeHttp::build(
                    proxied(builder, &rule).map_err(|_| DomainError::NetworkFailed)?,
                )?;
                let mut option = write(&mpv);
                scrape.rebuild_with(next, || {
                    planes
                        .rebuild(&rule)
                        .map_err(|_| DomainError::NetworkFailed)
                })?;
                *option = mpv_option;
                Ok::<_, DomainError>(())
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }
}

pub fn adapters(
    planes: Arc<Planes>,
    scrape: Arc<ReqwestScrapeHttp>,
    drive_host: String,
    mpv: Arc<std::sync::RwLock<crate::platform::mpv::proxy_option::MpvProxyOption>>,
) -> (Arc<dyn ProxyTester>, Arc<dyn ProxyConsumer>) {
    (
        Arc::new(PikPakProxyTester::new(drive_host)),
        Arc::new(PikPakProxyConsumer {
            planes,
            scrape,
            mpv,
        }),
    )
}

pub fn install(
    settings: &mut super::settings::SettingsAssembly,
    planes: Arc<Planes>,
    scrape: Arc<ReqwestScrapeHttp>,
    drive_host: String,
    mpv: Arc<std::sync::RwLock<crate::platform::mpv::proxy_option::MpvProxyOption>>,
) {
    let (tester, consumer) = adapters(planes, scrape, drive_host, mpv);
    settings.proxy_tester = Some(tester);
    settings.proxy_consumer = Some(consumer);
}

#[cfg(test)]
mod tests {
    use super::{boot_proxy_config, read_boot_preferences};
    use crate::bootstrap::build_webview2_arguments_with_proxy;
    use mypikpak_core::settings::{PreferenceStore, StoredPreferenceValue};
    use mypikpak_domain::settings::{
        CustomProxyEndpoint, PreferenceKey, PreferenceScope, ProxyConfig, ProxyMode, ProxyProtocol,
    };
    use mypikpak_provider_pikpak::transport::{planes::Planes, proxy::ProxyRule};
    use mypikpak_storage_sqlite::SqliteTransferStore;
    use std::time::Duration;

    fn config(port: u16) -> ProxyConfig {
        ProxyConfig {
            mode: ProxyMode::Custom,
            custom: Some(CustomProxyEndpoint {
                protocol: ProxyProtocol::Http,
                host: "127.0.0.1".into(),
                port,
                username: None,
            }),
        }
    }

    async fn check_proxy(http: &super::ReqwestScrapeHttp, listener: &tokio::net::TcpListener) {
        use mypikpak_core::library::ports::{HttpRequest, ScrapeHttp, Site};
        use tokio::io::AsyncReadExt;
        let request = http.send(HttpRequest {
            site: Site::Dmm,
            url: "https://api.video.dmm.co.jp/graphql".into(),
            json: None,
            no_redirect: true,
            retry: true,
            max_bytes: None,
        });
        let accept = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            const EXPECTED: &[u8] = b"CONNECT api.video.dmm.co.jp:443";
            let mut data = [0; EXPECTED.len()];
            stream.read_exact(&mut data).await.unwrap();
            assert_eq!(&data, EXPECTED);
        };
        tokio::time::timeout(Duration::from_secs(4), async {
            let _ = tokio::join!(request, accept);
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn lib_b13_uses_proxy_rule() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let rule = ProxyRule::from_config(&config(listener.local_addr().unwrap().port()), None);
        let http = super::scrape_client(&rule).unwrap();
        check_proxy(&http, &listener).await;
    }

    #[tokio::test]
    async fn lib_b13_proxy_apply_rebuilds_both_or_neither() {
        use std::sync::Arc;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let planes = Planes::new(&ProxyRule::Direct).unwrap();
        let http = super::scrape_client(&ProxyRule::Direct).unwrap();
        let (_, consumer) = super::adapters(
            planes.clone(),
            http.clone(),
            String::new(),
            Default::default(),
        );
        let before = planes.snapshot();
        let mut proxy = config(listener.local_addr().unwrap().port());
        consumer.apply(&proxy, None).await.unwrap();
        let after = planes.snapshot();
        assert!(!Arc::ptr_eq(&before, &after));
        check_proxy(&http, &listener).await;
        let replacement = super::ReqwestScrapeHttp::build(Default::default()).unwrap();
        assert!(
            http.rebuild_with(replacement, || Err(super::DomainError::NetworkFailed))
                .is_err()
        );
        check_proxy(&http, &listener).await;
        proxy.custom.as_mut().unwrap().host = "[".into();
        assert!(consumer.apply(&proxy, None).await.is_err());
        assert!(Arc::ptr_eq(&after, &planes.snapshot()));
        check_proxy(&http, &listener).await;
    }

    #[test]
    fn px_05_invalid_saved_config_boots_as_system() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid-proxy.sqlite3");
        let store = SqliteTransferStore::open(&path).unwrap();
        let invalid = ProxyConfig {
            mode: ProxyMode::Custom,
            custom: Some(CustomProxyEndpoint {
                protocol: ProxyProtocol::Https,
                host: "proxy.invalid".into(),
                port: 8443,
                username: None,
            }),
        };
        store
            .put(
                &PreferenceScope::Device,
                PreferenceKey::NetworkProxy,
                &StoredPreferenceValue::Proxy(invalid.clone()),
                1,
                1,
            )
            .unwrap();
        drop(store);

        let boot = read_boot_preferences(Some(&path));
        let config = boot.proxy;
        let rule = ProxyRule::from_config(&config, None);
        assert_eq!(rule, ProxyRule::System);
        let _planes = Planes::new(&rule).unwrap();
        assert_eq!(
            build_webview2_arguments_with_proxy(None, true, false, &config),
            None
        );
        assert_eq!(boot_proxy_config(Some(invalid)), ProxyConfig::system());
    }

    #[test]
    fn px_05_planes_built_from_boot_config_route_through_local_proxy() {
        use std::io::{BufRead, BufReader, Read, Write};

        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            let (mut stream, _) = loop {
                match listener.accept() {
                    Ok(pair) => break pair,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("proxy request did not arrive: {error}"),
                }
            };
            // Accepted sockets may inherit the listener's nonblocking mode
            // on Windows. Wait for a complete request line within the timeout.
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut line = String::new();
            BufReader::new(&stream)
                .take(1024)
                .read_line(&mut line)
                .unwrap();
            assert!(line.contains("http://drive.invalid/"));
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
        });

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("boot-proxy.sqlite3");
        let store = SqliteTransferStore::open(&path).unwrap();
        let config = ProxyConfig {
            mode: ProxyMode::Custom,
            custom: Some(CustomProxyEndpoint {
                protocol: ProxyProtocol::Http,
                host: "127.0.0.1".into(),
                port: addr.port(),
                username: None,
            }),
        };
        store
            .put(
                &PreferenceScope::Device,
                PreferenceKey::NetworkProxy,
                &StoredPreferenceValue::Proxy(config),
                1,
                1,
            )
            .unwrap();
        drop(store);

        let boot = read_boot_preferences(Some(&path));
        let config = boot.proxy;
        let rule = ProxyRule::from_config(&config, None);
        let planes = Planes::new(&rule).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let response = rt.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(4),
                planes
                    .client(mypikpak_provider_pikpak::transport::planes::Plane::Json)
                    .get("http://drive.invalid/")
                    .send(),
            )
            .await
            .unwrap()
            .unwrap()
        });
        assert_eq!(response.status(), 200);
        server.join().unwrap();
    }
}
