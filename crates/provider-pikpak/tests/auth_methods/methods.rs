use super::*;

// ---------------------------------------------------------------- LGN-02

struct HandoffBrowser {
    callback: String,
    seen: StdMutex<Vec<(String, String)>>,
}

impl LoginBrowser for HandoffBrowser {
    fn open(&self, request: LoginBrowserRequest) -> PortFuture<'static, LoginBrowserEvent> {
        self.seen
            .lock()
            .unwrap()
            .push((request.authorization_url, request.attempt_id));
        let callback = self.callback.clone();
        Box::pin(async move { LoginBrowserEvent::Callback(callback) })
    }
    fn close<'a>(&'a self, _attempt_id: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn r11f_apple_facebook_load_web_login_page() {
    for provider in [OAuthProvider::Apple, OAuthProvider::Facebook] {
        let browser = Arc::new(HandoffBrowser {
            callback: format!(
                "https://local.example.invalid/auth?access_token={JWT}&refresh_token=r1"
            ),
            seen: StdMutex::new(vec![]),
        });
        let h = harness_with(provider_uri_respond, browser.clone(), None);
        let attempt = AttemptId(format!("web-{}", provider.provider_id()));
        let ticket = h
            .auth
            .begin_provider_login(&attempt, provider)
            .await
            .unwrap();
        assert!(h.http.calls_where("/v1/auth/provider/uri").is_empty());
        ticket.browser_return.await;
        assert_eq!(
            browser.seen.lock().unwrap()[0].0,
            "https://web.example.invalid"
        );
        assert_eq!(
            h.auth.verify_login(&attempt).await.unwrap().account_scope,
            "user-1"
        );
    }
}

#[tokio::test]
async fn r11f_native_loopback_handoff_completes_attempt() {
    let browser = Arc::new(HandoffBrowser {
        callback: format!(
            "https://local.example.invalid/auth?state=foreign&access_token={JWT}&refresh_token=r1&expires_in=120"
        ),
        seen: StdMutex::new(vec![]),
    });
    let h = harness_with(provider_uri_respond, browser, None);
    let attempt = AttemptId("handoff-tokens".into());
    let ticket = h
        .auth
        .begin_provider_login(&attempt, OAuthProvider::Apple)
        .await
        .unwrap();
    ticket.browser_return.await;
    let record = h.auth.verify_login(&attempt).await.unwrap();
    assert_eq!(record.account_scope, "user-1");
    assert_eq!(record.refresh_token, "r1");
    assert!(h.http.calls_where("/v1/auth/provider/token").is_empty());
}

#[tokio::test]
async fn r11f_web_handoff_ignores_foreign_state_but_keeps_redirect_fence() {
    for (url, succeeds) in [
        (
            format!(
                "https://local.example.invalid/auth/next?state=foreign&access_token={JWT}&refresh_token=r1"
            ),
            true,
        ),
        (
            format!(
                "https://evil.example.invalid/auth?state=foreign&access_token={JWT}&refresh_token=r1"
            ),
            false,
        ),
        (
            format!(
                "https://local.example.invalid/authentication?state=foreign&access_token={JWT}&refresh_token=r1"
            ),
            false,
        ),
    ] {
        let browser = Arc::new(HandoffBrowser {
            callback: url,
            seen: StdMutex::new(vec![]),
        });
        let h = harness_with(provider_uri_respond, browser, None);
        let attempt = AttemptId("handoff-fence".into());
        let ticket = h
            .auth
            .begin_provider_login(&attempt, OAuthProvider::Facebook)
            .await
            .unwrap();
        ticket.browser_return.await;
        assert_eq!(h.auth.verify_login(&attempt).await.is_ok(), succeeds);
    }
}

#[tokio::test]
async fn r11f_unclassified_code_is_not_exchanged() {
    let browser = Arc::new(HandoffBrowser {
        callback: "https://local.example.invalid/auth?state=foreign&code=synthetic".into(),
        seen: StdMutex::new(vec![]),
    });
    let h = harness_with(provider_uri_respond, browser, None);
    let attempt = AttemptId("handoff-code".into());
    let ticket = h
        .auth
        .begin_provider_login(&attempt, OAuthProvider::Apple)
        .await
        .unwrap();
    ticket.browser_return.await;
    assert_eq!(
        h.auth.verify_login(&attempt).await.err(),
        Some(DomainError::AuthDenied)
    );
    assert!(h.http.calls_where("/v1/auth/provider/token").is_empty());
}

