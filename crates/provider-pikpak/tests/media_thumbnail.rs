#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! P-6b thumbnail content (PV-38, M8-R32): the thumbnail link only, its own
//! budget and the never-fallback rule.

mod common;
mod media_common;
mod tcommon;

use common::resp;
use media_common::{
    MediaFake, THUMB_BUDGET, THUMB_URL, bmp_body, full, harness, png_body, ranged, read_image,
    read_thumbnail, served, served_chunked, served_full, thumb_body,
};
use mypikpak_domain::error::DomainError;
use serde_json::{Value, json};
use tcommon::{ContentCall, MEDIA_URL, OCTET_URL, WEB_URL};

#[tokio::test]
async fn thumbnail_accepts_chunked_200_without_content_length() {
    // P02 phase-2 live: the thumbnail server answers 200 with neither
    // Content-Length nor Content-Range; the body is read to its end under the
    // budget instead of rejected as a window mismatch.
    let payload = png_body();
    let (media, _api, _content) = harness(
        vec![resp(200, thumb_body("f-9", |_| {}))],
        MediaFake::scripts(vec![served_chunked(&payload)]),
    );
    let got = read_thumbnail(&media, "f-9")
        .await
        .expect("chunked thumbnail read");
    assert_eq!(got.bytes, payload);
    assert_eq!(got.mime, "image/png");
}

#[tokio::test]
async fn thumbnail_uses_thumbnail_link_without_usage() {
    let payload = bmp_body();
    let (media, api, content) = harness(
        vec![resp(200, thumb_body("f-9", |_| {}))],
        MediaFake::scripts(vec![served(&payload)]),
    );
    let got = read_thumbnail(&media, "f-9").await.expect("thumbnail read");
    assert_eq!(got.mime, "image/bmp");
    assert_eq!(got.bytes, payload);
    let requests = api.requests();
    assert_eq!(requests.len(), 1, "PV-38: one plain DRV-04 detail read");
    let request = &requests[0];
    assert!(
        !request.query.iter().any(|(key, _)| key == "usage"),
        "PV-38: the thumbnail needs no `usage` parameter: {:?}",
        request.query
    );
    // P02 phase-2 live: the gateway only populates `thumbnail_link` when a
    // non-empty `thumbnail_size` is requested.
    assert_eq!(
        request.query,
        vec![("thumbnail_size".to_owned(), "SIZE_SMALL".to_owned())],
        "PV-38: the thumbnail requests an explicit size so the link is populated"
    );
    assert_eq!(request.segments, vec!["f-9".to_owned()]);
    assert_eq!(
        request.path_and_query(),
        "/drive/v1/files/f-9?thumbnail_size=SIZE_SMALL"
    );
    assert_eq!(
        content.calls(),
        vec![ContentCall {
            url: THUMB_URL.to_owned(),
            offset: 0,
            max_len: THUMB_BUDGET
        }],
        "the read is the thumbnail link under the thumbnail budget"
    );
    assert_eq!(content.pulled(), payload.len() as u64);
}

#[tokio::test]
async fn thumbnail_missing_link_never_falls_back_to_the_image() {
    let cases = [
        ("absent", None),
        ("empty", Some(json!(""))),
        // PV-02: a null field is the same as a missing one.
        ("null", Some(Value::Null)),
    ];
    for (label, link) in cases {
        let body = thumb_body("f-9", move |body| match link {
            Some(value) => body["thumbnail_link"] = value,
            None => media_common::drop(body, "thumbnail_link"),
        });
        // The original-image families are all present in the same answer.
        assert!(body["links"]["application/octet-stream"]["url"] == json!(OCTET_URL));
        let (media, api, content) = harness(vec![resp(200, body)], MediaFake::scripts(vec![]));
        assert_eq!(
            read_thumbnail(&media, "f-9").await.unwrap_err(),
            DomainError::SourceUnreadable,
            "{label}"
        );
        assert!(
            content.calls().is_empty(),
            "PV-38: {label} must not fall back to the image, web or medias link"
        );
        assert_eq!(
            api.requests().len(),
            1,
            "{label}: no second resolve is attempted"
        );
    }
    // The same body is a perfectly good image: only the thumbnail read fails.
    let (media, _api, content) = harness(
        vec![resp(
            200,
            thumb_body("f-9", |body| {
                media_common::drop(body, "thumbnail_link");
            }),
        )],
        MediaFake::scripts(vec![served_full(&png_body())]),
    );
    assert_eq!(
        read_image(&media, "f-9")
            .await
            .expect("image still reads")
            .mime,
        "image/png"
    );
    assert_eq!(content.urls(), vec![OCTET_URL.to_owned()]);
    assert!(!content.urls().contains(&MEDIA_URL.to_owned()));
    assert!(!content.urls().contains(&WEB_URL.to_owned()));
}

