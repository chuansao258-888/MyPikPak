#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod tcommon;

use common::{query_value, timed};
use mypikpak_core::transfers::ports::TransferRemote;
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    time::parse_rfc3339_utc_ms,
    transfers::{DownloadSourceKind, DownloadSourceToken},
};
use serde_json::{Value, json};
use tcommon::{
    ContentFake, FixedClock, OCTET_URL, WEB_URL, content206, downloader, downloader_at, drv04_file,
    file_row, folder_body, page_body, resolve,
};

const FILE_SIZE: u64 = 4_096;

fn file_fake() -> ContentFake {
    ContentFake::make(vec![])
}

#[tokio::test]
async fn resolve_prefers_octet_stream_link() {
    let (dl, api, content) = downloader(
        vec![drv04_file(|_| {})],
        ContentFake::scripts(vec![content206(Some("bytes 0-99/4096"), 100)]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    assert_eq!(source.kind, DownloadSourceKind::File);
    assert_eq!(source.name, "a.bin");
    assert_eq!(source.size_bytes, Some(FILE_SIZE));
    let request = &api.requests()[0];
    assert_eq!(request.method, "GET");
    assert_eq!(request.path, "/drive/v1/files");
    assert_eq!(request.segments, vec!["f-1".to_owned()]);
    assert_eq!(
        query_value(request, "usage"),
        Some("ALL"),
        "PV-19: resolve must request usage=ALL"
    );
    let token = source.token.clone().unwrap();
    let stream = tcommon::opened(timed(dl.open_stream(&tcommon::account(), &token, 0, 100)).await);
    assert_eq!(stream.end, 100);
    assert_eq!(
        content.calls()[0].url,
        OCTET_URL,
        "PV-19: the octet-stream link wins over web_content_link and medias"
    );
}

#[tokio::test]
async fn resolve_falls_back_to_web_content_link() {
    let body = drv04_file(|value| {
        value.as_object_mut().unwrap().remove("links");
    });
    let (dl, _api, content) = downloader(
        vec![body],
        ContentFake::scripts(vec![content206(Some("bytes 0-99/4096"), 100)]),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    let stream = tcommon::opened(timed(dl.open_stream(&tcommon::account(), &token, 0, 100)).await);
    assert_eq!(stream.start, 0);
    assert_eq!(content.calls()[0].url, WEB_URL);
}

#[tokio::test]
async fn resolve_never_uses_medias() {
    // Only `medias` carries a link: the adapter must refuse, not fall
    // back to the transcoded stream (PV-19).
    let body = drv04_file(|value| {
        value.as_object_mut().unwrap().remove("links");
        value["web_content_link"] = json!("");
    });
    let (dl, _api, content) = downloader(vec![body], file_fake());
    let error = resolve(&dl, "f-1").await.unwrap_err();
    assert_eq!(error, DomainError::DriveInvalidResponse);
    assert!(content.calls().is_empty());
}

#[tokio::test]
async fn resolve_folder_has_no_token() {
    let (dl, _api, _content) = downloader(vec![folder_body("fld-1", "photos")], file_fake());
    let source = resolve(&dl, "fld-1").await.unwrap();
    assert_eq!(source.kind, DownloadSourceKind::Folder);
    assert_eq!(source.name, "photos");
    assert!(
        source.token.is_none(),
        "PV-19: folders carry no link handle"
    );
    assert!(source.size_bytes.is_none());
    assert_eq!(source.identity, "folder:fld-1");
}

#[tokio::test]
async fn resolve_expiry_default_and_parsed() {
    // Parsed: the link's own `expire` becomes the absolute deadline.
    let (dl, _api, _content) = downloader(vec![drv04_file(|_| {})], file_fake());
    let source = resolve(&dl, "f-1").await.unwrap();
    assert_eq!(
        source.expires_at_ms,
        parse_rfc3339_utc_ms(Some("2026-11-01T00:10:00Z")).unwrap() as u64
    );
    // Default: a missing `expire` registers 10 minutes.
    let body = drv04_file(|value| {
        value["links"]["application/octet-stream"]
            .as_object_mut()
            .unwrap()
            .remove("expire");
    });
    let (dl, _api, _content) = downloader(vec![body], file_fake());
    let source = resolve(&dl, "f-1").await.unwrap();
    assert_eq!(source.expires_at_ms, tcommon::NOW + 600_000);
    // Unparseable `expire` also falls back to the registered default.
    let body = drv04_file(|value| {
        value["links"]["application/octet-stream"]["expire"] = json!("later");
    });
    let (dl, _api, _content) = downloader(vec![body], file_fake());
    let source = resolve(&dl, "f-1").await.unwrap();
    assert_eq!(source.expires_at_ms, tcommon::NOW + 600_000);
}

#[tokio::test]
async fn resolve_expiry_uses_the_clock_bases() {
    // PV-29: `expires_at_ms = now_ms + max(0, expire_unix − unix_ms)`;
    // the unix instant is never compared against the monotonic base.
    let now_ms = 500_000_u64;
    let unix_ms = 1_764_000_000_000_u64;
    let expire = parse_rfc3339_utc_ms(Some("2026-11-01T00:10:00Z")).unwrap() as u64;
    let (dl, _api, _content) = downloader_at(
        vec![drv04_file(|_| {})],
        file_fake(),
        FixedClock::skewed(now_ms, unix_ms),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    assert_eq!(source.expires_at_ms, now_ms + (expire - unix_ms));

    // A link whose unix expiry is already past expires immediately on
    // the monotonic base — never a negative wrap.
    let past = drv04_file(|value| {
        value["links"]["application/octet-stream"]["expire"] = json!("2025-01-01T00:00:00Z");
    });
    let (dl, _api, _content) =
        downloader_at(vec![past], file_fake(), FixedClock::skewed(now_ms, unix_ms));
    let source = resolve(&dl, "f-1").await.unwrap();
    assert_eq!(source.expires_at_ms, now_ms);

    // The 10-minute default also lives on the `now_ms` base.
    let no_expire = drv04_file(|value| {
        value["links"]["application/octet-stream"]
            .as_object_mut()
            .unwrap()
            .remove("expire");
    });
    let (dl, _api, _content) = downloader_at(
        vec![no_expire],
        file_fake(),
        FixedClock::skewed(now_ms, unix_ms),
    );
    let source = resolve(&dl, "f-1").await.unwrap();
    assert_eq!(source.expires_at_ms, now_ms + 600_000);
}

#[tokio::test]
async fn resolve_identity_rules() {
    type IdentityCase = (&'static str, fn(&mut Value), String);
    let cases: Vec<IdentityCase> = vec![
        (
            "gcid wins over hash",
            |body| {
                body.as_object_mut()
                    .unwrap()
                    .insert("params".to_owned(), json!({"gcid": "G1"}));
                body.as_object_mut()
                    .unwrap()
                    .insert("hash".to_owned(), json!("H1"));
            },
            "G1:4096".to_owned(),
        ),
        (
            "hash when gcid is missing",
            |body| {
                body.as_object_mut()
                    .unwrap()
                    .insert("params".to_owned(), json!({}));
                body.as_object_mut()
                    .unwrap()
                    .insert("hash".to_owned(), json!("H1"));
            },
            "H1:4096".to_owned(),
        ),
        (
            "id + size + modified_time when both are missing",
            |body| {
                body.as_object_mut()
                    .unwrap()
                    .insert("params".to_owned(), json!(null));
                body.as_object_mut()
                    .unwrap()
                    .insert("hash".to_owned(), json!(""));
            },
            "f-1:4096:2026-11-01T00:00:00Z".to_owned(),
        ),
        (
            "missing size reads as 0",
            |body| {
                body.as_object_mut().unwrap().remove("size");
                body.as_object_mut()
                    .unwrap()
                    .insert("params".to_owned(), json!({"gcid": "G1"}));
            },
            "G1:0".to_owned(),
        ),
    ];
    for (label, mutate, expected) in cases {
        let body = {
            let mut value = drv04_file(|_| {});
            mutate(&mut value);
            value
        };
        let (dl, _api, _content) = downloader(vec![body], file_fake());
        let source = resolve(&dl, "f-1")
            .await
            .unwrap_or_else(|error| panic!("{label}: resolve failed with {error:?}"));
        assert_eq!(source.identity, expected, "{label}");
    }
}

#[tokio::test]
async fn resolve_rejects_non_https_or_userinfo_links() {
    for (label, url) in [
        ("http scheme", "http://cdn.example/p?token=X".to_owned()),
        ("userinfo", "https://user:pass@cdn.example/p".to_owned()),
        ("empty host", "https:///path".to_owned()),
    ] {
        let body = drv04_file(|value| {
            value["links"]["application/octet-stream"]["url"] = json!(url);
            value.as_object_mut().unwrap().remove("web_content_link");
        });
        let (dl, _api, _content) = downloader(vec![body], file_fake());
        let error = resolve(&dl, "f-1").await.unwrap_err();
        assert_eq!(error, DomainError::DriveInvalidResponse, "{label}");
    }
    // The same link without userinfo/https problems resolves fine.
    let (dl, _api, _content) = downloader(vec![drv04_file(|_| {})], file_fake());
    assert!(resolve(&dl, "f-1").await.is_ok());
}

#[tokio::test]
async fn token_handle_contains_no_link() {
    let (dl, _api, _content) = downloader(vec![drv04_file(|_| {})], file_fake());
    let source = resolve(&dl, "f-1").await.unwrap();
    let token = source.token.clone().unwrap();
    for marker in ["cdn", "OCTET-SECRET", "https", "token="] {
        assert!(
            !token.0.contains(marker),
            "PV-19: the handle must not carry link material, found {marker:?}"
        );
    }
    assert_eq!(token.0, "handle-0");
    // The core token type prints redacted regardless of content.
    let rendered = format!("{token:?}");
    assert!(!rendered.contains("handle-0"));
}

#[tokio::test]
async fn token_map_is_bounded() {
    // PV-19: the handle map is capped at 4096; the oldest handle is
    // evicted first and its later open fails closed.
    let bodies = (0..4_097).map(|_| drv04_file(|_| {})).collect();
    let (dl, _api, content) = downloader(bodies, file_fake());
    let mut first = None;
    let mut last = None;
    for index in 0..4_097 {
        let source = resolve(&dl, "f-1").await.unwrap();
        if index == 0 {
            first = Some(source.token.clone().unwrap());
        }
        last = source.token;
    }
    assert_eq!(dl.handle_count(), 4_096);
    let error = timed(dl.open_stream(&tcommon::account(), &first.unwrap(), 0, 100)).await;
    assert_eq!(tcommon::open_err(error), DomainError::TransferSourceExpired);
    assert!(
        content.calls().is_empty(),
        "the evicted handle never reaches the link host"
    );
    assert_eq!(last.unwrap().0, "handle-4096");
}

#[tokio::test]
async fn unknown_handle_maps_to_expired() {
    // An unknown (never-issued or evicted) token must fail closed
    // without touching the link host, telling core to re-resolve.
    let (dl, _api, content) = downloader(vec![], file_fake());
    let token = DownloadSourceToken("ghost".to_owned());
    let error =
        tcommon::open_err(timed(dl.open_stream(&tcommon::account(), &token, 0, 1024)).await);
    assert_eq!(error, DomainError::TransferSourceExpired);
    assert!(content.calls().is_empty());
}

#[tokio::test]
async fn folder_children_pages() {
    // PV-06/PV-19/DL-ENQ: folder downloads enumerate children through the
    // existing directory listing (500/page, opaque page token cursor).
    let first = page_body(
        vec![folder_body("c1", "one"), file_row("c2", "two.txt")],
        "T2",
    );
    let second = page_body(vec![file_row("c3", "three.txt")], "");
    let (dl, api, _content) = downloader(vec![first, second], file_fake());
    let page =
        timed(dl.list_folder_children(&tcommon::account(), &EntryId("fld-1".to_owned()), None))
            .await
            .unwrap();
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.next_cursor.as_deref(), Some("T2"));
    let request = &api.requests()[0];
    assert_eq!(query_value(request, "parent_id"), Some("fld-1"));
    assert_eq!(query_value(request, "limit"), Some("500"));
    assert!(query_value(request, "page_token").is_none());
    let page = timed(dl.list_folder_children(
        &tcommon::account(),
        &EntryId("fld-1".to_owned()),
        Some("T2"),
    ))
    .await
    .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].entry.id, EntryId("c3".to_owned()));
    assert_eq!(page.next_cursor, None);
    let request = &api.requests()[1];
    assert_eq!(query_value(request, "page_token"), Some("T2"));
}
