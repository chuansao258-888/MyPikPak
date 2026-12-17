#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! P-6b image reads (PV-37/PV-39): the byte budget, sniffed mime, the single
//! link re-resolve and the retryable stream failures.

mod common;
mod media_common;
mod tcommon;

use common::resp;
use media_common::{
    ENTRY_SIZE, IMAGE_BUDGET, MIRROR_URL, MediaFake, MediaScript, connection_failed, dying_at,
    full, harness, image_body, jpeg_body, png_body, ranged, read_image, served_at, served_full,
    status,
};
use mypikpak_domain::error::DomainError;
use serde_json::{Value, json};
use tcommon::{ContentCall, OCTET_URL};

/// One successful DRV-04 answer plus the single scripted content answer.
fn one(body: Value, script: MediaScript) -> (media_common::Media, common::Fake, MediaFake) {
    harness(vec![resp(200, body)], MediaFake::scripts(vec![script]))
}

#[tokio::test]
async fn image_declared_size_over_limit_downloads_nothing() {
    let payload = png_body();
    // Entry `size` above the budget: the content plane is never addressed.
    let (media, api, content) = one(
        image_body("f-1", |body| {
            body["size"] = json!((IMAGE_BUDGET + 1).to_string());
        }),
        served_full(&payload),
    );
    assert_eq!(
        read_image(&media, "f-1").await.unwrap_err(),
        DomainError::SourceUnreadable
    );
    assert!(
        content.calls().is_empty(),
        "PV-37: a declared size over the budget refuses before downloading"
    );
    assert_eq!(api.requests().len(), 1);

    // A 200 whose `content_length` is over the budget: header only, no body.
    // No declared size, so the budget is the only rule that can refuse it.
    let (media, _api, content) = one(
        image_body("f-1", |body| {
            media_common::drop(body, "size");
        }),
        full(Some(IMAGE_BUDGET + 1), &payload, 0),
    );
    assert_eq!(
        read_image(&media, "f-1").await.unwrap_err(),
        DomainError::SourceUnreadable
    );
    assert_eq!(content.calls().len(), 1);
    assert_eq!(content.pulled(), 0, "the body must not be drawn");

    // A 206 whose `Content-Range` total is over the budget: same refusal. The
    // window covers the whole (oversized) object, so only the budget fires.
    let oversized = IMAGE_BUDGET + 4096;
    let (media, _api, content) = one(
        image_body("f-1", |body| {
            media_common::drop(body, "size");
        }),
        served_at(oversized, &payload),
    );
    assert_eq!(
        read_image(&media, "f-1").await.unwrap_err(),
        DomainError::SourceUnreadable
    );
    assert_eq!(content.pulled(), 0);

    // Boundary: exactly the budget is accepted (PV-37 says `> limit`).
    // R60-M2: drop declared `size` so this PV-37 boundary proof stays on the single path.
    let (media, _api, content) = one(
        image_body("f-1", |body| {
            media_common::drop(body, "size");
        }),
        served_at(IMAGE_BUDGET, &payload),
    );
    assert_eq!(
        read_image(&media, "f-1").await.expect("budget-sized").mime,
        "image/png"
    );
    assert_eq!(content.pulled(), IMAGE_BUDGET);
}

#[tokio::test]
async fn image_body_over_limit_stops_pulling() {
    let payload = png_body();
    // The window fills the whole budget and the body keeps going for 4 KiB.
    let script = ranged(
        &format!("bytes 0-{}/{}", IMAGE_BUDGET - 1, IMAGE_BUDGET),
        &payload,
        IMAGE_BUDGET + 4096 - payload.len() as u64,
    );
    // R60-M2: drop declared `size` so this PV-37 overrun proof stays on the single path.
    let (media, api, content) = one(
        image_body("f-1", |body| {
            media_common::drop(body, "size");
        }),
        script,
    );
    assert_eq!(
        read_image(&media, "f-1").await.unwrap_err(),
        DomainError::SourceUnreadable
    );
    assert_eq!(
        content.pulled(),
        IMAGE_BUDGET + 1,
        "PV-37: one byte past the budget proves the body does not fit, then pulling stops"
    );
    assert_eq!(content.calls().len(), 1);
    assert_eq!(
        api.requests().len(),
        1,
        "an oversized image is not re-resolved"
    );
}

