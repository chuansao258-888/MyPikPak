#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;
use std::time::{Duration, Instant};

use mypikpak_domain::http::{ClientPolicy, RedirectMode};
use mypikpak_provider_pikpak::{
    http_port::{HttpPort, HttpRequest, ReqwestHttpPort},
    transport::{planes::Planes, proxy::ProxyRule, tuning},
};

fn stalled_server() -> (
    std::net::SocketAddr,
    std::sync::mpsc::Sender<()>,
    std::thread::JoinHandle<()>,
) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let handle = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _keep = stream;
                    let _ = release_rx.recv_timeout(Duration::from_secs(5));
                    return;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if release_rx.try_recv().is_ok() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return,
            }
        }
    });
    (addr, release_tx, handle)
}

async fn request_stalled(port: &ReqwestHttpPort) -> (bool, Duration) {
    let (addr, release, server) = stalled_server();
    let started = Instant::now();
    let result = port
        .request(HttpRequest {
            method: "GET".into(),
            url: format!("http://{addr}/"),
            headers: vec![],
            body: None,
        })
        .await;
    let elapsed = started.elapsed();
    eprintln!("request_stalled elapsed={elapsed:?}");
    let _ = release.send(());
    let _ = server.join();
    (result.is_err(), elapsed)
}

fn short_json_timeout() -> ClientPolicy {
    ClientPolicy {
        connect_timeout_ms: 1_000,
        request_timeout_ms: Some(150),
        read_timeout_ms: None,
        redirect: RedirectMode::Limited(10),
        user_agent: None,
    }
}

#[tokio::test]
async fn client_factory_single_timeout_layer() {
    let mut policies = tuning::plane_policies();
    policies.json = short_json_timeout();
    let planes = Planes::from_policies(&ProxyRule::Direct, &policies).expect("factory");

    let port = ReqwestHttpPort::with_planes(planes);
    let (failed, elapsed) = request_stalled(&port).await;

    assert!(failed, "stalled response must time out");
    assert!(
        elapsed < budget(Duration::from_secs(1)),
        "client policy timeout must be the single layer, took {elapsed:?}"
    );
}

#[tokio::test]
async fn reqwest_http_port_with_timeout_override() {
    let port = ReqwestHttpPort::with_timeout(Duration::from_millis(150)).expect("port");
    let (failed, elapsed) = request_stalled(&port).await;

    assert!(failed, "stalled response must time out");
    assert!(
        elapsed >= Duration::from_millis(100),
        "request failed before the override timeout fired: {elapsed:?}"
    );
    assert!(
        elapsed < budget(Duration::from_secs(1)),
        "manifest timeout must override the JSON plane default, took {elapsed:?}"
    );
}

#[tokio::test]
async fn lc77_a_refused_connection_maps_to_not_sent() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let planes = Planes::new(&ProxyRule::Direct).expect("factory");
    let port = ReqwestHttpPort::with_planes(planes);
    let error = port
        .request(HttpRequest {
            method: "POST".into(),
            url: format!("http://{address}/"),
            headers: vec![],
            body: None,
        })
        .await
        .unwrap_err();
    assert_eq!(error, mypikpak_provider_pikpak::TransportError::NOT_SENT);
}

#[tokio::test]
async fn lc77_a_timeout_after_send_maps_to_ambiguous() {
    let (addr, release, server) = stalled_server();
    let mut policies = tuning::plane_policies();
    policies.json = short_json_timeout();
    let planes = Planes::from_policies(&ProxyRule::Direct, &policies).expect("factory");
    let port = ReqwestHttpPort::with_planes(planes);
    let error = port
        .request(HttpRequest {
            method: "POST".into(),
            url: format!("http://{addr}/"),
            headers: vec![],
            body: None,
        })
        .await
        .unwrap_err();
    let _ = release.send(());
    let _ = server.join();
    assert_eq!(error, mypikpak_provider_pikpak::TransportError);
}

