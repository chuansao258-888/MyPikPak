#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! P-6b content integrity (PV-40): the answer must cover a whole, consistent
//! object and no pull may exceed what the adapter asked for.

mod common;
mod media_common;
mod tcommon;

use common::resp;
use media_common::{
    ENTRY_SIZE, MediaFake, MediaScript, THUMB_BUDGET, full, harness, image_body, oversize,
    png_body, ranged, read_image, read_thumbnail, served_at, status, thumb_body,
};
use mypikpak_core::playback::ports::MediaBytes;
use mypikpak_domain::error::DomainError;
use serde_json::{Value, json};

/// One DRV-04 answer plus a single scripted content answer.
fn one(body: Value, script: MediaScript) -> (media_common::Media, common::Fake, MediaFake) {
    harness(vec![resp(200, body)], MediaFake::scripts(vec![script]))
}

async fn image_error(body: Value, script: MediaScript) -> (DomainError, u64) {
    let (media, _api, content) = one(body, script);
    let error = read_image(&media, "f-1")
        .await
        .expect_err("the read must fail");
    (error, content.pulled())
}

async fn image_ok(body: Value, script: MediaScript) -> (MediaBytes, u64) {
    let (media, _api, content) = one(body, script);
    let got = read_image(&media, "f-1")
        .await
        .expect("the read must succeed");
    (got, content.pulled())
}

#[tokio::test]
async fn image_partial_window_is_a_mismatch() {
    let payload = png_body();
    // PV-40: `last + 1` must equal `total`, or the picture is truncated. The
    // declared size equals the total in both rows, so only the window rule
    // can be failing.
    let rows = [
        ("window below total", format!("bytes 0-99/{ENTRY_SIZE}")),
        (
            "window above total",
            format!("bytes 0-{}/{}", ENTRY_SIZE * 2, ENTRY_SIZE),
        ),
    ];
    for (label, range) in rows {
        let (error, pulled) =
            image_error(image_body("f-1", |_| {}), ranged(&range, &payload, 0)).await;
        assert_eq!(error, DomainError::TransferSourceMismatch, "{label}");
        assert_eq!(pulled, 0, "{label}: refused before pulling");

        // The same promise on a thumbnail read: no declared size to compare,
        // but truncation is still refused.
        let (media, api, content) = one(thumb_body("f-9", |_| {}), ranged(&range, &payload, 0));
        assert_eq!(
            read_thumbnail(&media, "f-9").await.unwrap_err(),
            DomainError::TransferSourceMismatch,
            "{label} (thumbnail)"
        );
        assert_eq!(content.pulled(), 0, "{label} (thumbnail)");
        assert_eq!(
            api.requests().len(),
            1,
            "{label}: a mismatch never re-resolves the link"
        );
    }

    // A 206 without any `Content-Range` promises nothing usable.
    let (media, api, content) = one(image_body("f-1", |_| {}), status(206));
    assert_eq!(
        read_image(&media, "f-1").await.unwrap_err(),
        DomainError::TransferSourceMismatch
    );
    assert_eq!(content.calls().len(), 1);
    assert_eq!(content.pulled(), 0);
    assert_eq!(api.requests().len(), 1);
}

