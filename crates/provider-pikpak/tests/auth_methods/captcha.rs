use super::*;

// ---------------------------------------------------------------- CAP-01

#[tokio::test]
async fn cap01_url_response_opens_challenge_and_resumes() {
    let solver = RecordingSolver::new(true);
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/shield/captcha/init") {
                return ok(json!({"url": "https://challenge.example/c?k=v"}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        Some(solver.clone()),
    );
    let record = h
        .auth
        .sign_in_password("someone-else", "pw-sentinel")
        .await
        .unwrap();
    assert_eq!(record.account_scope, "user-1");

    // R7: the challenge page is opened with redirect_uri and state appended.
    let (opened, state) = solver.calls()[0].clone();
    assert!(opened.starts_with("https://challenge.example/c?k=v&redirect_uri="));
    assert!(opened.contains(&format!("&state={state}")));
    assert!(opened.contains("https%3A%2F%2Flocal.example.invalid%2Fauth"));
    // The original request resumes with the token extracted from the redirect.
    assert_eq!(
        h.http
            .header_where("/v1/auth/signin", "x-captcha-token")
            .as_deref(),
        Some("cap-tok-9")
    );
}

#[tokio::test]
async fn cap01_closed_challenge_fails_attempt() {
    let solver = RecordingSolver::new(false);
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/shield/captcha/init") {
                return ok(json!({"url": "https://challenge.example/c?k=v"}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        Some(solver),
    );
    assert_eq!(
        h.auth
            .sign_in_password("someone-else", "pw-sentinel")
            .await
            .err(),
        Some(DomainError::CaptchaCancelled)
    );
    // Nothing was attempted with a token that was never solved.
    assert_eq!(h.http.count_where("/v1/auth/signin"), 0);

    // Same semantics for the phone start.
    let solver = RecordingSolver::new(false);
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/shield/captcha/init") {
                return ok(json!({"url": "https://challenge.example/c?k=v"}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        Some(solver),
    );
    assert_eq!(
        h.auth
            .send_phone_code(&AttemptId("cap-b".into()), "+1005550100")
            .await
            .err(),
        Some(DomainError::CaptchaCancelled)
    );
    assert_eq!(h.http.count_where("/v1/auth/verification"), 0);
}

#[tokio::test]
async fn retry_policy_auth_password_captcha_resend() {
    // BE-R2 protocol parity: a captcha-class rejection invalidates the token
    // and re-sends the signin exactly once (2 attempts, no sleep); a second
    // captcha rejection is terminal AuthDenied.
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&attempts);
    let h = harness_with(
        move |url, body| {
            if url.ends_with("/v1/auth/signin") {
                if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                    return status_body(
                        400,
                        json!({"error": "captcha_invalid", "error_description": "solve captcha"}),
                    );
                }
                return ok(json!({"access_token": JWT, "refresh_token": "r1", "expires_in": 3600}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    let record = h
        .auth
        .sign_in_password("someone-else", "pw-sentinel")
        .await
        .unwrap();
    assert_eq!(record.account_scope, "user-1");
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert_eq!(h.http.count_where("/v1/auth/signin"), 2);
    assert_eq!(h.http.count_where("/v1/shield/captcha/init"), 2);

    let rejected = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&rejected);
    let h = harness_with(
        move |url, body| {
            if url.ends_with("/v1/auth/signin") {
                counter.fetch_add(1, Ordering::SeqCst);
                return status_body(
                    400,
                    json!({"error": "captcha_invalid", "error_description": "solve captcha"}),
                );
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    assert_eq!(
        h.auth
            .sign_in_password("someone-else", "pw-sentinel")
            .await
            .err(),
        Some(DomainError::AuthDenied)
    );
    assert_eq!(rejected.load(Ordering::SeqCst), 2);
    assert_eq!(h.http.count_where("/v1/auth/signin"), 2);
    assert_eq!(h.http.count_where("/v1/shield/captcha/init"), 2);
}

#[tokio::test]
async fn retry_policy_auth_verification_captcha_resend() {
    // BE-R2 protocol parity for the phone start: captcha rejection re-sends
    // exactly once; a second rejection is terminal AuthDenied.
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&attempts);
    let h = harness_with(
        move |url, body| {
            if url.ends_with("/v1/auth/verification") {
                if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                    return status_body(
                        400,
                        json!({"error": "captcha_invalid", "error_description": "solve captcha"}),
                    );
                }
                return ok(json!({"verification_id": "vid-1", "is_user": true}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    h.auth
        .send_phone_code(&AttemptId("cap-v".into()), "+1005550100")
        .await
        .unwrap();
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert_eq!(h.http.count_where("/v1/auth/verification"), 2);
    assert_eq!(h.http.count_where("/v1/shield/captcha/init"), 2);

    let rejected = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&rejected);
    let h = harness_with(
        move |url, body| {
            if url.ends_with("/v1/auth/verification") {
                counter.fetch_add(1, Ordering::SeqCst);
                return status_body(
                    400,
                    json!({"error": "captcha_invalid", "error_description": "solve captcha"}),
                );
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    assert_eq!(
        h.auth
            .send_phone_code(&AttemptId("cap-v2".into()), "+1005550100")
            .await
            .err(),
        Some(DomainError::AuthDenied)
    );
    assert_eq!(rejected.load(Ordering::SeqCst), 2);
    assert_eq!(h.http.count_where("/v1/auth/verification"), 2);
    assert_eq!(h.http.count_where("/v1/shield/captcha/init"), 2);
}
