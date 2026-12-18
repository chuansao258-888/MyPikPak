#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! P-6b image content (PV-37): link family, https rule and category gate.

mod common;
mod media_common;
mod tcommon;

use common::resp;
use media_common::{
    ENTRY_SIZE, IMAGE_BUDGET, MediaFake, MediaScript, harness, image_body, png_body, read_image,
    served_full,
};
use std::sync::{Arc, Mutex};

use mypikpak_core::playback::ports::MediaContent;
use mypikpak_domain::{error::DomainError, playback::EntryId};
use mypikpak_provider_pikpak::PikPakMediaContent;
use mypikpak_provider_pikpak::transport::{
    ContentBody, ContentBodyFuture, ContentFuture, ContentResponse, ContentTransport, SecretText,
};
use serde_json::{Value, json};
use tcommon::{ContentCall, MEDIA_URL, OCTET_URL, WEB_URL};

/// One successful DRV-04 answer plus the single scripted content answer.
fn one(body: Value, script: MediaScript) -> (media_common::Media, common::Fake, MediaFake) {
    harness(vec![resp(200, body)], MediaFake::scripts(vec![script]))
}

/// One successful DRV-04 answer and an explicit content script list, empty
/// where the rule forbids any download.
fn with(body: Value, content: MediaFake) -> (media_common::Media, common::Fake, MediaFake) {
    harness(vec![resp(200, body)], content)
}

#[tokio::test]
async fn image_streams_and_returns_sniffed_mime() {
    let payload = png_body();
    let (media, api, content) = one(image_body("f-1", |_| {}), served_full(&payload));
    let got = read_image(&media, "f-1").await.expect("image read");
    assert_eq!(got.mime, "image/png");
    assert_eq!(
        got.bytes.len(),
        ENTRY_SIZE as usize,
        "the whole promised object is returned"
    );
    assert!(
        got.bytes.starts_with(payload.as_slice()),
        "the served magic is intact"
    );
    let requests = api.requests();
    assert_eq!(requests.len(), 1, "PV-37: one DRV-04 read per image");
    let request = &requests[0];
    assert_eq!(request.method, "GET");
    assert_eq!(request.path, "/drive/v1/files");
    assert_eq!(
        request.segments,
        vec!["f-1".to_owned()],
        "DRV-04 addresses the entry id as its own segment"
    );
    assert_eq!(request.path_and_query(), "/drive/v1/files/f-1?usage=ALL");
    assert_eq!(
        request.query,
        vec![("usage".to_owned(), "ALL".to_owned())],
        "TRN-01: usage=ALL is the only query"
    );
    assert_eq!(request.body, None);
    assert_eq!(
        content.calls(),
        vec![ContentCall {
            url: OCTET_URL.to_owned(),
            offset: 0,
            max_len: IMAGE_BUDGET
        }],
        "PV-37: a streaming read from 0 capped at the image budget"
    );
    assert_eq!(content.pulled(), ENTRY_SIZE);
}

#[tokio::test]
async fn image_uses_octet_stream_then_web_content_link() {
    let payload = png_body();
    // Both families present: the octet-stream link wins.
    let (media, _api, content) = one(image_body("f-1", |_| {}), served_full(&payload));
    read_image(&media, "f-1").await.expect("octet-stream read");
    assert_eq!(content.urls(), vec![OCTET_URL.to_owned()]);

    // No `links` object: `web_content_link` is the fallback.
    let (media, _api, content) = one(
        image_body("f-1", |body| {
            body["links"] = json!({});
        }),
        served_full(&payload),
    );
    read_image(&media, "f-1")
        .await
        .expect("web content link read");
    assert_eq!(content.urls(), vec![WEB_URL.to_owned()]);
}

#[tokio::test]
async fn image_never_uses_medias() {
    let payload = png_body();
    // `medias[]` is present in the same answer and is still not the source.
    let (media, _api, content) = one(image_body("f-1", |_| {}), served_full(&payload));
    read_image(&media, "f-1").await.expect("image read");
    assert_eq!(content.calls().len(), 1);
    assert_eq!(content.calls()[0].url, OCTET_URL);
    assert_ne!(content.calls()[0].url, MEDIA_URL);

    // Only `medias` left: no download at all, because a transcoded stream is
    // not the original file (PV-19).
    let (media, _api, content) = with(
        image_body("f-1", |body| {
            body["links"] = json!({});
            media_common::drop(body, "web_content_link");
        }),
        MediaFake::scripts(vec![]),
    );
    assert_eq!(
        read_image(&media, "f-1").await.unwrap_err(),
        DomainError::DriveInvalidResponse
    );
    assert!(
        content.calls().is_empty(),
        "PV-19: medias[] is never downloaded"
    );
}