#[tokio::test]
async fn image_total_must_match_declared_size() {
    let payload = png_body();
    let mismatch = Err(DomainError::TransferSourceMismatch);
    let rows: Vec<(&str, Value, u64, Result<(), DomainError>)> = vec![
        ("equal", json!(ENTRY_SIZE.to_string()), ENTRY_SIZE, Ok(())),
        (
            "answer smaller",
            json!(ENTRY_SIZE.to_string()),
            ENTRY_SIZE / 2,
            mismatch,
        ),
        (
            "answer larger",
            json!(ENTRY_SIZE.to_string()),
            ENTRY_SIZE * 2,
            mismatch,
        ),
        // PV-02: a null field is the same as an absent one, so nothing is
        // compared and the answer's own total governs.
        ("size absent", Value::Null, ENTRY_SIZE / 2, Ok(())),
        ("size empty", json!(""), ENTRY_SIZE / 2, Ok(())),
        ("size as number", json!(ENTRY_SIZE), ENTRY_SIZE, Ok(())),
        // R59-B/R60-M1: `size` is parsed leniently (`wire/flex.rs u64_lenient`),
        // so an unparsable size counts as absent and the answer's own total governs.
        ("size unparsable", json!("not-a-number"), ENTRY_SIZE, Ok(())),
    ];
    for (label, size, answer_total, expected) in rows {
        let body = image_body("f-1", |body| body["size"] = size.clone());
        let script = served_at(answer_total, &payload);
        match expected {
            Ok(()) => {
                let (got, pulled) = image_ok(body, script).await;
                assert_eq!(got.mime, "image/png", "{label}");
                assert_eq!(got.bytes.len() as u64, answer_total, "{label}");
                assert_eq!(pulled, answer_total, "{label}");
            }
            Err(error) => {
                let (actual, pulled) = image_error(body, script).await;
                assert_eq!(actual, error, "{label}");
                assert_eq!(pulled, 0, "{label}: refused before pulling");
            }
        }
    }

    // A 200 whole-body answer follows the same rule through `content_length`.
    let (got, pulled) = image_ok(
        image_body("f-1", |_| {}),
        full(
            Some(ENTRY_SIZE),
            &payload,
            ENTRY_SIZE - payload.len() as u64,
        ),
    )
    .await;
    assert_eq!(got.bytes.len() as u64, ENTRY_SIZE);
    assert_eq!(pulled, ENTRY_SIZE);
    let (error, pulled) = image_error(
        image_body("f-1", |_| {}),
        full(Some(ENTRY_SIZE / 2), &payload, 0),
    )
    .await;
    assert_eq!(error, DomainError::TransferSourceMismatch);
    assert_eq!(pulled, 0);
}

#[tokio::test]
async fn image_oversized_chunk_is_rejected() {
    let payload = png_body();
    let whole = format!("bytes 0-{}/{}", ENTRY_SIZE - 1, ENTRY_SIZE);
    // One pull asked for 4096 and got 4160: past the promise (PV-40), even
    // though the `Content-Range` itself was consistent.
    let (media, api, content) = one(
        image_body("f-1", |_| {}),
        oversize(&whole, &payload, ENTRY_SIZE + 64 - payload.len() as u64, 64),
    );
    assert_eq!(
        read_image(&media, "f-1").await.unwrap_err(),
        DomainError::TransferSourceMismatch
    );
    assert_eq!(
        content.pulled(),
        ENTRY_SIZE + 64,
        "the oversized chunk is where the read stops"
    );
    assert_eq!(api.requests().len(), 1, "a mismatch is not re-resolved");

    // Chunked answers: the request shrinks as the window fills, and the second
    // answer overshoots its own `max` (2040 asked, 2048 served).
    let mut chunked = oversize(&whole, &payload, ENTRY_SIZE + 16 - payload.len() as u64, 8);
    chunked.chunk = Some(2048);
    let (media, _api, content) = one(image_body("f-1", |_| {}), chunked);
    assert_eq!(
        read_image(&media, "f-1").await.unwrap_err(),
        DomainError::TransferSourceMismatch
    );
    assert_eq!(content.pulled(), ENTRY_SIZE + 8);

    // At the registered budget the same overrun is the does-not-fit class.
    let (media, _api, content) = one(
        thumb_body("f-9", |_| {}),
        oversize(
            &format!("bytes 0-{}/{}", THUMB_BUDGET - 1, THUMB_BUDGET),
            &payload,
            THUMB_BUDGET + 32 - payload.len() as u64,
            32,
        ),
    );
    assert_eq!(
        read_thumbnail(&media, "f-9").await.unwrap_err(),
        DomainError::SourceUnreadable
    );
    assert_eq!(content.pulled(), THUMB_BUDGET + 32);
}