#[tokio::test]
async fn thumbnail_limit() {
    let payload = png_body();
    // A `Content-Length` over the budget: refused without pulling the body.
    let (media, _api, content) = harness(
        vec![resp(200, thumb_body("f-9", |_| {}))],
        MediaFake::scripts(vec![full(Some(THUMB_BUDGET + 1), &payload, 0)]),
    );
    assert_eq!(
        read_thumbnail(&media, "f-9").await.unwrap_err(),
        DomainError::SourceUnreadable
    );
    assert_eq!(content.pulled(), 0, "the budget is checked before pulling");

    // A `Content-Range` total over the budget: same refusal.
    let (media, _api, content) = harness(
        vec![resp(200, thumb_body("f-9", |_| {}))],
        MediaFake::scripts(vec![ranged(
            &format!("bytes 0-{}/{}", THUMB_BUDGET + 512, THUMB_BUDGET + 4096),
            &payload,
            0,
        )]),
    );
    assert_eq!(
        read_thumbnail(&media, "f-9").await.unwrap_err(),
        DomainError::SourceUnreadable
    );
    assert_eq!(content.pulled(), 0);

    // The body keeps going past the budget: one probe byte ends the read.
    let (media, _api, content) = harness(
        vec![resp(200, thumb_body("f-9", |_| {}))],
        MediaFake::scripts(vec![ranged(
            &format!("bytes 0-{}/{}", THUMB_BUDGET - 1, THUMB_BUDGET),
            &payload,
            THUMB_BUDGET + 4096 - payload.len() as u64,
        )]),
    );
    assert_eq!(
        read_thumbnail(&media, "f-9").await.unwrap_err(),
        DomainError::SourceUnreadable
    );
    assert_eq!(
        content.pulled(),
        THUMB_BUDGET + 1,
        "PV-37/PV-38: cumulative over-budget stops pulling immediately"
    );

    // The original file's own size is not the thumbnail's budget: a 50 MiB
    // source still gets its 1 MiB thumbnail (PV-38 declares no size check).
    let (media, _api, _content) = harness(
        vec![resp(
            200,
            thumb_body("f-9", |body| {
                body["size"] = json!((50 * 1024 * 1024).to_string());
            }),
        )],
        MediaFake::scripts(vec![served(&payload)]),
    );
    assert_eq!(
        read_thumbnail(&media, "f-9")
            .await
            .expect("thumbnail of a large original")
            .bytes,
        payload
    );

    // Boundary: exactly the budget is accepted.
    let (media, _api, content) = harness(
        vec![resp(200, thumb_body("f-9", |_| {}))],
        MediaFake::scripts(vec![ranged(
            &format!("bytes 0-{}/{}", THUMB_BUDGET - 1, THUMB_BUDGET),
            &payload,
            THUMB_BUDGET - payload.len() as u64,
        )]),
    );
    assert_eq!(
        read_thumbnail(&media, "f-9").await.expect("budget").mime,
        "image/png"
    );
    assert_eq!(content.pulled(), THUMB_BUDGET);
}

