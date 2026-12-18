#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_domain::http::{
    ErrorSignal, HttpClass, classify_http, classify_http_with_retry_after,
};
use mypikpak_domain::ids::random_tag;
use mypikpak_domain::limits::{
    API_PAGE_DEFAULT_ITEMS, API_PAGE_SCAN_ITEMS, FOLDER_MAX_DEPTH, HTTP_REQUEST_TIMEOUT_MS,
    NAME_MAX_UTF16, SLOW_OPERATION_TIMEOUT_MS, SQL_IN_CHUNK_ROWS, THUMBNAIL_MAX_BYTES,
};
use mypikpak_domain::retry::{RetryPolicy, next_delay_ms, should_retry};

fn signal(
    status: u16,
    code: Option<&str>,
    error: Option<&str>,
    description: Option<&str>,
    details: &[&str],
) -> ErrorSignal {
    ErrorSignal {
        status,
        code: code.map(str::to_owned),
        error: error.map(str::to_owned),
        description: description.map(str::to_owned),
        details: details.iter().map(|value| (*value).to_owned()).collect(),
    }
}

#[test]
fn classify_http_reads_every_reason_field() {
    assert_eq!(
        classify_http(
            &signal(400, Some("captcha_invalid"), None, None, &[]),
            false
        ),
        HttpClass::Captcha
    );
    assert_eq!(
        classify_http(
            &signal(400, None, Some("captcha_invalid"), None, &[]),
            false
        ),
        HttpClass::Captcha
    );
    assert_eq!(
        classify_http(
            &signal(400, None, None, Some("Please solve the CAPTCHA"), &[]),
            false
        ),
        HttpClass::Captcha
    );
    assert_eq!(
        classify_http(
            &signal(400, None, None, Some("plain"), &["ok", "captcha required"]),
            false
        ),
        HttpClass::Captcha
    );
    assert_eq!(
        classify_http(
            &signal(403, None, None, Some("plain"), &["unauthenticated"]),
            false
        ),
        HttpClass::AuthExpired
    );
    assert_eq!(
        classify_http(&signal(401, None, None, None, &[]), false),
        HttpClass::AuthExpired
    );
    assert_eq!(
        classify_http(&signal(404, None, None, None, &[]), false),
        HttpClass::NotFound
    );
    assert_eq!(
        classify_http(&signal(400, None, None, Some("bad field"), &[]), false),
        HttpClass::InvalidInput
    );
    assert_eq!(
        classify_http(&signal(200, None, None, None, &[]), false),
        HttpClass::Success
    );
}

#[test]
fn classify_captcha_behind_plain_description() {
    // Mirror of provider-pikpak's detects_captcha_code_behind_plain_description.
    assert_eq!(
        classify_http(
            &signal(
                400,
                None,
                Some("captcha_invalid"),
                Some("Verification failed, please try again"),
                &[]
            ),
            false
        ),
        HttpClass::Captcha
    );
    assert_eq!(
        classify_http(
            &signal(400, None, Some("file_not_found"), Some("Not found"), &[]),
            false
        ),
        HttpClass::NotFound
    );
}

#[test]
fn classify_write_5xx_is_ambiguous() {
    for status in [408, 500, 501, 502, 503, 504, 509, 599] {
        assert_eq!(
            classify_http(&signal(status, None, None, None, &[]), true),
            HttpClass::AmbiguousWrite,
            "status {status} on write"
        );
    }
    assert_eq!(
        classify_http(&signal(503, None, None, None, &[]), false),
        HttpClass::Retryable {
            retry_after_ms: None
        }
    );
    assert_eq!(
        classify_http(&signal(501, None, None, None, &[]), false),
        HttpClass::ServerError
    );
}

#[test]
fn classify_429_rate_limited_with_retry_after() {
    let rate_limited = signal(429, None, None, None, &[]);
    assert_eq!(
        classify_http(&rate_limited, false),
        HttpClass::RateLimited {
            retry_after_ms: None
        }
    );
    assert_eq!(
        classify_http_with_retry_after(&rate_limited, false, Some(1_500)),
        HttpClass::RateLimited {
            retry_after_ms: Some(1_500)
        }
    );
    assert_eq!(
        classify_http_with_retry_after(&rate_limited, true, Some(1_500)),
        HttpClass::RateLimited {
            retry_after_ms: Some(1_500)
        }
    );
}