#[tokio::test]
async fn image_rejects_non_https_or_userinfo() {
    let rejected = [
        ("plain http", "http://cdn.example/p?token=x"),
        ("userinfo", "https://user:pw@cdn.example/p"),
        ("empty userinfo", "https://@cdn.example/p"),
        ("no scheme", "cdn.example/p"),
        ("host only", "https://"),
        ("empty link", ""),
    ];
    for (label, url) in rejected {
        let (media, api, content) = with(
            image_body("f-1", |body| {
                body["links"]["application/octet-stream"]["url"] = json!(url);
                media_common::drop(body, "web_content_link");
            }),
            MediaFake::scripts(vec![served_full(&png_body())]),
        );
        assert_eq!(
            read_image(&media, "f-1").await.unwrap_err(),
            DomainError::DriveInvalidResponse,
            "{label}"
        );
        assert!(
            content.calls().is_empty(),
            "{label}: PV-20 refuses the link"
        );
        assert_eq!(api.requests().len(), 1, "{label}");
    }
}

#[tokio::test]
async fn image_of_non_image_category_downloads_nothing() {
    let cases = [
        (
            "video",
            json!("video/mp4"),
            json!("clip.mp4"),
            json!("drive#file"),
        ),
        (
            "audio",
            json!("audio/mpeg"),
            json!("song.mp3"),
            json!("drive#file"),
        ),
        (
            "doc",
            json!("application/pdf"),
            json!("p.pdf"),
            json!("drive#file"),
        ),
        (
            "archive",
            json!("application/zip"),
            json!("a.zip"),
            json!("drive#file"),
        ),
        ("folder", json!(""), json!("pics"), json!("drive#folder")),
    ];
    for (label, mime, name, kind) in cases {
        let (media, api, content) = with(
            image_body("f-1", |body| {
                body["mime_type"] = mime.clone();
                body["name"] = name.clone();
                body["kind"] = kind.clone();
            }),
            MediaFake::scripts(vec![served_full(&png_body())]),
        );
        assert_eq!(
            read_image(&media, "f-1").await.unwrap_err(),
            DomainError::InvalidInput,
            "{label}"
        );
        assert!(
            content.calls().is_empty(),
            "PV-37: {label} is refused without a single downloaded byte"
        );
        assert_eq!(api.requests().len(), 1, "{label}");
    }
}

#[tokio::test]
async fn image_sniffs_svg_avif_and_ico_originals() {
    // R58-D: WebView2-native formats keep the original bytes; the mime is
    // sniffed from the head, so an SVG is served as image/svg+xml.
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        (
            "svg_xml_prolog",
            b"<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_vec(),
            "image/svg+xml",
        ),
        (
            "svg_bare",
            b"  <svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_vec(),
            "image/svg+xml",
        ),
        (
            "avif",
            b"\x00\x00\x00\x18ftypavif\x00\x00\x00\x00mif1miaf".to_vec(),
            "image/avif",
        ),
        (
            "avif_sequence",
            b"\x00\x00\x00\x14ftypavis\x00\x00\x00\x00msf1".to_vec(),
            "image/avif",
        ),
        (
            "ico",
            b"\x00\x00\x01\x00\x01\x00\x10\x10\x00\x00".to_vec(),
            "image/x-icon",
        ),
    ];
    for (label, payload, mime) in cases {
        let (media, _api, _content) = one(image_body("f-1", |_| {}), served_full(&payload));
        let got = read_image(&media, "f-1")
            .await
            .unwrap_or_else(|err| panic!("{label}: {err:?}"));
        assert_eq!(got.mime, mime, "{label}");
        assert!(got.bytes.starts_with(&payload), "{label}");
    }

    // An ftyp box without an AVIF brand is still refused.
    let (media, _api, _content) = one(
        image_body("f-1", |_| {}),
        served_full(b"\x00\x00\x00\x18ftypheic\x00\x00\x00\x00mif1"),
    );
    assert_eq!(
        read_image(&media, "f-1").await.unwrap_err(),
        DomainError::SourceUnreadable
    );
}

struct SliceBody(Option<Vec<u8>>);
impl ContentBody for SliceBody {
    fn next<'a>(&'a mut self, _max_len: usize) -> ContentBodyFuture<'a> {
        Box::pin(async move { Ok(self.0.take().map(Into::into)) })
    }
}

struct RangedFake {
    data: Vec<u8>,
    ignore_range: bool,
    override_total: Option<(u64, u64)>,
    calls: Mutex<Vec<(u64, u64)>>,
}

impl RangedFake {
    fn new(data: Vec<u8>) -> Self {
        Self {
            data,
            ignore_range: false,
            override_total: None,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn with_ignore_range(mut self) -> Self {
        self.ignore_range = true;
        self
    }

    fn with_override_total(mut self, slice_offset: u64, total: u64) -> Self {
        self.override_total = Some((slice_offset, total));
        self
    }
}

impl ContentTransport for RangedFake {
    fn get_range<'a>(
        &'a self,
        _url: &'a SecretText,
        offset: u64,
        max_len: u64,
    ) -> ContentFuture<'a> {
        Box::pin(async move {
            self.calls.lock().unwrap().push((offset, max_len));
            if self.ignore_range {
                return Ok(ContentResponse {
                    status: 200,
                    content_range: None,
                    content_length: Some(self.data.len() as u64),
                    body: Box::new(SliceBody(Some(self.data.clone()))),
                });
            }
            let start = offset as usize;
            let end = (offset + max_len).min(self.data.len() as u64) as usize;
            let slice = self.data[start..end].to_vec();
            let len = slice.len() as u64;
            let total = match self.override_total {
                Some((target_offset, total)) if target_offset == offset => total,
                _ => self.data.len() as u64,
            };
            Ok(ContentResponse {
                status: 206,
                content_range: Some(format!("bytes {}-{}/{}", offset, offset + len - 1, total)),
                content_length: Some(len),
                body: Box::new(SliceBody(Some(slice))),
            })
        })
    }
}

