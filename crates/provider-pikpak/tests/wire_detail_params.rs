#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_provider_pikpak::wire::decode_detail;
use serde_json::json;

#[test]
fn decode_detail_parses_params_platform_and_url_when_present() {
    let payload = json!({
        "id": "file-1",
        "name": "sample.mkv",
        "kind": "drive#file",
        "mime_type": "video/x-matroska",
        "size": "2048",
        "created_time": "2026-11-01T10:00:00Z",
        "modified_time": "2026-11-02T12:30:00Z",
        "params": {
            "platform": "cloud-download",
            "url": "magnet:?xt=urn:btih:0123456789abcdef"
        }
    });
    let detail = decode_detail(&payload).expect("detail decodes");
    assert_eq!(detail.add_source.as_deref(), Some("cloud-download"));
    assert_eq!(
        detail.source_link.as_deref(),
        Some("magnet:?xt=urn:btih:0123456789abcdef")
    );
    // Debug formatting must redact source_link so user resource links never leak to logs.
    let debug_str = format!("{detail:?}");
    assert!(!debug_str.contains("0123456789abcdef"));
    assert!(debug_str.contains("[REDACTED]"));
}

#[test]
fn decode_detail_omits_absent_or_blank_params() {
    let absent = json!({
        "id": "file-2",
        "name": "plain.txt",
        "kind": "drive#file"
    });
    let d1 = decode_detail(&absent).expect("absent params decodes");
    assert_eq!(d1.add_source, None);
    assert_eq!(d1.source_link, None);

    let blank = json!({
        "id": "file-3",
        "name": "blank.txt",
        "kind": "drive#file",
        "params": {
            "platform": "   ",
            "url": ""
        }
    });
    let d2 = decode_detail(&blank).expect("blank params decodes");
    assert_eq!(d2.add_source, None);
    assert_eq!(d2.source_link, None);
}
