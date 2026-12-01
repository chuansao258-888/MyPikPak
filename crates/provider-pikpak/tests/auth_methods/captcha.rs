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
