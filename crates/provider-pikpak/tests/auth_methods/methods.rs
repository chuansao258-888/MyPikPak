use super::*;

// ---------------------------------------------------------------- LGN-02

#[tokio::test]
async fn lgn02_provider_uri_uses_provider_id() {
    let h = harness_with(provider_uri_respond, Arc::new(EchoBrowser), None);
    for (provider, provider_id) in [
        (OAuthProvider::Google, "google.com"),
        (OAuthProvider::Facebook, "facebook.v2.com"),
        (OAuthProvider::Apple, "apple.com"),
    ] {
        let attempt = AttemptId(format!("lgn02-{}", provider_id));
        let ticket = h
            .auth
            .begin_provider_login(&attempt, provider)
            .await
            .unwrap();
        let uri_call = h.http.calls_where("/v1/auth/provider/uri").pop().unwrap();
        let client = if provider == OAuthProvider::Apple {
            "web-cid"
        } else {
            "cid"
        };
        assert!(uri_call.1.contains(&format!("client_id={client}&")));
        assert!(
            uri_call.1.contains(&format!("provider_id={}", provider_id)),
            "uri request must carry {provider_id}: {}",
            uri_call.1
        );
        ticket.browser_return.await;
        let record = h.auth.verify_login(&attempt).await.unwrap();
        assert_eq!(record.account_scope, "user-1");
        let exchange = h.http.body_where("/v1/auth/provider/token").unwrap();
        assert_eq!(exchange["provider_id"], provider_id);
        assert_eq!(exchange["provider_code"], "synthetic-auth-code");
    }
}

#[tokio::test]
async fn lgn02_apple_facebook_use_web_origin_redirect() {
    let browser = RecordingBrowser::new();
    let h = harness_with(
        provider_uri_respond,
        browser.clone() as Arc<dyn LoginBrowser>,
        None,
    );
    for provider in [OAuthProvider::Facebook, OAuthProvider::Apple] {
        let attempt = AttemptId(format!("lgn02-web-{}", provider.provider_id()));
        let ticket = h
            .auth
            .begin_provider_login(&attempt, provider)
            .await
            .unwrap();
        let uri_call = h.http.calls_where("/v1/auth/provider/uri").pop().unwrap();
        assert!(
            uri_call
                .1
                .contains("redirect_uri=https%3A%2F%2Fweb.example.invalid"),
            "uri request must carry the web origin: {}",
            uri_call.1
        );
        ticket.browser_return.await;
        let (primary, alt, browser_provider, _) = browser.last();
        assert_eq!(primary, "https://web.example.invalid");
        assert_eq!(alt.as_deref(), Some("https://local.example.invalid/auth"));
        assert_eq!(browser_provider, provider);
        let record = h.auth.verify_login(&attempt).await.unwrap();
        assert_eq!(record.account_scope, "user-1");
        let exchange = h.http.body_where("/v1/auth/provider/token").unwrap();
        assert_eq!(
            exchange["provider_redirect_uri"],
            "https://web.example.invalid"
        );
    }
}

#[tokio::test]
async fn lgn02_google_keeps_native_redirect() {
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

struct FakeWebConfig {
    calls: AtomicUsize,
    fails: std::sync::atomic::AtomicBool,
}

impl mypikpak_provider_pikpak::identity::web_config::WebConfigSource for FakeWebConfig {
    fn resolve_client_id<'a>(&'a self, login_page_url: &'a str) -> PortResult<'a, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        assert_eq!(login_page_url, "https://web.example.invalid");
        Box::pin(async move {
            if self.fails.load(Ordering::SeqCst) {
                Err(DomainError::AppleWebConfigUnavailable)
            } else {
                Ok("web-cid".into())
            }
        })
    }
}

#[tokio::test]
async fn r11g_web_config_fetch_failure_yields_clear_error() {
    let mut missing = identity().as_ref().clone();
    missing.login_web_client_id = None;
    let browser = RecordingBrowser::new();
    let h = harness_with_identity(
        provider_uri_respond,
        browser.clone() as Arc<dyn LoginBrowser>,
        None,
        Arc::new(missing),
    );
    let source = Arc::new(FakeWebConfig {
        calls: AtomicUsize::new(0),
        fails: std::sync::atomic::AtomicBool::new(true),
    });
    h.auth.set_web_config(source.clone());
    let error = h
        .auth
        .begin_provider_login(
            &AttemptId("missing-web-config".into()),
            OAuthProvider::Apple,
        )
        .await
        .err()
        .unwrap();
    assert_eq!(error, DomainError::AppleWebConfigUnavailable);
    assert!(h.http.urls().is_empty());
    assert!(browser.requests.lock().unwrap().is_empty());
    source.fails.store(false, Ordering::SeqCst);
    let ticket = h
        .auth
        .begin_provider_login(&AttemptId("retry".into()), OAuthProvider::Apple)
        .await
        .unwrap();
    ticket.browser_return.await;
    assert_eq!(source.calls.load(Ordering::SeqCst), 2);
    assert_eq!(browser.requests.lock().unwrap().len(), 1);
}

