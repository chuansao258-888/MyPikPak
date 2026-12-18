#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_provider_pikpak::wire::{decode_page, next_token};
use mypikpak_provider_pikpak::{ApiHost, ApiRequest, SecretText};
use serde_json::json;

#[test]
fn empty_and_null_page_tokens_are_end_of_page_and_null_files_are_empty() {
    assert_eq!(
        next_token(&decode_page(&json!({"files":null,"next_page_token":""})).unwrap()),
        None
    );
    assert_eq!(
        next_token(&decode_page(&json!({"files":null,"next_page_token":null})).unwrap()),
        None
    );
    assert_eq!(decode_page(&json!({"files":null})).unwrap().files, None);
    assert_eq!(decode_page(&json!({})).unwrap().files, None);
}

#[test]
fn opaque_tokens_are_preserved_without_encoding_in_wire_values() {
    let page = decode_page(&json!({"files":[],"next_page_token":"a+b/= %中文"})).unwrap();
    assert_eq!(next_token(&page).as_deref(), Some("a+b/= %中文"));
}

#[test]
fn request_keeps_raw_values_and_encodes_once_for_transport() {
    let request = ApiRequest {
        method: "GET".into(),
        host: ApiHost::Drive,
        path: "/drive/v1/files/a+b".into(),
        segments: vec![],
        query: vec![("page_token".into(), "a+b/=%中文".into())],
        headers: vec![("x-test".into(), SecretText::new("secret"))],
        body: None,
    };
    assert_eq!(request.query[0].1, "a+b/=%中文");
    assert_eq!(
        request.path_and_query(),
        "/drive/v1/files/a+b?page_token=a%2Bb%2F%3D%25%E4%B8%AD%E6%96%87"
    );
}

#[test]
fn path_pchar_keeps_colon_and_encodes_an_id_as_one_segment() {
    let mut request = ApiRequest {
        method: "GET".into(),
        host: ApiHost::Drive,
        path: "/drive/v1/files:batchMove".into(),
        segments: vec![],
        query: vec![],
        headers: vec![],
        body: None,
    };
    request.push_segment("a/b?c#d%e 空");
    assert_eq!(
        request.path_and_query(),
        "/drive/v1/files:batchMove/a%2Fb%3Fc%23d%25e%20%E7%A9%BA"
    );
}

#[test]
fn push_segment_has_no_special_byte() {
    // PV1-18: segments are stored raw; no byte value (including U+001F) is
    // treated as a path separator or escape.
    let mut request = ApiRequest {
        method: "GET".into(),
        host: ApiHost::Drive,
        path: "/drive/v1/files".into(),
        segments: vec![],
        query: vec![],
        headers: vec![],
        body: None,
    };
    request.push_segment("unit\u{1f}sep/slash");
    assert_eq!(request.segments, vec!["unit\u{1f}sep/slash".to_string()]);
    assert_eq!(
        request.path_and_query(),
        "/drive/v1/files/unit%1Fsep%2Fslash"
    );
}
