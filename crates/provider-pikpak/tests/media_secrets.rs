#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! P-6b redaction and independence guarantees (PV-12, PV-20, M8-R32): the
//! content plane is header-free, signed links never render, and concurrent
//! reads share no state.

mod common;
mod media_common;
mod tcommon;

use common::resp;
use media_common::{
    ENTRY_SIZE, IMAGE_BUDGET, LINK_MARKERS, MIRROR_URL, MediaFake, MediaScript, THUMB_BUDGET,
    THUMB_URL, harness, image_body, jpeg_body, keyed_media, png_body, read_image, read_thumbnail,
    served, served_full, status, thumb_body,
};
use mypikpak_provider_pikpak::{
    ApiHost, ApiResponse,
    wire::{decode_file, links},
};
use serde_json::json;
use tcommon::{ContentCall, OCTET_URL};

#[tokio::test]
async fn content_requests_carry_no_account_headers() {
    let payload = png_body();
    let (media, api, content) = harness(
        vec![resp(200, image_body("f-1", |_| {}))],
        MediaFake::scripts(vec![served_full(&payload)]),
    );
    let before = api.count();
    read_image(&media, "f-1").await.expect("image read");
    assert_eq!(
        api.count(),
        before + 1,
        "PV-20: the byte read adds no API request of any kind"
    );
    assert_eq!(
        content.calls(),
        vec![ContentCall {
            url: OCTET_URL.to_owned(),
            offset: 0,
            max_len: IMAGE_BUDGET
        }],
        "the content port receives only the link and the requested window"
    );

    let (media, api, content) = harness(
        vec![resp(200, thumb_body("f-9", |_| {}))],
        MediaFake::scripts(vec![served(&payload)]),
    );
    read_thumbnail(&media, "f-9").await.expect("thumbnail read");
    let requests = api.requests();
    assert_eq!(requests.len(), 1);
    for request in requests {
        assert_eq!(request.host, ApiHost::Drive);
        let names: Vec<&str> = request
            .headers
            .iter()
            .map(|(name, _value)| name.as_str())
            .collect();
        assert!(
            names.is_empty(),
            "PV-20: the adapter attaches no credential or identity to anything: {names:?}"
        );
    }
    assert_eq!(
        content.calls(),
        vec![ContentCall {
            url: THUMB_URL.to_owned(),
            offset: 0,
            max_len: THUMB_BUDGET
        }]
    );
}

#[tokio::test]
async fn links_never_in_debug_or_errors() {
    let oversized = image_body("f-1", |body| {
        body["size"] = json!((IMAGE_BUDGET + 1).to_string());
    });
    let bad_link = image_body("f-1", |body| {
        media_common::drop(body, "web_content_link");
        body["links"]["application/octet-stream"]["url"] =
            json!("http://cdn.example/p?token=OCTET-SECRET");
    });
    let unknown_magic = image_body("f-1", |_| {});
    let expired_first = image_body("f-1", |_| {});
    let expired_second = image_body("f-1", |body| {
        body["links"]["application/octet-stream"]["url"] = json!(MIRROR_URL);
    });
    let no_thumbnail = image_body("f-1", |_| {});
    // (label, API answers, content answers, thumbnail read instead of image)
    let cases: Vec<(&str, Vec<ApiResponse>, Vec<MediaScript>, bool)> = vec![
        (
            "declared size over budget",
            vec![resp(200, oversized)],
            vec![],
            false,
        ),
        ("link not https", vec![resp(200, bad_link)], vec![], false),
        (
            "unknown magic",
            vec![resp(200, unknown_magic)],
            vec![served_full(&media_common::junk_body())],
            false,
        ),
        (
            "expired twice",
            vec![resp(200, expired_first), resp(200, expired_second)],
            vec![status(403), status(404)],
            false,
        ),
        (
            "missing thumbnail link",
            vec![resp(200, no_thumbnail)],
            vec![],
            true,
        ),
        // A provider error description never travels into the domain error.
        (
            "entry not found",
            vec![resp(
                404,
                json!({"error": "file_not_found", "error_description": format!("gone: {OCTET_URL}")}),
            )],
            vec![],
            false,
        ),
    ];
    for (label, responses, scripts, thumbnail) in cases {
        let (media, api, _content) = harness(responses, MediaFake::scripts(scripts));
        let error = if thumbnail {
            read_thumbnail(&media, "f-1").await
        } else {
            read_image(&media, "f-1").await
        }
        .expect_err(&format!("{label}: the read must fail"));
        let rendered = format!("{error:?} {:?}", api.requests());
        for marker in LINK_MARKERS {
            assert!(
                !rendered.contains(marker),
                "{label}: link material rendered: {rendered}"
            );
        }
    }

    // The types that carry the links redact them (PV-12), and a successful
    // read hands over bytes only.
    let body = image_body("f-1", |body| {
        body["thumbnail_link"] = json!(THUMB_URL);
    });
    let download = links::parse_download(&body).expect("synthetic download wire");
    let file = decode_file(&body).expect("synthetic file wire");
    let (media, _api, _content) = harness(
        vec![resp(200, image_body("f-1", |_| {}))],
        MediaFake::scripts(vec![served_full(&png_body())]),
    );
    let bytes = read_image(&media, "f-1").await.expect("image read");
    for rendered in [
        format!("{download:?}"),
        format!("{file:?}"),
        format!("{bytes:?}"),
    ] {
        for marker in LINK_MARKERS {
            assert!(
                !rendered.contains(marker),
                "link material rendered: {rendered}"
            );
        }
    }
}

#[tokio::test]
async fn concurrent_reads_are_independent() {
    let png = png_body();
    let jpeg = jpeg_body();
    let second = image_body("f-2", |body| {
        body["mime_type"] = json!("image/jpeg");
        body["name"] = json!("photo.jpg");
        body["links"]["application/octet-stream"]["url"] = json!(MIRROR_URL);
    });
    // Both reads must be in flight at once: the fake blocks until the pair
    // arrives, so a shared or serialized read path cannot pass this.
    let (media, api, content) = keyed_media(
        vec![
            (
                "f-1",
                image_body("f-1", |_| {}),
                OCTET_URL,
                served_full(&png),
            ),
            ("f-2", second, MIRROR_URL, served_full(&jpeg)),
        ],
        2,
    );
    let (first, other) = tokio::join!(read_image(&media, "f-1"), read_image(&media, "f-2"));
    let first = first.expect("f-1 read");
    let other = other.expect("f-2 read");
    assert_eq!(first.mime, "image/png");
    assert_eq!(first.bytes.len(), ENTRY_SIZE as usize);
    assert!(first.bytes.starts_with(png.as_slice()));
    assert_eq!(other.mime, "image/jpeg");
    assert_eq!(other.bytes.len(), ENTRY_SIZE as usize);
    assert!(other.bytes.starts_with(jpeg.as_slice()));
    let requests = api.requests();
    assert_eq!(requests.len(), 2);
    let ids: Vec<&str> = requests.iter().map(|r| r.segments[0].as_str()).collect();
    assert_eq!(ids, vec!["f-1", "f-2"]);
    let urls = content.urls();
    assert_eq!(urls.len(), 2, "{urls:?}");
    assert!(urls.contains(&OCTET_URL.to_owned()), "{urls:?}");
    assert!(urls.contains(&MIRROR_URL.to_owned()), "{urls:?}");
    assert!(
        content
            .calls()
            .iter()
            .all(|call| call.offset == 0 && call.max_len == IMAGE_BUDGET)
    );
    assert_eq!(content.pulled(), ENTRY_SIZE * 2);
}
