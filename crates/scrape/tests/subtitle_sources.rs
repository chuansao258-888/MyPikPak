#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! SCRX-CR-5: the source chain treats a non-transient 4xx as "no result here"
//! and falls through to the next source; 429 stays a retryable error.

use mypikpak_core::library::ports::*;
use mypikpak_scrape::subtitle::{subtitlecat, xunlei};
use std::sync::Mutex;

const SEARCH: &str = include_str!("fixtures/subtitlecat_search.html");
const DETAIL: &str = include_str!("fixtures/subtitlecat_detail.html");

struct Http {
    xunlei_status: u16,
    calls: Mutex<Vec<String>>,
}

impl ScrapeHttp for Http {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        self.calls.lock().unwrap().push(request.url.clone());
        let status = match request.site {
            Site::Xunlei => self.xunlei_status,
            _ => 200,
        };
        let body: Vec<u8> = match request.site {
            Site::Xunlei => vec![],
            _ if request.url.contains("index.php?search=") => SEARCH.as_bytes().to_vec(),
            _ if request.url.ends_with(".srt") => "1\n00:00:01,000 --> 00:00:02,000\n示例\n"
                .as_bytes()
                .to_vec(),
            _ => DETAIL.as_bytes().to_vec(),
        };
        Box::pin(async move {
            Ok(HttpResponse {
                status,
                body,
                location: None,
            })
        })
    }
}

fn http(xunlei_status: u16) -> Http {
    Http {
        xunlei_status,
        calls: Mutex::new(vec![]),
    }
}

#[tokio::test]
async fn subtitle_sources_4xx_falls_through() {
    // Same order as `SubtitleSources::find`: xunlei, then subtitlecat.
    let web = http(404);
    let first = xunlei::find(&web, "SSIS-001", Some(7_200_000))
        .await
        .expect("404 is not a failure");
    assert!(first.is_none(), "xunlei 404 must yield no result");
    let pick = subtitlecat::find(&web, "SSIS-001")
        .await
        .unwrap()
        .expect("subtitlecat fallback hit");
    assert_eq!(pick.source, "subtitlecat");
    assert_eq!(pick.lang, "zh-Hans");
    assert_eq!(pick.ext, "srt");
}

#[tokio::test]
async fn subtitle_sources_429_stays_error() {
    // Rate limiting is transient: the worker must retry, not fall through.
    let limited = http(429);
    assert!(
        xunlei::find(&limited, "SSIS-001", Some(7_200_000))
            .await
            .is_err()
    );
}