#[test]
fn classify_206_partial_content() {
    assert_eq!(
        classify_http(&signal(206, None, None, None, &[]), false),
        HttpClass::PartialContent
    );
    assert_eq!(
        classify_http(&signal(200, None, None, None, &[]), false),
        HttpClass::Success
    );
    assert_eq!(
        classify_http(&signal(304, None, None, None, &[]), false),
        HttpClass::NotModified
    );
    assert_eq!(
        classify_http(&signal(302, None, None, None, &[]), false),
        HttpClass::Redirect
    );
}

#[test]
fn next_delay_caps_and_honors_retry_after() {
    let policy = RetryPolicy {
        max_attempts: 4,
        initial_delay_ms: 100,
        max_delay_ms: 250,
        multiplier_x10: 20,
        jitter: false,
        honor_retry_after: true,
    };
    assert_eq!(next_delay_ms(&policy, 0, None), Some(100));
    assert_eq!(next_delay_ms(&policy, 1, None), Some(200));
    assert_eq!(next_delay_ms(&policy, 2, None), Some(250));
    assert_eq!(next_delay_ms(&policy, 3, None), None);
    assert_eq!(next_delay_ms(&policy, 1, Some(5_000)), Some(5_000));

    let ignoring = RetryPolicy {
        honor_retry_after: false,
        ..policy
    };
    assert_eq!(next_delay_ms(&ignoring, 1, Some(5_000)), Some(200));

    let single = RetryPolicy {
        max_attempts: 1,
        ..policy
    };
    assert_eq!(next_delay_ms(&single, 0, None), None);
}

#[test]
fn ambiguous_write_never_retries() {
    let ambiguous = HttpClass::AmbiguousWrite;
    assert!(!should_retry(&ambiguous, true));
    assert!(!should_retry(&ambiguous, false));
    assert!(should_retry(
        &HttpClass::Retryable {
            retry_after_ms: None
        },
        false
    ));
    assert!(!should_retry(
        &HttpClass::Retryable {
            retry_after_ms: None
        },
        true
    ));
    assert!(should_retry(
        &HttpClass::RateLimited {
            retry_after_ms: None
        },
        true
    ));
    assert!(!should_retry(&HttpClass::Captcha, true));
    assert!(!should_retry(&HttpClass::AuthExpired, false));
}

#[test]
fn random_tag_matches_legacy_format() {
    assert_eq!(random_tag(&[1, 2, 3], &["a", "b"]), "de5b85871df39a93");
    assert_eq!(random_tag(&[], &[]), "af63d24c8601db8e");
    assert_eq!(
        random_tag(b"seed-0001", &["account", "request", "key"]),
        "11557a9a1e954117"
    );

    let tag = random_tag(b"entropy", &["part"]);
    assert_eq!(tag.len(), 16);
    assert!(
        tag.bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    );
    assert_eq!(tag, random_tag(b"entropy", &["part"]));
    assert_ne!(tag, random_tag(b"other", &["part"]));
    assert_ne!(tag, random_tag(b"entropy", &["other"]));
}

#[test]
fn limits_have_unit_suffixes() {
    let constants: [(&str, u64); 8] = [
        ("API_PAGE_DEFAULT_ITEMS", u64::from(API_PAGE_DEFAULT_ITEMS)),
        ("API_PAGE_SCAN_ITEMS", u64::from(API_PAGE_SCAN_ITEMS)),
        ("SQL_IN_CHUNK_ROWS", SQL_IN_CHUNK_ROWS as u64),
        ("THUMBNAIL_MAX_BYTES", THUMBNAIL_MAX_BYTES),
        ("NAME_MAX_UTF16", NAME_MAX_UTF16 as u64),
        ("HTTP_REQUEST_TIMEOUT_MS", HTTP_REQUEST_TIMEOUT_MS),
        ("SLOW_OPERATION_TIMEOUT_MS", SLOW_OPERATION_TIMEOUT_MS),
        ("FOLDER_MAX_DEPTH", FOLDER_MAX_DEPTH as u64),
    ];
    let suffixes = ["_ITEMS", "_ROWS", "_BYTES", "_UTF16", "_MS", "_DEPTH"];
    for (name, value) in constants {
        assert!(
            suffixes.iter().any(|suffix| name.ends_with(suffix)),
            "{name} must carry a unit suffix"
        );
        assert!(value > 0, "{name} must be positive");
    }
}