#[tokio::test]
async fn r11f_google_keeps_direct_chain() {
    let browser = RecordingBrowser::new();
    let h = harness_with(
        provider_uri_respond,
        browser.clone() as Arc<dyn LoginBrowser>,
        None,
    );
    let attempt = AttemptId("lgn02-native".into());
    let ticket = h
        .auth
        .begin_provider_login(&attempt, OAuthProvider::Google)
        .await
        .unwrap();
    let uri_call = h.http.calls_where("/v1/auth/provider/uri").pop().unwrap();
    assert!(uri_call.1.contains("provider_id=google.com"));
    assert!(
        uri_call
            .1
            .contains("redirect_uri=https%3A%2F%2Flocal.example.invalid%2Fauth"),
        "Google must keep the live-verified native redirect: {}",
        uri_call.1
    );
    ticket.browser_return.await;
    let (primary, alt, provider, _) = browser.last();
    assert_eq!(primary, "https://local.example.invalid/auth");
    assert_eq!(alt.as_deref(), Some("https://web.example.invalid"));
    assert_eq!(provider, OAuthProvider::Google);
    h.auth.verify_login(&attempt).await.unwrap();
    let exchange = h.http.body_where("/v1/auth/provider/token").unwrap();
    assert_eq!(
        exchange["provider_redirect_uri"],
        "https://local.example.invalid/auth"
    );
}

#[tokio::test]
async fn lgn02_missing_web_origin_fails_clearly() {
    for provider in [OAuthProvider::Facebook, OAuthProvider::Apple] {
        let browser = RecordingBrowser::new();
        let h = harness_with_identity(
            provider_uri_respond,
            browser.clone() as Arc<dyn LoginBrowser>,
            None,
            identity_without_web_origin(),
        );
        let attempt = AttemptId(format!("lgn02-absent-{}", provider.provider_id()));
        let error = h
            .auth
            .begin_provider_login(&attempt, provider)
            .await
            .err()
            .expect("must fail without the web origin");
        assert_eq!(error, DomainError::IdentityUnavailable);
        assert!(
            h.http.urls().is_empty(),
            "no request may be sent: {:?}",
            h.http.urls()
        );
        assert!(browser.requests.lock().unwrap().is_empty());
    }
}

// ---------------------------------------------------------------- LGN-03

#[tokio::test]
async fn lgn03_signin_body_and_meta_by_username_shape() {
    for (username, meta_key) in [
        ("+1005550100", "phone_number"),
        ("someone@example.invalid", "email"),
        ("someone-else", "username"),
    ] {
        let h = harness();
        let record = h
            .auth
            .sign_in_password(username, "pw-sentinel")
            .await
            .unwrap();
        assert_eq!(record.account_scope, "user-1");
        assert_eq!(record.access_token, JWT);

        let init = h.http.body_where("/v1/shield/captcha/init").unwrap();
        assert_eq!(init["action"], "POST:/v1/auth/signin");
        assert_eq!(init["client_id"], "cid");
        assert!(init["meta"]["captcha_sign"].is_string());
        assert_eq!(
            init["meta"][meta_key], username,
            "{username} must classify as {meta_key}"
        );
        for other in ["phone_number", "email", "username"] {
            if other != meta_key {
                assert!(
                    init["meta"].get(other).is_none(),
                    "only the classified key may appear, saw {other}"
                );
            }
        }

        let (method, _, headers, signin) = h
            .http
            .calls_where("/v1/auth/signin")
            .into_iter()
            .next()
            .expect("signin was posted");
        assert_eq!(method, "POST");
        assert_eq!(signin.as_ref().unwrap()["client_id"], "cid");
        assert_eq!(signin.as_ref().unwrap()["username"], username);
        assert_eq!(signin.as_ref().unwrap()["password"], "pw-sentinel");
        assert_eq!(
            headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case("x-captcha-token"))
                .map(|(_, value)| value.as_str()),
            Some(CAP_TOKEN),
            "solved captcha rides the x-captcha-token header"
        );
        assert_eq!(h.http.count_where("/v1/auth/signin"), 1);
        assert_eq!(h.http.count_where("/v1/shield/captcha/init"), 1);
    }
}

#[tokio::test]
async fn lgn03_invalid_credentials_maps_auth_denied() {
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/auth/signin") {
                return status_body(
                    401,
                    json!({"error": "invalid_grant", "error_description": "invalid username or password"}),
                );
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    assert_eq!(
        h.auth.sign_in_password("someone-else", "wrong").await.err(),
        Some(DomainError::AuthDenied)
    );

    // LGN-03 keeps the other displayable classes distinguishable too.
    for (status, expected) in [
        (429u16, DomainError::RateLimited),
        (503u16, DomainError::NetworkFailed),
    ] {
        let h = harness_with(
            move |url, body| {
                if url.ends_with("/v1/auth/signin") {
                    return status_body(status, json!({"error": "rate_limited"}));
                }
                default_respond(url, body)
            },
            Arc::new(NeverOpensBrowser),
            None,
        );
        assert_eq!(
            h.auth.sign_in_password("someone-else", "wrong").await.err(),
            Some(expected)
        );
    }
}

// ---------------------------------------------------------------- LGN-04

