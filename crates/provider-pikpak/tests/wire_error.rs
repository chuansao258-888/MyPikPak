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
}

#[test]
fn maps_status_and_code_without_leaking_description_in_debug() {
    assert_eq!(
        map_error(&WireError {
            status: 401,
            code: None,
            description: Some("secret".into())
        }),
        DomainError::AuthExpired
    );
    assert_eq!(
        map_error(&WireError {
            status: 403,
            code: None,
            description: None
        }),
        DomainError::PermissionDenied
    );
    assert_eq!(
        map_error(&WireError {
            status: 404,
            code: Some("file_not_found".into()),
            description: None
        }),
        DomainError::DriveNotFound
    );
    assert_eq!(
        map_error(&WireError {
            status: 400,
            code: None,
            description: Some("Entry is already in recycler".into()),
        }),
        DomainError::DriveNotFound
    );
    assert_eq!(
        map_error(&WireError {
            status: 429,
            code: None,
            description: None,
        }),
        DomainError::RateLimited
    );
    for status in [500, 502, 503, 504, 509] {
        assert_eq!(
            map_error(&WireError {
                status,
                code: None,
                description: None
            }),
            DomainError::NetworkFailed
        );
    }
    assert_eq!(
        map_error(&WireError {
            status: 400,
            code: Some("file_space_not_enough".into()),
            description: None
        }),
        DomainError::UploadLimitExceeded
    );
    assert!(
        !format!(
            "{:?}",
            WireError {
                status: 400,
                code: None,
                description: Some("secret".into())
            }
        )
        .contains("secret")
    );
}