fn png_payload(size: usize) -> Vec<u8> {
    let mut payload = vec![0u8; size];
    payload[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    for (idx, byte) in payload[8..].iter_mut().enumerate() {
        *byte = ((idx * 31 + 7) & 0xFF) as u8;
    }
    payload
}

#[tokio::test]
async fn large_image_downloads_in_four_ranged_slices_and_falls_back_when_range_unsupported() {
    const TEN_MIB: usize = 10 * 1024 * 1024;
    let payload = png_payload(TEN_MIB);

    let body = image_body("f-10m", |b| {
        b["size"] = json!(TEN_MIB.to_string());
    });
    let api = common::Fake::ok(vec![resp(200, body.clone())]);
    let content = Arc::new(RangedFake::new(payload.clone()));
    let media = PikPakMediaContent::new(api, content.clone());
    let got = media
        .image("acct", &EntryId("f-10m".into()))
        .await
        .expect("10 MiB parallel read");
    assert_eq!(got.mime, "image/png");
    assert_eq!(got.bytes, payload);
    let calls = content.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 4);
    let slice_len = (TEN_MIB as u64) / 4;
    assert_eq!(
        calls,
        vec![
            (0, slice_len),
            (slice_len, slice_len),
            (slice_len * 2, slice_len),
            (slice_len * 3, slice_len),
        ]
    );

    // Fallback to one single request when the server ignores Range (200 without Content-Range).
    let api_fb = common::Fake::ok(vec![resp(200, body)]);
    let content_fb = Arc::new(RangedFake::new(payload.clone()).with_ignore_range());
    let media_fb = PikPakMediaContent::new(api_fb, content_fb.clone());
    let got_fb = media_fb
        .image("acct", &EntryId("f-10m".into()))
        .await
        .expect("fallback read");
    assert_eq!(got_fb.mime, "image/png");
    assert_eq!(got_fb.bytes, payload);
    let fb_calls = content_fb.calls.lock().unwrap().clone();
    assert_eq!(
        fb_calls.len(),
        2,
        "the range probe must not start peer bodies"
    );
    assert_eq!(fb_calls[0], (0, slice_len));
    assert_eq!(fb_calls.last().copied(), Some((0, IMAGE_BUDGET)));
}

#[tokio::test]
async fn parallel_image_declared_size_over_budget_downloads_nothing() {
    let body = image_body("f-over", |b| {
        b["size"] = json!((IMAGE_BUDGET + 1).to_string());
    });
    let api = common::Fake::ok(vec![resp(200, body)]);
    let content = Arc::new(RangedFake::new(Vec::new()));
    let media = PikPakMediaContent::new(api, content.clone());
    assert_eq!(
        media
            .image("acct", &EntryId("f-over".into()))
            .await
            .unwrap_err(),
        DomainError::SourceUnreadable
    );
    assert!(
        content.calls.lock().unwrap().is_empty(),
        "R60-M2: declared size > IMAGE_BUDGET refuses before any content call"
    );
}

#[tokio::test]
async fn parallel_image_short_body_is_source_mismatch() {
    const TEN_MIB: usize = 10 * 1024 * 1024;
    let payload = png_payload(TEN_MIB - 1);
    let body = image_body("f-short", |b| {
        b["size"] = json!(TEN_MIB.to_string());
    });
    let api = common::Fake::ok(vec![resp(200, body)]);
    let content = Arc::new(RangedFake::new(payload));
    let media = PikPakMediaContent::new(api, content);
    assert_eq!(
        media
            .image("acct", &EntryId("f-short".into()))
            .await
            .unwrap_err(),
        DomainError::TransferSourceMismatch
    );
}

#[tokio::test]
async fn parallel_image_slice_total_mismatch_is_source_mismatch() {
    const TEN_MIB: usize = 10 * 1024 * 1024;
    let payload = png_payload(TEN_MIB);
    let body = image_body("f-total", |b| {
        b["size"] = json!(TEN_MIB.to_string());
    });
    let slice_len = (TEN_MIB as u64) / 4;
    let api = common::Fake::ok(vec![resp(200, body)]);
    let content =
        Arc::new(RangedFake::new(payload).with_override_total(slice_len * 2, (TEN_MIB - 1) as u64));
    let media = PikPakMediaContent::new(api, content);
    assert_eq!(
        media
            .image("acct", &EntryId("f-total".into()))
            .await
            .unwrap_err(),
        DomainError::TransferSourceMismatch
    );
}
