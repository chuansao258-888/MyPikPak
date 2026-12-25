#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_domain::error::DomainError;
use mypikpak_provider_pikpak::wire::{WireError, error::parse, map_error};
use serde_json::json;

#[test]
fn parses_all_four_error_envelopes_with_precedence() {
    let cases = [
        json!({"error":"unauthenticated","error_code":16,"error_description":"" ,"error_details":[{"detail":"detail"}]}),
        json!({"error":"invalid_argument","error_description":"bad"}),
        json!({"error":"invalid_argument","error_description":"","message":"message","details":[{"detail":"details"}]}),
        json!({"error":"invalid_argument","error_description":"","error_details":[{"type_url":"x","value":"y"}],"message":"message"}),
    ];
    assert_eq!(parse(401, &cases[0]).description.as_deref(), Some("detail"));
    assert_eq!(parse(400, &cases[1]).description.as_deref(), Some("bad"));
    assert_eq!(
        parse(400, &cases[2]).description.as_deref(),
        Some("details")
    );
    assert_eq!(
        parse(400, &cases[3]).description.as_deref(),
        Some("message")
    );
    assert_eq!(parse(401, &cases[0]).error_code, Some(16));
    assert_eq!(
        parse(400, &json!({"error_code": "1001"})).error_code,
        Some(1001)
    );
    assert_eq!(parse(400, &json!({})).error_code, None);
}

#[test]
fn numeric_error_codes_are_not_special_cased() {
    // 1001/1005/1006/601 belong to the official client's local PC-download task
    // dedupe, not to a PikPak server response contract, so the shared
    // classifier keeps them on the status/code table.
    for error_code in [1001, 1005, 1006, 601, 1002] {
        assert_eq!(
            map_error(&WireError {
                status: 400,
                code: None,
                error_code: Some(error_code),
                description: None,
                retry_after_ms: None,
            }),
            DomainError::InvalidInput,
            "error_code {error_code}"
        );
    }
}

#[test]
fn maps_status_and_code_without_leaking_description_in_debug() {
    assert_eq!(
        map_error(&WireError {
            status: 401,
            code: None,
            error_code: None,
            description: Some("secret".into()),
            retry_after_ms: None,
        }),
        DomainError::AuthExpired
    );
    assert_eq!(
        map_error(&WireError {
            status: 403,
            code: None,
            error_code: None,
            description: None,
            retry_after_ms: None,
        }),
        DomainError::PermissionDenied
    );
    assert_eq!(
        map_error(&WireError {
            status: 404,
            code: Some("file_not_found".into()),
            error_code: None,
            description: None,
            retry_after_ms: None,
        }),
        DomainError::DriveNotFound
    );
    assert_eq!(
        map_error(&WireError {
            status: 400,
            code: None,
            error_code: None,
            description: Some("Entry is already in recycler".into()),
            retry_after_ms: None,
        }),
        DomainError::DriveNotFound
    );
    assert_eq!(
        map_error(&WireError {
            status: 429,
            code: None,
            error_code: None,
            description: None,
            retry_after_ms: None,
        }),
        DomainError::RateLimited
    );
    for status in [500, 502, 503, 504, 509] {
        assert_eq!(
            map_error(&WireError {
                status,
                code: None,
                error_code: None,
                description: None,
                retry_after_ms: None,
            }),
            DomainError::NetworkFailed
        );
    }
    assert_eq!(
        map_error(&WireError {
            status: 400,
            code: Some("file_space_not_enough".into()),
            error_code: None,
            description: None,
            retry_after_ms: None,
        }),
        DomainError::UploadLimitExceeded
    );
    assert!(
        !format!(
            "{:?}",
            WireError {
                status: 400,
                code: None,
                error_code: None,
                description: Some("secret".into()),
                retry_after_ms: None,
            }
        )
        .contains("secret")
    );
}
