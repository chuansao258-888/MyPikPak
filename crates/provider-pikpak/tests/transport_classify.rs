#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_domain::{
    error::DomainError,
    http::{ErrorSignal, HttpClass, classify_http},
};
use mypikpak_provider_pikpak::transport::classify::{self, ErrorPolicy};
use serde_json::json;

fn api(signal: &ErrorSignal) -> DomainError {
    classify::map_signal(signal, false, ErrorPolicy::Api)
}

#[test]
fn transport_classify_reads_every_reason_field() {
    let base = || ErrorSignal {
        status: 400,
        ..ErrorSignal::default()
    };
    let signals = [
        ErrorSignal {
            code: Some("phrase_not_exists_in_share".into()),
            ..base()
        },
        ErrorSignal {
            error: Some("phrase_not_exists_in_share".into()),
            ..base()
        },
        ErrorSignal {
            description: Some("phrase_not_exists_in_share".into()),
            ..base()
        },
        ErrorSignal {
            details: vec!["phrase_not_exists_in_share".into()],
            ..base()
        },
    ];
    for signal in signals {
        assert_eq!(api(&signal), DomainError::DriveNotFound, "{signal:?}");
    }

    let bodies = [
        (400, json!({"error": "phrase_not_exists_in_share"})),
        (400, json!({"error_description": "file_not_found"})),
        (400, json!({"message": "phrase_not_exists_in_share"})),
        (400, json!({"details": [{"detail": "file_not_found"}]})),
        (
            400,
            json!({"data": {"error_description": "phrase_not_exists_in_share"}}),
        ),
    ];
    for (status, body) in bodies {
        let signal = classify::signal_from_body(status, &body);
        assert_eq!(api(&signal), DomainError::DriveNotFound, "{body}");
    }

    for body in [
        json!({"error_code": "captcha_invalid"}),
        json!({"details": [{"detail": "captcha required"}]}),
        json!({"data": {"message": "captcha required"}}),
    ] {
        let signal = classify::signal_from_body(400, &body);
        assert_eq!(classify_http(&signal, false), HttpClass::Captcha, "{body}");
    }

    for body in [
        json!({"error": "unauthenticated"}),
        json!({"error_code": "UNAUTHENTICATED"}),
        json!({"error_description": "unauthenticated token"}),
        json!({"message": "UNAUTHENTICATED"}),
        json!({"details": [{"detail": "unauthenticated"}]}),
        json!({"data": {"error_code": "UNAUTHENTICATED"}}),
    ] {
        let signal = classify::signal_from_body(403, &body);
        assert_eq!(api(&signal), DomainError::AuthExpired, "{body}");
    }
}

#[test]
fn transport_classify_captcha_behind_plain_description() {
    let body = json!({
        "error": "captcha_invalid",
        "error_description": "Verification failed, please try again"
    });
    let signal = classify::signal_from_body(400, &body);
    assert_eq!(classify_http(&signal, false), HttpClass::Captcha);
    assert!(classify::is_captcha(&signal));
    assert!(mypikpak_provider_pikpak::auth::captcha::looks_like_captcha_error(&body));
    assert_eq!(api(&signal), DomainError::InvalidInput);
    assert_eq!(
        classify::map_signal(&signal, false, ErrorPolicy::Login),
        DomainError::AuthDenied
    );
}

#[test]
fn classify_2xx_body_captcha_stays_success() {
    for status in [200u16, 201, 204, 206] {
        for body in [
            json!({"error": "captcha_invalid"}),
            json!({"error_description": "captcha token refreshed"}),
            json!({"details": [{"detail": "captcha required"}]}),
            json!({"data": {"message": "captcha verified"}}),
        ] {
            let signal = classify::signal_from_body(status, &body);
            assert_eq!(
                classify_http(&signal, false),
                if status == 206 {
                    HttpClass::PartialContent
                } else {
                    HttpClass::Success
                },
                "{status} {body}"
            );
            assert!(classify::is_success(&signal), "{status} {body}");
        }
    }
    // The body-only helper still spots the beta.4 shape without a status.
    assert!(classify::looks_like_captcha_body(&json!({
        "error": "captcha_invalid",
        "error_description": "Verification failed, please try again"
    })));
}