#[tokio::test]
async fn unknown_entry_is_not_found() {
    let not_found = || {
        harness(
            vec![resp(
                404,
                json!({"error": "file_not_found", "error_description": "no such entry"}),
            )],
            MediaFake::scripts(vec![served(&png_body())]),
        )
    };
    // PV-04: a 404 detail read is `DriveNotFound`; the entry id is the
    // segment that was asked for.
    let (media, api, content) = not_found();
    assert_eq!(
        read_image(&media, "f-x").await.unwrap_err(),
        DomainError::DriveNotFound
    );
    assert_eq!(api.requests()[0].segments, vec!["f-x".to_owned()]);
    assert!(
        content.calls().is_empty(),
        "a missing entry never reaches the content plane"
    );

    let (media, api, content) = not_found();
    assert_eq!(
        read_thumbnail(&media, "f-x").await.unwrap_err(),
        DomainError::DriveNotFound
    );
    assert_eq!(api.requests()[0].segments, vec!["f-x".to_owned()]);
    assert!(content.calls().is_empty());
}

#[tokio::test]
async fn large_thumbnail_requests_size_large_and_uses_thumbnail_link() {
    use mypikpak_core::playback::ports::MediaContent;

    let payload = png_body();
    let (media, api, content) = harness(
        vec![resp(200, thumb_body("f-heic", |_| {}))],
        MediaFake::scripts(vec![served(&payload)]),
    );
    let got = media
        .large_thumbnail("acc", &mypikpak_domain::playback::EntryId("f-heic".into()))
        .await
        .expect("large thumbnail read");
    assert_eq!(got.mime, "image/png");
    assert_eq!(got.bytes, payload);
    let requests = api.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].path_and_query(),
        "/drive/v1/files/f-heic?thumbnail_size=SIZE_LARGE"
    );
    assert_eq!(content.urls(), vec![THUMB_URL.to_owned()]);
}

#[tokio::test]
async fn large_thumbnail_missing_link_refreshes_once_then_preview_unsupported() {
    use mypikpak_core::playback::ports::MediaContent;

    // R58-D: no thumbnail_link even after one DRV-04 refresh is a distinct,
    // non-transient code — never the generic unreadable source.
    let missing = thumb_body("f-raw", |body| {
        media_common::drop(body, "thumbnail_link");
    });
    let (media, api, content) = harness(
        vec![resp(200, missing.clone()), resp(200, missing)],
        MediaFake::scripts(vec![]),
    );
    let err = media
        .large_thumbnail("acc", &mypikpak_domain::playback::EntryId("f-raw".into()))
        .await
        .unwrap_err();
    assert_eq!(err, DomainError::PreviewUnsupported);
    assert_eq!(api.requests().len(), 2, "exactly one refresh is attempted");
    assert!(
        content.calls().is_empty(),
        "a missing link never falls back to the original image"
    );

    // The small-thumbnail read keeps the old unreadable class and no refresh.
    let (media, api, _content) = harness(
        vec![resp(
            200,
            thumb_body("f-raw", |body| {
                media_common::drop(body, "thumbnail_link");
            }),
        )],
        MediaFake::scripts(vec![]),
    );
    assert_eq!(
        read_thumbnail(&media, "f-raw").await.unwrap_err(),
        DomainError::SourceUnreadable
    );
    assert_eq!(api.requests().len(), 1);
}

#[tokio::test]
async fn large_thumbnail_generated_during_refresh_is_used() {
    use mypikpak_core::playback::ports::MediaContent;

    let payload = png_body();
    let (media, api, content) = harness(
        vec![
            resp(
                200,
                thumb_body("f-raw", |body| {
                    media_common::drop(body, "thumbnail_link");
                }),
            ),
            resp(200, thumb_body("f-raw", |_| {})),
        ],
        MediaFake::scripts(vec![served(&payload)]),
    );
    let got = media
        .large_thumbnail("acc", &mypikpak_domain::playback::EntryId("f-raw".into()))
        .await
        .expect("refreshed large thumbnail");
    assert_eq!(got.mime, "image/png");
    assert_eq!(got.bytes, payload);
    assert_eq!(api.requests().len(), 2);
    assert_eq!(content.urls(), vec![THUMB_URL.to_owned()]);
}
