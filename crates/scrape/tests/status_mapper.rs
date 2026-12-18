#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_scrape::http::{ScrapeStatus, status_outcome};

#[test]
fn scrape_status_mapper_4xx_no_result_5xx_error() {
    assert_eq!(status_outcome(200), ScrapeStatus::Ok);
    for status in [400, 401, 403, 404, 407, 408, 425] {
        assert_eq!(status_outcome(status), ScrapeStatus::NoResult, "{status}");
    }
    for status in [429, 500, 501, 502, 503, 504, 509] {
        assert_eq!(status_outcome(status), ScrapeStatus::Error, "{status}");
    }
    for status in [201, 204, 206, 302, 304] {
        assert_eq!(status_outcome(status), ScrapeStatus::Error, "{status}");
    }
}
