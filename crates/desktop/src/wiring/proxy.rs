use std::sync::Arc;

use mypikpak_core::settings::{ProxyConsumer, ProxyTester, SettingsFuture};
use mypikpak_domain::settings::{ProxyConfig, SecretText};
use mypikpak_provider_pikpak::{
    proxy_probe::PikPakProxyTester,
    transport::{planes::Planes, proxy::ProxyRule},
};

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

struct PikPakProxyConsumer {
    planes: Arc<Planes>,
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
        Box::pin(async move {
            tokio::task::spawn_blocking(move || planes.rebuild(&rule))
                .await
                .map_err(|_| mypikpak_domain::error::DomainError::StorageFailed)?
                .map_err(|_| mypikpak_domain::error::DomainError::StorageFailed)?;
            *mpv.write().unwrap() = mpv_option;
            Ok(())
        })
    }
}

pub fn adapters(
    planes: Arc<Planes>,
    drive_host: String,
    mpv: Arc<std::sync::RwLock<crate::platform::mpv::proxy_option::MpvProxyOption>>,
) -> (Arc<dyn ProxyTester>, Arc<dyn ProxyConsumer>) {
    (
        Arc::new(PikPakProxyTester::new(drive_host)),
        Arc::new(PikPakProxyConsumer { planes, mpv }),
    )
}

pub fn install(
    settings: &mut super::settings::SettingsAssembly,
    planes: Arc<Planes>,
    drive_host: String,
    mpv: Arc<std::sync::RwLock<crate::platform::mpv::proxy_option::MpvProxyOption>>,
) {
    let (tester, consumer) = adapters(planes, drive_host, mpv);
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
    use rusqlite::Connection;
    use std::time::Duration;

    #[test]
    fn px_05_invalid_saved_config_boots_as_system() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid-proxy.sqlite3");
        drop(SqliteTransferStore::open(&path).unwrap());
        let conn = Connection::open(&path).unwrap();
        conn.execute(
            "INSERT INTO user_preferences (scope_key, preference_key, value_json, value_version, updated_at)
             VALUES ('device', 'network.proxy', ?1, 1, 1)",
            [r#"{"kind":"proxy","value":{"mode":"custom","custom":{"protocol":"https","host":"proxy.invalid","port":8443,"username":null}}}"#],
        )
        .unwrap();
        drop(conn);

        let boot = read_boot_preferences(Some(&path));
        let config = boot.proxy;
        let rule = ProxyRule::from_config(&config, None);
        assert_eq!(rule, ProxyRule::System);
        let _planes = Planes::new(&rule).unwrap();
        assert_eq!(
            build_webview2_arguments_with_proxy(None, true, false, &config),
            None
        );
        let invalid = ProxyConfig {
            mode: ProxyMode::Custom,
            custom: Some(CustomProxyEndpoint {
                protocol: ProxyProtocol::Https,
                host: "proxy.invalid".into(),
                port: 8443,
                username: None,
            }),
        };
        assert_eq!(boot_proxy_config(Some(invalid)), ProxyConfig::system());
    }

    #[test]
    fn px_05_planes_built_from_boot_config_route_through_local_proxy() {
        use std::io::{Read, Write};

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
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut buf = [0; 1024];
            let n = stream.read(&mut buf).unwrap_or(0);
            assert!(String::from_utf8_lossy(&buf[..n]).contains("http://drive.invalid/"));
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