struct R11gBrowser {
    target: StdMutex<Option<String>>,
}

impl LoginBrowser for R11gBrowser {
    fn open(&self, request: LoginBrowserRequest) -> PortFuture<'static, LoginBrowserEvent> {
        *self.target.lock().unwrap() = Some(request.authorization_url.clone());
        let state = request
            .authorization_url
            .split("state=")
            .nth(1)
            .unwrap()
            .to_owned();
        let callback = format!(
            "{}?state={state}&code=synthetic-auth-code",
            request.redirect_uri
        );
        Box::pin(async move { LoginBrowserEvent::Callback(callback) })
    }

    fn close<'a>(&'a self, _attempt_id: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

fn r11g_decode(value: &str) -> String {
    let mut output = Vec::new();
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            output.push(u8::from_str_radix(&value[index + 1..index + 3], 16).unwrap());
            index += 3;
        } else {
            output.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(output).unwrap()
}

async fn r11g_check_chain(provider: OAuthProvider, client: &str, redirect: &str) {
    let browser = Arc::new(R11gBrowser {
        target: StdMutex::new(None),
    });
    let mut ident = identity().as_ref().clone();
    ident.login_web_client_id = None;
    let h = harness_with_identity(provider_uri_respond, browser.clone(), None, Arc::new(ident));
    let source = Arc::new(FakeWebConfig {
        calls: AtomicUsize::new(0),
        fails: std::sync::atomic::AtomicBool::new(false),
    });
    h.auth.set_web_config(source.clone());
    assert_eq!(source.calls.load(Ordering::SeqCst), 0);
    let attempt = AttemptId("r11g-chain".into());
    let ticket = h
        .auth
        .begin_provider_login(&attempt, provider)
        .await
        .unwrap();
    let calls = h.http.calls_where("/v1/auth/provider/uri");
    assert_eq!(calls.len(), 1);
    let params: std::collections::HashMap<_, _> = calls[0]
        .1
        .split_once('?')
        .unwrap()
        .1
        .split('&')
        .map(|part| part.split_once('=').unwrap())
        .map(|(key, value)| (key, r11g_decode(value)))
        .collect();
    assert_eq!(params["client_id"], client);
    assert_eq!(params["provider_id"], provider.provider_id());
    assert_eq!(params["redirect_uri"], redirect);
    let state: Value = serde_json::from_str(&r11g_decode(&params["state"])).unwrap();
    let object = state.as_object().unwrap();
    assert_eq!(object.len(), 2);
    assert_eq!(state["redirect_uri"], redirect);
    assert_eq!(state["state"].as_str().unwrap().len(), 32);
    ticket.browser_return.await;
    assert!(
        browser
            .target
            .lock()
            .unwrap()
            .as_deref()
            .unwrap()
            .starts_with("https://provider.example.invalid/o?")
    );
    h.auth.verify_login(&attempt).await.unwrap();
    let exchange = h.http.body_where("/v1/auth/provider/token").unwrap();
    assert_eq!(exchange["client_id"], client);
    assert_eq!(exchange["provider_redirect_uri"], redirect);
    assert_eq!(
        source.calls.load(Ordering::SeqCst),
        usize::from(provider == OAuthProvider::Apple)
    );
}

#[tokio::test]
async fn r11g_apple_uses_fetched_web_client_id_direct_chain() {
    r11g_check_chain(
        OAuthProvider::Apple,
        "web-cid",
        "https://web.example.invalid",
    )
    .await;
}

#[tokio::test]
async fn r11g_facebook_keeps_native_client_id_web_redirect() {
    r11g_check_chain(
        OAuthProvider::Facebook,
        "cid",
        "https://web.example.invalid",
    )
    .await;
}

#[tokio::test]
async fn r11g_google_keeps_native_chain() {
    r11g_check_chain(
        OAuthProvider::Google,
        "cid",
        "https://local.example.invalid/auth",
    )
    .await;
}