#[tokio::test]
async fn lgn04_code_flow_verify_then_signin() {
    let h = harness();
    let attempt = AttemptId("lgn04-a".into());
    h.auth
        .send_phone_code(&attempt, "+1005550100")
        .await
        .unwrap();

    let verification = h
        .http
        .calls_where("/v1/auth/verification")
        .into_iter()
        .find(|(_, url, _, _)| url.ends_with("/v1/auth/verification"))
        .expect("verification request");
    let verification_body = verification.3.clone().unwrap();
    assert_eq!(verification_body["client_id"], "cid");
    assert_eq!(verification_body["phone_number"], "+1005550100");
    assert_eq!(verification_body["target"], "ANY");
    assert_eq!(verification_body["usage"], "SIGN_IN");
    assert!(verification_body.get("locale").is_some());
    assert_eq!(
        verification
            .2
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("x-captcha-token"))
            .map(|(_, value)| value.as_str()),
        Some(CAP_TOKEN)
    );
    let init = h.http.body_where("/v1/shield/captcha/init").unwrap();
    assert_eq!(init["meta"]["phone_number"], "+1005550100");

    let record = h.auth.sign_in_phone_code(&attempt, "123456").await.unwrap();
    assert_eq!(record.account_scope, "user-1");

    let verify = h.http.body_where("/v1/auth/verification/verify").unwrap();
    assert_eq!(verify["client_id"], "cid");
    assert_eq!(verify["verification_id"], "vid-1");
    assert_eq!(verify["verification_code"], "123456");
    let signin = h.http.body_where("/v1/auth/signin").unwrap();
    assert_eq!(signin["username"], "+1005550100");
    assert_eq!(signin["verification_code"], "123456");
    assert_eq!(signin["verification_token"], "vtok-1");
    assert!(signin.get("password").is_none());

    let urls = h.http.urls();
    assert!(
        urls.iter().all(|url| !url.contains("/v1/auth/signup")),
        "login must never sign up: {urls:?}"
    );
}

#[tokio::test]
async fn lgn04_unregistered_phone_never_signs_up() {
    let h = harness_with(
        |url, body| {
            if url.ends_with("/v1/auth/verification") {
                return ok(json!({"verification_id": "vid-1", "is_user": false}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    let attempt = AttemptId("lgn04-new".into());
    h.auth
        .send_phone_code(&attempt, "+1005550100")
        .await
        .unwrap();
    assert_eq!(
        h.auth.sign_in_phone_code(&attempt, "123456").await.err(),
        Some(DomainError::PhoneNotRegistered)
    );
    let urls = h.http.urls();
    assert!(
        urls.iter().all(|url| !url.contains("/v1/auth/signup")),
        "ruling R2 forbids signup: {urls:?}"
    );
    // The flow stops before verify: no code is spent on a stranger's number.
    assert_eq!(urls.iter().filter(|u| u.ends_with("/verify")).count(), 0);
}

// ---------------------------------------------------------------- LGN-04 / R8

#[tokio::test]
async fn lgn04_wrong_code_reuses_verification_id() {
    // Ruling R8: a failed verify keeps the phone attempt; the retry posts the
    // SAME verification_id (official keeps phoneVerificationResponseData and
    // only shows the error text).
    let verify_calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&verify_calls);
    let h = harness_with(
        move |url, body| {
            if url.ends_with("/v1/auth/verification/verify") {
                let call = counter.fetch_add(1, Ordering::SeqCst);
                if call == 0 {
                    return status_body(
                        400,
                        json!({"error": "invalid_grant", "error_description": "invalid verification code"}),
                    );
                }
                return ok(json!({"verification_token": format!("vtok-{}", call + 1)}));
            }
            default_respond(url, body)
        },
        Arc::new(NeverOpensBrowser),
        None,
    );
    let attempt = AttemptId("lgn04-retry".into());
    h.auth
        .send_phone_code(&attempt, "+1005550100")
        .await
        .unwrap();
    assert_eq!(
        h.auth.sign_in_phone_code(&attempt, "000000").await.err(),
        Some(DomainError::AuthDenied)
    );
    let record = h.auth.sign_in_phone_code(&attempt, "123456").await.unwrap();
    assert_eq!(record.account_scope, "user-1");

    let verifies = h.http.calls_where("/v1/auth/verification/verify");
    assert_eq!(verifies.len(), 2);
    let ids: Vec<Value> = verifies
        .iter()
        .map(|call| call.3.as_ref().unwrap()["verification_id"].clone())
        .collect();
    assert_eq!(ids[0], json!("vid-1"));
    assert_eq!(
        ids[1],
        json!("vid-1"),
        "retry must reuse the verification_id"
    );
    // The code itself differs per attempt; a third submit would be refused.
    let codes: Vec<Value> = verifies
        .iter()
        .map(|call| call.3.as_ref().unwrap()["verification_code"].clone())
        .collect();
    assert_eq!(codes, vec![json!("000000"), json!("123456")]);
    assert_eq!(
        h.http
            .urls()
            .iter()
            .filter(|url| url.ends_with("/v1/auth/verification"))
            .count(),
        1,
        "verification is requested once, not per retry"
    );
    // Success consumes the attempt; a further submit is dead, not re-verified.
    assert_eq!(
        h.auth.sign_in_phone_code(&attempt, "123456").await.err(),
        Some(DomainError::Cancelled)
    );
    assert_eq!(verifies.len(), 2);
    assert!(
        h.http
            .urls()
            .iter()
            .all(|url| !url.contains("/v1/auth/signup")),
        "ruling R2 still forbids signup on this path"
    );
}
