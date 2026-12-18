#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod media_common;
mod tcommon;

use std::sync::{
    Arc,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};

use common::{Fake, p6::ZeroSleeper, resp};
use media_common::{MediaFake, image_body, png_body, served_full};
use mypikpak_core::playback::{FilmSource, MediaContent, PlaybackRemote};
use mypikpak_domain::{drive::EntryId, playback::MediaCategory};
use mypikpak_provider_pikpak::{PikPakMediaContent, PikPakPlayback, auth::ClockSec};
use serde_json::json;

struct TestClockSec(AtomicU64);

impl ClockSec for TestClockSec {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

fn counting_tokens() -> mypikpak_core::share::TokenSource {
    let n = Arc::new(AtomicUsize::new(1));
    Arc::new(move || Some(format!("grant-{}", n.fetch_add(1, Ordering::Relaxed))))
}

#[tokio::test]
async fn open_image_in_2000_file_folder_uses_at_most_two_http_requests() {
    let mut responses = vec![resp(
        200,
        image_body("f-1", |body| {
            body["parent_id"] = json!("folder-2k");
            body["links"]["application/octet-stream"]["expire"] = json!("2099-01-01T00:00:00Z");
        }),
    )];
    // 20 pages * 100 files = 2,000 files in the folder.
    for page in 0..20usize {
        let files: Vec<_> = (0..100usize)
            .map(|i| {
                let idx = page * 100 + i + 1;
                json!({
                    "id": format!("f-{idx}"),
                    "name": format!("img-{idx}.png"),
                    "kind": "drive#file",
                    "mime_type": "image/png",
                    "parent_id": "folder-2k",
                    "size": "1024",
                    "modified_time": "2026-01-01T00:00:00Z",
                })
            })
            .collect();
        let next_page_token = if page + 1 < 20 {
            format!("page-{}", page + 1)
        } else {
            String::new()
        };
        responses.push(resp(
            200,
            json!({
                "files": files,
                "next_page_token": next_page_token,
            }),
        ));
    }

    let api = Fake::ok(responses);
    let content = MediaFake::scripts(vec![served_full(&png_body())]);
    let playback = Arc::new(PikPakPlayback::with_sleeper_and_token_source(
        api.clone(),
        ZeroSleeper,
        counting_tokens(),
    ));
    let media =
        PikPakMediaContent::with_sleeper(api.clone(), Arc::new(content.clone()), ZeroSleeper)
            .with_grant_resolver(playback.clone());

    // Open: single DRV-04 ?usage=ALL call (does not walk 20 DRV-01 pages).
    let resolved = playback
        .resolve_open("acc", &EntryId("f-1".into()))
        .await
        .expect("resolve_open")
        .expect("resolved");
    assert!(resolved.initial_grant.is_some());

    // First content read: reuses the cached grant from resolve_open (0 extra DRV-04 calls).
    let bytes = media
        .image_with_grant(
            "acc",
            &EntryId("f-1".into()),
            resolved.initial_grant.as_ref(),
        )
        .await
        .expect("read image");
    assert_eq!(bytes.mime, "image/png");

    let api_before_content = api.count();
    let cdn_before_content = content.calls().len();
    let total_before_content = api_before_content + cdn_before_content;
    assert_eq!(api_before_content, 1, "only 1 DRV-04 ?usage=ALL API call");
    assert_eq!(cdn_before_content, 1, "only 1 CDN GET");
    assert!(
        total_before_content <= 2,
        "expected <= 2 HTTP requests before first content, got {total_before_content}"
    );

    // Background siblings walk (20 DRV-01 pages for 2,000 files) runs after open.
    let mut cursor: Option<String> = None;
    let mut total_siblings = 0usize;
    loop {
        let page = playback
            .siblings(
                "acc",
                resolved.entry.parent_id.as_ref(),
                MediaCategory::Image,
                cursor.as_deref(),
            )
            .await
            .expect("siblings page");
        total_siblings += page.items.len();
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(total_siblings, 2_000);
    assert_eq!(api.count(), 21);
}

#[tokio::test]
async fn cached_link_reused_within_expiry_and_refreshed_once_after_expiry() {
    // 1970-01-12T13:46:40Z == 1_000_000s; expire at 1_000_200s (1970-01-12T13:50:00Z)
    let clock = Arc::new(TestClockSec(AtomicU64::new(1_000_000)));
    let body = image_body("f-1", |body| {
        body["links"]["application/octet-stream"]["expire"] = json!("1970-01-12T13:50:00Z");
    });
    let api = Fake::ok(vec![resp(200, body.clone()), resp(200, body)]);
    let content = MediaFake::scripts(vec![
        served_full(&png_body()),
        served_full(&png_body()),
        served_full(&png_body()),
    ]);

    let playback = Arc::new(PikPakPlayback::with_sleeper_token_and_clock(
        api.clone(),
        ZeroSleeper,
        counting_tokens(),
        clock.clone(),
    ));
    let media =
        PikPakMediaContent::with_sleeper(api.clone(), Arc::new(content.clone()), ZeroSleeper)
            .with_grant_resolver(playback.clone());

    let resolved = playback
        .resolve_open("acc", &EntryId("f-1".into()))
        .await
        .expect("resolve_open")
        .expect("resolved");
    let grant = resolved.initial_grant.expect("initial grant");
    assert_eq!(api.count(), 1);

    // Within expiry: reused twice with zero extra DRV-04 calls.
    media
        .image_with_grant("acc", &EntryId("f-1".into()), Some(&grant))
        .await
        .expect("first read");
    assert_eq!(api.count(), 1);

    media
        .image_with_grant("acc", &EntryId("f-1".into()), Some(&grant))
        .await
        .expect("second read");
    assert_eq!(api.count(), 1);

    // Advance clock into the 60s expiry margin (>= 1_000_200 - 60): refreshes once.
    clock.0.store(1_000_150, Ordering::Release);
    media
        .image_with_grant("acc", &EntryId("f-1".into()), Some(&grant))
        .await
        .expect("refreshed read");
    assert_eq!(api.count(), 2, "refreshed DRV-04 once after expiry");
}
