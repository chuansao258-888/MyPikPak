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

use common::resp;
use media_common::{MediaFake, full, harness, ranged, read_text, status, text_body};
use mypikpak_core::playback::TEXT_MAX_BYTES;
use mypikpak_domain::error::DomainError;
use tcommon::ContentCall;

#[tokio::test]
async fn ranged_text_read_sends_exact_range_and_marks_exact_limit_complete() {
    let budget = TEXT_MAX_BYTES as u64;
    let script = ranged(
        &format!("bytes 0-{}/{budget}", budget - 1),
        b"hello",
        budget - 5,
    );
    let (media, _api, content) = harness(
        vec![resp(200, text_body("t-1", "notes.txt", budget))],
        MediaFake::scripts(vec![script]),
    );
    let read = read_text(&media, "t-1").await.expect("text");
    assert_eq!(read.bytes.len(), TEXT_MAX_BYTES);
    assert!(!read.truncated, "exactly 2 MiB is complete");
    assert_eq!(
        content.calls(),
        vec![ContentCall {
            url: tcommon::OCTET_URL.to_owned(),
            offset: 0,
            max_len: budget,
        }],
        "ContentTransport produces Range: bytes=0-2097151"
    );
}

#[tokio::test]
async fn ranged_text_read_marks_larger_object_truncated() {
    let budget = TEXT_MAX_BYTES as u64;
    let total = budget + 7;
    let script = ranged(
        &format!("bytes 0-{}/{total}", budget - 1),
        b"hello",
        budget - 5,
    );
    let (media, _api, _content) = harness(
        vec![resp(200, text_body("t-1", "notes.log", total))],
        MediaFake::scripts(vec![script]),
    );
    assert!(read_text(&media, "t-1").await.expect("text").truncated);
}

#[tokio::test]
async fn full_200_response_is_truncated_client_side() {
    let budget = TEXT_MAX_BYTES as u64;
    let (media, _api, content) = harness(
        vec![resp(200, text_body("t-1", "notes.md", budget + 9))],
        MediaFake::scripts(vec![full(None, b"hello", budget + 9 - 5)]),
    );
    let read = read_text(&media, "t-1").await.expect("text");
    assert_eq!(read.bytes.len(), TEXT_MAX_BYTES);
    assert!(read.truncated);
    assert_eq!(content.pulled(), budget + 1);
}

#[tokio::test]
async fn transport_failure_maps_to_definite_domain_error() {
    let (media, _api, _content) = harness(
        vec![resp(200, text_body("t-1", "notes.txt", 5))],
        MediaFake::scripts(vec![status(503)]),
    );
    assert_eq!(
        read_text(&media, "t-1").await.unwrap_err(),
        DomainError::NetworkFailed
    );
}