#[tokio::test]
async fn image_mime_sniff_table() {
    let cases = [
        ("png", png_body(), Some("image/png")),
        ("jpeg", jpeg_body(), Some("image/jpeg")),
        ("webp", media_common::webp_body(), Some("image/webp")),
        ("gif", media_common::gif_body(), Some("image/gif")),
        ("bmp", media_common::bmp_body(), Some("image/bmp")),
        ("unknown", media_common::junk_body(), None),
        ("empty", Vec::new(), None),
    ];
    for (label, payload, expected) in cases {
        let empty = payload.is_empty();
        // A zero-length answer carries no magic; the entry declares no size
        // for it, so nothing but the sniff can refuse it (PV-39/PV-40).
        let body = image_body("f-1", |body| {
            if empty {
                media_common::drop(body, "size");
            }
        });
        let script = if empty {
            full(Some(0), &payload, 0)
        } else {
            served_full(&payload)
        };
        let (media, _api, content) = one(body, script);
        let result = read_image(&media, "f-1").await;
        match expected {
            Some(mime) => assert_eq!(
                result.expect(label).mime,
                mime,
                "{label}: PV-39 sniffs the file head"
            ),
            None => assert_eq!(
                result.unwrap_err(),
                DomainError::SourceUnreadable,
                "{label}: no magic, no image"
            ),
        }
        if !empty {
            assert_eq!(content.pulled(), ENTRY_SIZE, "{label}");
        }
    }
    // PV-39: the declared server mime is not trusted. The entry claims PNG,
    // the bytes are JPEG.
    let (media, _api, _content) = one(
        image_body("f-1", |body| {
            body["mime_type"] = json!("image/png");
        }),
        served_full(&jpeg_body()),
    );
    assert_eq!(
        read_image(&media, "f-1").await.expect("jpeg").mime,
        "image/jpeg"
    );
}

#[tokio::test]
async fn image_expired_link_is_resolved_again_once() {
    let payload = png_body();
    let scripts = vec![
        resp(200, image_body("f-1", |_| {})),
        resp(
            200,
            image_body("f-1", |body| {
                body["links"]["application/octet-stream"]["url"] = json!(MIRROR_URL);
            }),
        ),
    ];
    let (media, api, content) = harness(
        scripts,
        MediaFake::scripts(vec![status(403), served_full(&payload)]),
    );
    let got = read_image(&media, "f-1").await.expect("re-resolved read");
    assert_eq!(got.mime, "image/png");
    assert_eq!(got.bytes.len(), ENTRY_SIZE as usize);
    assert_eq!(
        api.requests().len(),
        2,
        "PV-39: the dead link is resolved again exactly once"
    );
    assert_eq!(
        content.calls(),
        vec![
            ContentCall {
                url: OCTET_URL.to_owned(),
                offset: 0,
                max_len: IMAGE_BUDGET
            },
            ContentCall {
                url: MIRROR_URL.to_owned(),
                offset: 0,
                max_len: IMAGE_BUDGET
            },
        ],
        "the retry reads the fresh link, not the stale one"
    );
}

#[tokio::test]
async fn image_expired_twice_is_an_error_with_two_resolves() {
    let scripts = vec![
        resp(200, image_body("f-1", |_| {})),
        resp(
            200,
            image_body("f-1", |body| {
                body["links"]["application/octet-stream"]["url"] = json!(MIRROR_URL);
            }),
        ),
    ];
    let (media, api, content) =
        harness(scripts, MediaFake::scripts(vec![status(416), status(410)]));
    assert_eq!(
        read_image(&media, "f-1").await.unwrap_err(),
        DomainError::TransferSourceExpired
    );
    assert_eq!(
        api.requests().len(),
        2,
        "PV-39: a second expiry ends the read, it never loops"
    );
    assert_eq!(
        content.urls(),
        vec![OCTET_URL.to_owned(), MIRROR_URL.to_owned()]
    );
}

#[tokio::test]
async fn image_stream_error_is_network_failed() {
    let payload = png_body();
    let cases: Vec<(&str, MediaScript, u64)> = vec![
        ("connection failed", connection_failed(), 0),
        ("503 answer", status(503), 0),
        (
            "connection lost mid-body",
            dying_at(
                &format!("bytes 0-{}/{}", ENTRY_SIZE - 1, ENTRY_SIZE),
                &payload,
                20,
                40,
            ),
            40,
        ),
        (
            "body ends inside the window",
            ranged(
                &format!("bytes 0-{}/{}", ENTRY_SIZE - 1, ENTRY_SIZE),
                &payload,
                0,
            ),
            payload.len() as u64,
        ),
    ];
    for (label, script, pulled) in cases {
        let (media, api, content) = one(image_body("f-1", |_| {}), script);
        assert_eq!(
            read_image(&media, "f-1").await.unwrap_err(),
            DomainError::NetworkFailed,
            "{label}: PV-20/PV-28 keep this retryable"
        );
        assert_eq!(
            api.requests().len(),
            1,
            "{label}: a transient failure never re-resolves"
        );
        assert_eq!(content.calls().len(), 1, "{label}");
        assert_eq!(
            content.pulled(),
            pulled,
            "{label}: pulling stops at the failure"
        );
    }
}