#[test]
fn client_policies_pin_legacy_timeouts() {
    // Old inline literals (int @ 33e8a2e3) -> current policy values:
    //
    // | Old literal | Current |
    // |---|---|
    // | transport/planes/client.rs:78-83 json (request 20 s, connect 10 s, read none) | json connect 10_000, request Some(20_000), read None |
    // | transport/planes/client.rs:84-89 content (request none, connect 20 s, read 60 s) | content connect 20_000, request None, read Some(60_000) |
    // | transport/planes/client.rs:90-95 oss (request 600 s, connect 15 s, read 60 s) | oss connect 15_000, request Some(600_000), read Some(60_000) |
    // | transport/planes/client.rs:96-101 web_config (request 10 s, connect 5 s, read none) | web_config connect 5_000, request Some(10_000), read None |
    // | transport/planes/client.rs:61-75 no redirect call (reqwest default) | RedirectMode::Limited(10) |
    // | proxy_probe.rs:66-68 connect 8 s, request 12 s | proxy_probe_policy connect 8_000, request Some(12_000), read None |
    // | identity/web_config.rs:71 login-page scrape 10 s | WEB_CONFIG_TIMEOUT 10 s |
    let limited = RedirectMode::Limited(10);
    let policies = tuning::plane_policies();
    assert_eq!(
        policies.json,
        ClientPolicy {
            connect_timeout_ms: 10_000,
            request_timeout_ms: Some(20_000),
            read_timeout_ms: None,
            redirect: limited,
            user_agent: None,
        }
    );
    assert_eq!(
        policies.content,
        ClientPolicy {
            connect_timeout_ms: 20_000,
            request_timeout_ms: None,
            read_timeout_ms: Some(60_000),
            redirect: limited,
            user_agent: None,
        }
    );
    assert_eq!(
        policies.oss,
        ClientPolicy {
            connect_timeout_ms: 15_000,
            request_timeout_ms: Some(600_000),
            read_timeout_ms: Some(60_000),
            redirect: limited,
            user_agent: None,
        }
    );
    assert_eq!(
        policies.web_config,
        ClientPolicy {
            connect_timeout_ms: 5_000,
            request_timeout_ms: Some(10_000),
            read_timeout_ms: None,
            redirect: limited,
            user_agent: None,
        }
    );
    assert_eq!(
        tuning::proxy_probe_policy(),
        ClientPolicy {
            connect_timeout_ms: 8_000,
            request_timeout_ms: Some(12_000),
            read_timeout_ms: None,
            redirect: limited,
            user_agent: None,
        }
    );
    assert_eq!(tuning::WEB_CONFIG_TIMEOUT, Duration::from_secs(10));
}

#[test]
fn production_wiring_json_plane_request_timeout_is_legacy_20s() {
    // Old desktop wiring passed an explicit 20 s timeout to
    // `ReqwestHttpPort::with_planes` (desktop/src/wiring/pikpak_real.rs:193-196
    // @ 33e8a2e3); `ReqwestHttpPort::new` used the same 20 s
    // (provider-pikpak/src/http_port.rs:83). Production wiring now relies on
    // the JSON plane policy built by `Planes::new` -> `tuning::plane_policies()`.
    let wiring = include_str!("../../desktop/src/wiring/pikpak_real.rs");
    assert!(
        wiring.contains("ReqwestHttpPort::with_planes(planes.clone())"),
        "production wiring must pass the JSON-plane planes through with_planes"
    );
    assert!(
        !wiring.contains("ReqwestHttpPort::with_timeout")
            && !wiring.contains("Duration::from_secs(20)"),
        "production wiring must not keep a separate explicit timeout override"
    );
    assert_eq!(tuning::JSON_REQUEST_TIMEOUT_MS, 20_000);
    assert_eq!(
        tuning::plane_policies().json.request_timeout_ms,
        Some(20_000)
    );

    // Production wiring shape: `Planes::new(&rule)` then `with_planes(planes)`.
    let planes = Planes::new(&ProxyRule::Direct).expect("factory");
    let _port = ReqwestHttpPort::with_planes(planes);
}

#[tokio::test]
async fn planes_rebuild_keeps_custom_policies() {
    let mut policies = tuning::plane_policies();
    policies.json = short_json_timeout();
    let planes = Planes::from_policies(&ProxyRule::Direct, &policies).expect("factory");
    planes.rebuild(&ProxyRule::Direct).expect("rebuild");

    let port = ReqwestHttpPort::with_planes(planes);
    let (failed, elapsed) = request_stalled(&port).await;

    assert!(failed, "stalled response must time out");
    assert!(
        elapsed < budget(Duration::from_secs(1)),
        "rebuild must keep the custom policy timeout, took {elapsed:?}"
    );
}