#[test]
fn write_5xx_with_unauthenticated_or_unzip_code_stays_mutation_unknown() {
    for status in [408u16, 500, 501, 502, 503, 504, 505, 509, 510, 599] {
        for body in [
            json!({}),
            json!({"error": "unauthenticated"}),
            json!({"error_code": "unauthenticated"}),
            json!({"error": "unzip_password_required"}),
            json!({"error": "unzip_password_wrong"}),
            json!({"error": "captcha_invalid"}),
        ] {
            let signal = classify::signal_from_body(status, &body);
            assert_eq!(
                classify::map_signal(&signal, true, ErrorPolicy::Api),
                DomainError::MutationUnknown,
                "write {status} {body}"
            );
        }
    }
    // Reads keep the body-code checks for the same statuses.
    let unauthenticated = classify::signal_from_body(500, &json!({"error": "unauthenticated"}));
    assert_eq!(api(&unauthenticated), DomainError::AuthExpired);
    let unzip = classify::signal_from_body(500, &json!({"error": "unzip_password_required"}));
    assert_eq!(api(&unzip), DomainError::ArchivePasswordRequired);
}

#[test]
fn map_signal_pv04_pv17_table() {
    let read_cases: Vec<(u16, serde_json::Value, DomainError)> = vec![
        (
            400,
            json!({"error": "unzip_password_required"}),
            DomainError::ArchivePasswordRequired,
        ),
        (
            403,
            json!({"error": "unzip_password_wrong"}),
            DomainError::ArchivePasswordIncorrect,
        ),
        (401, json!({}), DomainError::AuthExpired),
        (
            400,
            json!({"error": "unauthenticated"}),
            DomainError::AuthExpired,
        ),
        (
            403,
            json!({"error": "forbidden"}),
            DomainError::PermissionDenied,
        ),
        (
            400,
            json!({"error_description": "Entry is already in recycler"}),
            DomainError::DriveNotFound,
        ),
        (404, json!({}), DomainError::DriveNotFound),
        (
            400,
            json!({"error": "file_not_found"}),
            DomainError::DriveNotFound,
        ),
        (
            400,
            json!({"error": "phrase_not_exists_in_share"}),
            DomainError::DriveNotFound,
        ),
        (429, json!({}), DomainError::RateLimited),
        (500, json!({}), DomainError::NetworkFailed),
        (502, json!({}), DomainError::NetworkFailed),
        (503, json!({}), DomainError::NetworkFailed),
        (504, json!({}), DomainError::NetworkFailed),
        (509, json!({}), DomainError::NetworkFailed),
        (501, json!({}), DomainError::DriveInvalidResponse),
        (505, json!({}), DomainError::DriveInvalidResponse),
        (510, json!({}), DomainError::DriveInvalidResponse),
        (408, json!({}), DomainError::InvalidInput),
        (
            400,
            json!({"error": "file_space_not_enough"}),
            DomainError::UploadLimitExceeded,
        ),
        (
            400,
            json!({"error": "invalid_argument"}),
            DomainError::InvalidInput,
        ),
        (302, json!({}), DomainError::DriveInvalidResponse),
    ];
    for (status, body, expected) in read_cases {
        let signal = classify::signal_from_body(status, &body);
        assert_eq!(api(&signal), expected, "read {status} {body}");
    }

    let write_definite: Vec<(u16, serde_json::Value, DomainError)> = vec![
        (
            400,
            json!({"error": "unzip_password_required"}),
            DomainError::ArchivePasswordRequired,
        ),
        (401, json!({}), DomainError::AuthExpired),
        (403, json!({}), DomainError::PermissionDenied),
        (404, json!({}), DomainError::DriveNotFound),
        (429, json!({}), DomainError::RateLimited),
        (
            400,
            json!({"error": "file_space_not_enough"}),
            DomainError::UploadLimitExceeded,
        ),
        (
            400,
            json!({"error": "invalid_argument"}),
            DomainError::InvalidInput,
        ),
    ];
    for (status, body, expected) in write_definite {
        let signal = classify::signal_from_body(status, &body);
        assert_eq!(
            classify::map_signal(&signal, true, ErrorPolicy::Api),
            expected,
            "write {status} {body}"
        );
    }

    let login_cases: &[(u16, DomainError)] = &[
        (429, DomainError::RateLimited),
        (500, DomainError::NetworkFailed),
        (502, DomainError::NetworkFailed),
        (503, DomainError::NetworkFailed),
        (504, DomainError::NetworkFailed),
        (509, DomainError::NetworkFailed),
        (599, DomainError::NetworkFailed),
        (408, DomainError::AuthDenied),
        (400, DomainError::AuthDenied),
        (401, DomainError::AuthDenied),
        (403, DomainError::AuthDenied),
        (404, DomainError::AuthDenied),
        (425, DomainError::AuthDenied),
    ];
    for &(status, expected) in login_cases {
        let signal = classify::signal_from_body(status, &json!({}));
        assert_eq!(
            classify::map_signal(&signal, false, ErrorPolicy::Login),
            expected,
            "login {status}"
        );
    }

    let refresh_cases: &[(u16, DomainError)] = &[
        (429, DomainError::RateLimited),
        (408, DomainError::NetworkFailed),
        (425, DomainError::NetworkFailed),
        (500, DomainError::NetworkFailed),
        (501, DomainError::NetworkFailed),
        (502, DomainError::NetworkFailed),
        (503, DomainError::NetworkFailed),
        (504, DomainError::NetworkFailed),
        (509, DomainError::NetworkFailed),
        (599, DomainError::NetworkFailed),
        (400, DomainError::AuthExpired),
        (401, DomainError::AuthExpired),
        (403, DomainError::AuthExpired),
    ];
    for &(status, expected) in refresh_cases {
        let signal = classify::signal_from_body(status, &json!({}));
        assert_eq!(
            classify::map_signal(&signal, false, ErrorPolicy::Refresh),
            expected,
            "refresh {status}"
        );
    }

    let device_cases: &[(u16, DomainError)] = &[
        (429, DomainError::RateLimited),
        (500, DomainError::NetworkFailed),
        (501, DomainError::NetworkFailed),
        (509, DomainError::NetworkFailed),
        (599, DomainError::NetworkFailed),
        (408, DomainError::LaunchFailed),
        (400, DomainError::LaunchFailed),
        (401, DomainError::LaunchFailed),
        (403, DomainError::LaunchFailed),
        (404, DomainError::LaunchFailed),
        (425, DomainError::LaunchFailed),
    ];
    for &(status, expected) in device_cases {
        let signal = classify::signal_from_body(status, &json!({}));
        assert_eq!(
            classify::map_signal(&signal, false, ErrorPolicy::DeviceStart),
            expected,
            "device start {status}"
        );
    }

    for &(policy, expected) in &[
        (ErrorPolicy::AuthDenied, DomainError::AuthDenied),
        (ErrorPolicy::LaunchFailed, DomainError::LaunchFailed),
        (ErrorPolicy::NetworkFailed, DomainError::NetworkFailed),
    ] {
        for status in [400u16, 401, 403, 404, 408, 425, 429, 500, 502, 599] {
            let signal = classify::signal_from_body(status, &json!({}));
            assert_eq!(
                classify::map_signal(&signal, false, policy),
                expected,
                "{policy:?} {status}"
            );
        }
    }
}

