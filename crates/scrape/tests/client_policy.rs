#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_domain::http::{ClientPolicy, RedirectMode};
use mypikpak_domain::limits;
use mypikpak_scrape::http::scrape_client_policy;

#[test]
fn scrape_client_policy_pins_legacy() {
    // Old inline literals (int @ 33e8a2e3, crates/scrape/src/http.rs:9-14):
    //
    // | Old literal | Current |
    // |---|---|
    // | http.rs:11 `.redirect(Policy::none())` | `redirect: RedirectMode::None` |
    // | http.rs:12 `.referer(false)` | `client_from_policy` keeps `.referer(false)` |
    // | http.rs:13 `.timeout(Duration::from_secs(15))` | `request_timeout_ms: Some(15_000)`, connect `15_000`, read `None` |
    assert_eq!(limits::HTTP_REQUEST_TIMEOUT_MS, 15_000);
    assert_eq!(
        scrape_client_policy(),
        ClientPolicy {
            connect_timeout_ms: 15_000,
            request_timeout_ms: Some(15_000),
            read_timeout_ms: None,
            redirect: RedirectMode::None,
            user_agent: None,
        }
    );

    let src = include_str!("../src/http.rs");
    let start = src
        .find("pub fn client_from_policy")
        .expect("client_from_policy present");
    let end = src[start..]
        .find("\n}")
        .map(|offset| start + offset)
        .unwrap_or(src.len());
    assert!(
        src[start..end].contains(".referer(false)"),
        "scrape client factory must retain referer(false) from old http.rs:12"
    );
}
