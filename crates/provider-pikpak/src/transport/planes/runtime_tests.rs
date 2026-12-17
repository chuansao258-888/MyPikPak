use super::super::*;
use mypikpak_domain::settings::{CustomProxyEndpoint, ProxyConfig, ProxyMode, ProxyProtocol};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn planes_system_error_surfaces_and_no_policy_less_client_is_built() {
    let bad_rule = ProxyRule::Custom {
        scheme: "http",
        host: "bad host [".into(),
        port: 0,
        username: None,
        password: None,
    };
    assert_eq!(
        Planes::from_policies(&bad_rule, &crate::transport::tuning::plane_policies()).map(|_| ()),
        Err(ProxyBuildError)
    );
    assert!(Planes::system().is_ok());
    let source = include_str!("client.rs");
    assert!(!source.contains("unwrap_or_else"));
    assert_eq!(source.matches("reqwest::Client::new").count(), 0);
    assert_eq!(source.matches("reqwest::Client::builder").count(), 1);
    let factory = source
        .split("pub fn client_from_policy")
        .nth(1)
        .expect("client_from_policy factory");
    assert!(factory.contains("apply_client_policy!"));
}

#[test]
fn px_03_apply_swaps_all_planes_atomically() {
    let planes = Planes::system().unwrap();
    let old = planes.snapshot();
    planes.rebuild(&ProxyRule::Direct).unwrap();
    let new = planes.snapshot();
    assert!(!Arc::ptr_eq(&old, &new));
    assert!(Arc::strong_count(&old) >= 1);
}

#[test]
fn px_03_build_failure_keeps_old_clients() {
    let planes = Planes::system().unwrap();
    let old = planes.snapshot();
    assert!(planes.rebuild_with(|| Err(ProxyBuildError)).is_err());
    assert!(Arc::ptr_eq(&old, &planes.snapshot()));
}

#[test]
fn px_03_inflight_request_finishes_on_old_client() {
    use std::io::{Read, Write};

    let origin = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    origin.set_nonblocking(true).unwrap();
    let origin_addr = origin.local_addr().unwrap();
    let (received_tx, received_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let origin_server = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let (mut stream, _) = loop {
            match origin.accept() {
                Ok(pair) => break pair,
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("old-client request did not arrive: {error}"),
            }
        };
        // On Windows an accepted socket inherits the listener's non-blocking mode; without
        // this the read races the request and returns WouldBlock (seen as an empty request).
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut buf = [0; 512];
        let n = stream.read(&mut buf).unwrap_or(0);
        let request = String::from_utf8_lossy(&buf[..n]);
        assert!(
            request.contains("/first "),
            "unexpected old-client request: {request}"
        );
        received_tx.send(()).unwrap();
        release_rx
            .recv_timeout(Duration::from_secs(4))
            .expect("test must release the old response");
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    });

    let proxy = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    proxy.set_nonblocking(true).unwrap();
    let proxy_addr = proxy.local_addr().unwrap();
    let proxy_server = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let (mut stream, _) = loop {
            match proxy.accept() {
                Ok(pair) => break pair,
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("new-client request did not arrive: {error}"),
            }
        };
        // On Windows an accepted socket inherits the listener's non-blocking mode; without
        // this the read races the request and returns WouldBlock (seen as an empty request).
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut buf = [0; 1024];
        let n = stream.read(&mut buf).unwrap_or(0);
        let request = String::from_utf8_lossy(&buf[..n]);
        assert!(request.starts_with(&format!("GET http://{origin_addr}/second ")));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    });

    let planes = Planes::new(&ProxyRule::Direct).unwrap();
    let new_rule = ProxyRule::from_config(
        &ProxyConfig {
            mode: ProxyMode::Custom,
            custom: Some(CustomProxyEndpoint {
                protocol: ProxyProtocol::Http,
                host: "127.0.0.1".into(),
                port: proxy_addr.port(),
                username: None,
            }),
        },
        None,
    );
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let old_client = planes.client(Plane::Json);
        let old_request = tokio::spawn(async move {
            tokio::time::timeout(
                Duration::from_secs(5),
                old_client.get(format!("http://{origin_addr}/first")).send(),
            )
            .await
            .unwrap()
            .unwrap()
        });

        tokio::time::timeout(Duration::from_secs(4), received_rx)
            .await
            .unwrap()
            .unwrap();
        planes.rebuild(&new_rule).unwrap();
        release_tx.send(()).unwrap();

        let old_response = tokio::time::timeout(Duration::from_secs(5), old_request)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(old_response.status(), 200);

        let new_response = tokio::time::timeout(
            Duration::from_secs(5),
            planes
                .client(Plane::Json)
                .get(format!("http://{origin_addr}/second"))
                .send(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(new_response.status(), 200);
    });
    origin_server.join().unwrap();
    proxy_server.join().unwrap();
}

#[test]
fn px_01_direct_ignores_env_proxy() {
    const CHILD: &str = "MYPIKPAK_PROXY_DIRECT_CHILD";
    if std::env::var_os(CHILD).is_some() {
        direct_env_proxy_check();
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "transport::planes::tests::runtime::px_01_direct_ignores_env_proxy",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("HTTP_PROXY", "http://127.0.0.1:1")
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .env("ALL_PROXY", "http://127.0.0.1:1")
        .env("NO_PROXY", "")
        .env("no_proxy", "")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "direct proxy child failed ({}): {}{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn direct_env_proxy_check() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let started = std::time::Instant::now();
        let (mut stream, _) = loop {
            match listener.accept() {
                Ok(pair) => break pair,
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && started.elapsed() < Duration::from_secs(3) =>
                {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(error) => panic!("loopback request did not arrive: {error}"),
            }
        };
        // On Windows an accepted socket inherits the listener's non-blocking mode; without
        // this the read races the request and returns WouldBlock (seen as an empty request).
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut buf = [0; 512];
        let _ = stream.read(&mut buf);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    });
    let planes = Planes::new(&ProxyRule::Direct).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = rt.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(3),
            planes
                .client(Plane::Json)
                .get(format!("http://{addr}/"))
                .send(),
        )
        .await
    });
    assert_eq!(result.unwrap().unwrap().status(), 200);
    server.join().unwrap();
}
use crate::transport::proxy::{ProxyBuildError, ProxyRule};