#[test]
fn retry_policy_read_repeats_pv09_table() {
    for status in 400u16..=600 {
        let expected = matches!(status, 429 | 500 | 502 | 503 | 504 | 509);
        assert_eq!(
            classify::read_repeats(status),
            expected,
            "read_repeats {status}"
        );
    }
    for status in [
        0u16, 100, 199, 200, 201, 206, 299, 300, 304, 399, 401, 408, 425, 501, 505, 599,
    ] {
        let expected = matches!(status, 500 | 502 | 503 | 504 | 509);
        assert_eq!(
            classify::read_repeats(status),
            expected,
            "read_repeats {status}"
        );
    }
}

#[test]
fn numeric_error_codes_are_not_special_cased() {
    // 1001/1005/1006/601 are the official client's local PC-download task
    // dedupe codes, not server responses: an API answer carrying them must
    // classify through the status/code table like any other number.
    for code in [1001, 1005, 1006, 601, 1002] {
        let body = json!({"error": "invalid_argument", "error_code": code, "error_description": "server detail"});
        let signal = classify::signal_from_body(400, &body);
        assert!(
            signal
                .details
                .iter()
                .any(|detail| detail == &format!("error_code:{code}")),
            "error_code marker kept for {code}: {:?}",
            signal.details
        );
        assert_eq!(
            classify::map_signal(&signal, false, ErrorPolicy::Api),
            DomainError::InvalidInput,
            "read path error_code {code}"
        );
        assert_eq!(
            classify::map_signal(&signal, true, ErrorPolicy::Api),
            DomainError::InvalidInput,
            "write path error_code {code}"
        );
    }
    let no_code = classify::signal_from_body(400, &json!({"error": "invalid_argument"}));
    assert_eq!(
        classify::map_signal(&no_code, true, ErrorPolicy::Api),
        DomainError::InvalidInput
    );
}
