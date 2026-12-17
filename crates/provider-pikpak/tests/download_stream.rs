#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod tcommon;

use common::timed;
use mypikpak_core::transfers::ports::TransferRemote;
use mypikpak_domain::{error::DomainError, transfers::DownloadSourceKind};
use mypikpak_provider_pikpak::TransportError;
use serde_json::json;
use tcommon::{
    ContentFake, OCTET_URL, account, content_status, content200, content206, content206_failing,
    downloader, drv04_file, open_err, opened, resolve,
};

fn file_body() -> serde_json::Value {
    drv04_file(|_| {})
}

#[tokio::test]
async fn open_stream_accepts_matching_206() {
    let (dl, _api, content) = downloader(
        vec![file_body()],
        ContentFake::scripts(vec![content206(Some("bytes 100-1099/4096"), 1000)]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    let stream = opened(timed(dl.open_stream(&account(), &token, 100, 1024)).await);
    assert_eq!((stream.start, stream.end, stream.total), (100, 1100, 4096));
    assert_eq!(stream.identity, "GCID-1:4096");
    assert_eq!(
        content.calls()[0],
        tcommon::fakes::ContentCall {
            url: OCTET_URL.to_owned(),
            offset: 100,
            max_len: 1024
        }
    );
    let mut chunks = stream.chunks;
    assert_eq!(
        timed(chunks.next_chunk(600)).await.unwrap().unwrap().len(),
        600
    );
    assert_eq!(
        timed(chunks.next_chunk(600)).await.unwrap().unwrap().len(),
        400
    );
    assert_eq!(timed(chunks.next_chunk(600)).await.unwrap(), None);
}

#[tokio::test]
async fn open_stream_rejects_wrong_content_range() {
    // PV-20: start and total must match the request; anything else is a
    // mismatch and the handle stays usable for a corrected retry.
    let cases = [
        ("wrong start", Some("bytes 101-1099/4096")),
        ("wrong total", Some("bytes 100-1099/4097")),
        ("missing header", None),
        ("unsatisfiable form", Some("bytes */4096")),
        ("garbage", Some("range 100 4096")),
    ];
    for (label, header) in cases {
        let (dl, _api, _content) = downloader(
            vec![file_body()],
            ContentFake::scripts(vec![
                content206(header, 1000),
                content206(Some("bytes 100-1099/4096"), 1000),
            ]),
        );
        let source = resolve(&dl, "f-1").await.unwrap();
        let token = source.token.clone().unwrap();
        let error = open_err(timed(dl.open_stream(&account(), &token, 100, 1024)).await);
        assert_eq!(error, DomainError::TransferSourceMismatch, "{label}");
        let stream = match timed(dl.open_stream(&account(), &token, 100, 1024)).await {
            Ok(stream) => stream,
            Err(error) => {
                panic!("{label}: the handle must survive a range mismatch, got {error:?}")
            }
        };
        assert_eq!(stream.start, 100);
    }
}

#[tokio::test]
async fn open_stream_200_only_for_full_body_at_zero() {
    // PV-28: a 200 answer is judged by `content_length` alone.
    // Usable: offset 0 with the whole file.
    let (dl, _api, _content) = downloader(
        vec![file_body()],
        ContentFake::scripts(vec![content200(Some(4096), 4096)]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    let stream = opened(timed(dl.open_stream(&account(), &token, 0, 4096)).await);
    assert_eq!((stream.start, stream.end, stream.total), (0, 4096, 4096));

    // Not usable: offset > 0.
    let (dl, _api, _content) = downloader(
        vec![file_body()],
        ContentFake::scripts(vec![content200(Some(4096), 4096)]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    let error = open_err(timed(dl.open_stream(&account(), &token, 100, 1024)).await);
    assert_eq!(error, DomainError::TransferSourceMismatch);

    // Not usable: a `content_length` that cannot prove the whole file.
    let (dl, _api, _content) = downloader(
        vec![file_body()],
        ContentFake::scripts(vec![content200(Some(2048), 2048)]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    let error = open_err(timed(dl.open_stream(&account(), &token, 0, 4096)).await);
    assert_eq!(error, DomainError::TransferSourceMismatch);

    // Not usable: no `content_length` at all.
    let (dl, _api, _content) = downloader(
        vec![file_body()],
        ContentFake::scripts(vec![content200(None, 4096)]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    let error = open_err(timed(dl.open_stream(&account(), &token, 0, 4096)).await);
    assert_eq!(error, DomainError::TransferSourceMismatch);
}

#[tokio::test]
async fn range_end_beyond_request_is_rejected() {
    // PV-28: `last + 1` must not exceed `offset + max_len`.
    let (dl, _api, _content) = downloader(
        vec![file_body()],
        ContentFake::scripts(vec![content206(Some("bytes 0-2047/4096"), 2048)]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    let error = open_err(timed(dl.open_stream(&account(), &token, 0, 1024)).await);
    assert_eq!(error, DomainError::TransferSourceMismatch);
}

#[tokio::test]
async fn open_stream_expired_link_statuses_drop_the_handle() {
    // PV-20: 416/403/404/410 burn the link; core re-resolves and a
    // second open with the same token never reaches the host again.
    for status in [416_u16, 403, 404, 410] {
        let (dl, _api, content) = downloader(
            vec![file_body()],
            ContentFake::scripts(vec![content_status(status)]),
        );
        let source = resolve(&dl, "f-1").await.unwrap();
        let token = source.token.clone().unwrap();
        let error = open_err(timed(dl.open_stream(&account(), &token, 0, 1024)).await);
        assert_eq!(error, DomainError::TransferSourceExpired, "status {status}");
        let error = open_err(timed(dl.open_stream(&account(), &token, 0, 1024)).await);
        assert_eq!(
            error,
            DomainError::TransferSourceExpired,
            "status {status}: the handle must be dropped"
        );
        assert_eq!(content.calls().len(), 1, "status {status}");
    }
}

#[tokio::test]
async fn open_stream_5xx_and_transport_error_are_network_failed() {
    // 5xx keeps the handle so the retry can succeed (PV-20).
    for status in [500_u16, 503] {
        let (dl, _api, _content) = downloader(
            vec![file_body()],
            ContentFake::scripts(vec![
                content_status(status),
                content206(Some("bytes 0-99/4096"), 100),
            ]),
        );
        let source = resolve(&dl, "f-1").await.unwrap();
        let token = source.token.clone().unwrap();
        let error = open_err(timed(dl.open_stream(&account(), &token, 0, 1024)).await);
        assert_eq!(error, DomainError::NetworkFailed, "status {status}");
        let stream = match timed(dl.open_stream(&account(), &token, 0, 1024)).await {
            Ok(stream) => stream,
            Err(error) => {
                panic!("status {status}: the handle must survive a 5xx, got {error:?}")
            }
        };
        assert_eq!(stream.start, 0);
    }
    // A transport error is also a transient network failure.
    let (dl, _api, _content) = downloader(
        vec![file_body()],
        ContentFake::make(vec![
            Err(TransportError),
            content206(Some("bytes 0-99/4096"), 100).ok(),
        ]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    assert_eq!(
        open_err(timed(dl.open_stream(&account(), &token, 0, 1024)).await),
        DomainError::NetworkFailed
    );
    assert!(
        timed(dl.open_stream(&account(), &token, 0, 1024))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn open_stream_429_is_rate_limited_and_keeps_the_handle() {
    let (dl, _api, _content) = downloader(
        vec![file_body()],
        ContentFake::scripts(vec![
            content_status(429),
            content206(Some("bytes 0-99/4096"), 100),
        ]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    assert_eq!(
        open_err(timed(dl.open_stream(&account(), &token, 0, 1024)).await),
        DomainError::RateLimited
    );
    assert!(
        timed(dl.open_stream(&account(), &token, 0, 1024))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn open_stream_sends_no_account_headers() {
    // PV-20: the link fetch runs on the separate content plane. The
    // port itself carries no header argument, and the drive API must
    // not see a single request during `open_stream`.
    let (dl, api, content) = downloader(
        vec![file_body()],
        ContentFake::scripts(vec![content206(Some("bytes 0-99/4096"), 100)]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    let api_calls_after_resolve = api.count();
    opened(timed(dl.open_stream(&account(), &token, 0, 1024)).await);
    assert_eq!(
        api.count(),
        api_calls_after_resolve,
        "PV-20: open_stream never touches the account-authenticated API"
    );
    assert_eq!(
        content.calls()[0],
        tcommon::fakes::ContentCall {
            url: OCTET_URL.to_owned(),
            offset: 0,
            max_len: 1024
        },
        "the content plane receives only the secret URL and the requested window"
    );
}

#[tokio::test]
async fn stream_is_lazy() {
    // PV-28: the scripted body is 128 MiB and never materialized; the
    // adapter may only draw bytes its reads actually asked for.
    let total: u64 = 128 * 1024 * 1024;
    let window: u64 = 4 * 1024 * 1024;
    let body = drv04_file(|value| {
        value["size"] = json!(total.to_string());
    });
    let header = format!("bytes 0-{}/{}", window - 1, total);
    let script = content206(Some(&header), total);
    let pulled = script.pull_counter();
    let (dl, _api, _content) = downloader(vec![body], ContentFake::scripts(vec![script]));
    let source = resolve(&dl, "f-1").await.unwrap();
    assert_eq!(source.kind, DownloadSourceKind::File);
    assert_eq!(source.size_bytes, Some(total));
    let token = source.token.clone().unwrap();
    // core requests whole segments: max_len here is 65 MiB, beyond the
    // promised window and far beyond what any read may draw eagerly.
    let stream = opened(timed(dl.open_stream(&account(), &token, 0, 65 * 1024 * 1024)).await);
    assert_eq!((stream.start, stream.end, stream.total), (0, window, total));
    assert_eq!(pulled.pulled(), 0, "opening a segment pulls no body bytes");
    let mut chunks = stream.chunks;
    let first = timed(chunks.next_chunk(1024 * 1024))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.len(), 1024 * 1024);
    let second = timed(chunks.next_chunk(1024 * 1024))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second.len(), 1024 * 1024);
    assert_eq!(
        pulled.pulled(),
        2 * 1024 * 1024,
        "two 1 MiB reads must draw exactly 2 MiB from a 128 MiB body"
    );
    // A read asking for 8 MiB inside a 2 MiB remainder is capped: the
    // adapter never pulls ahead of the promised window (+1 probe byte).
    let third = timed(chunks.next_chunk(8 * 1024 * 1024))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(third.len(), 2 * 1024 * 1024);
    assert!(
        pulled.pulled() <= window + 1,
        "the 128 MiB body must stay unmaterialized: pulled {}",
        pulled.pulled()
    );
}

#[tokio::test]
async fn short_body_is_network_failed() {
    // PV-28/PV5-08: a body that ends inside the promised window is the
    // retryable network class (a lost connection), never the terminal
    // mismatch. The stream stays finished and pulls nothing more.
    let script = content206(Some("bytes 100-1099/4096"), 600);
    let pulled = script.pull_counter();
    let (dl, _api, _content) = downloader(vec![file_body()], ContentFake::scripts(vec![script]));
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    let stream = opened(timed(dl.open_stream(&account(), &token, 100, 1024)).await);
    let mut chunks = stream.chunks;
    assert_eq!(
        timed(chunks.next_chunk(400)).await.unwrap().unwrap().len(),
        400
    );
    assert_eq!(
        timed(chunks.next_chunk(400)).await.unwrap().unwrap().len(),
        200
    );
    assert_eq!(
        timed(chunks.next_chunk(400)).await.unwrap_err(),
        DomainError::NetworkFailed
    );
    assert_eq!(
        timed(chunks.next_chunk(400)).await.unwrap_err(),
        DomainError::NetworkFailed,
        "the stream stays finished"
    );
    assert_eq!(pulled.pulled(), 600, "a finished stream pulls no more");
}

#[tokio::test]
async fn stream_error_is_network_failed_and_stops_pulling() {
    // PV5-08: a connection lost mid-download surfaces as the retryable
    // class with a sticky, non-pulling stream.
    let script = content206_failing(Some("bytes 0-4095/4096"), 4096, 1024);
    let pulled = script.pull_counter();
    let (dl, _api, _content) = downloader(vec![file_body()], ContentFake::scripts(vec![script]));
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    let stream = opened(timed(dl.open_stream(&account(), &token, 0, 4096)).await);
    let mut chunks = stream.chunks;
    assert_eq!(
        timed(chunks.next_chunk(1024)).await.unwrap().unwrap().len(),
        1024
    );
    assert_eq!(
        timed(chunks.next_chunk(1024)).await.unwrap_err(),
        DomainError::NetworkFailed,
        "the mid-stream connection loss is retryable"
    );
    assert_eq!(pulled.pulled(), 1024);
    assert_eq!(
        timed(chunks.next_chunk(1024)).await.unwrap_err(),
        DomainError::NetworkFailed
    );
    assert_eq!(
        pulled.pulled(),
        1024,
        "after the error the stream never pulls again"
    );
}

#[tokio::test]
async fn longer_body_is_cut_and_reported() {
    // PV-28: bytes past the promised window are cut (never delivered);
    // the overrun is reported on the next read.
    let (dl, _api, _content) = downloader(
        vec![file_body()],
        ContentFake::scripts(vec![content206(Some("bytes 100-1099/4096"), 1500)]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    let stream = opened(timed(dl.open_stream(&account(), &token, 100, 1024)).await);
    let mut chunks = stream.chunks;
    let delivered = timed(chunks.next_chunk(1500)).await.unwrap().unwrap();
    assert_eq!(delivered.len(), 1000, "the extra 500 bytes are cut");
    let error = timed(chunks.next_chunk(1500)).await.unwrap_err();
    assert_eq!(error, DomainError::TransferSourceMismatch);
}

#[tokio::test]
async fn dropping_the_stream_stops_pulling() {
    // PV-28: abandoning the DownloadStream must abandon the body.
    let script = content206(Some("bytes 0-4095/4096"), 4096);
    let pulled = script.pull_counter();
    let (dl, _api, _content) = downloader(vec![file_body()], ContentFake::scripts(vec![script]));
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    {
        let stream = opened(timed(dl.open_stream(&account(), &token, 0, 4096)).await);
        let mut chunks = stream.chunks;
        let chunk = timed(chunks.next_chunk(1024)).await.unwrap().unwrap();
        assert_eq!(chunk.len(), 1024);
        assert_eq!(pulled.pulled(), 1024);
    }
    assert_eq!(
        pulled.pulled(),
        1024,
        "after the drop nothing more is pulled"
    );
}
