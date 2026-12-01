use super::*;

fn id() -> Identity {
    Identity {
        client_id: "client".into(),
        client_version: "v".into(),
        package_name: "p".into(),
        shield_captcha_timestamp: "t".into(),
        user_host: "host.example.invalid".into(),
        drive_host: "drive.example.invalid".into(),
        redirect_uri: "https://local.example.invalid/auth".into(),
        login_web_origin: Some("https://web.example.invalid".into()),
        login_web_client_id: None,
        captcha_salts: vec!["s".into()],
    }
}

#[test]
fn provider_uri_request_omits_pkce_like_the_live_flow() {
    let subject = id();
    let url = authorization_url(
        &subject,
        OAuthProvider::Google.provider_id(),
        "state-payload",
        &subject.redirect_uri,
    );
    assert!(url.contains("provider_id=google.com"));
    assert!(url.contains("client_id=client"));
    assert!(!url.contains("code_challenge"));
    assert!(url.starts_with("https://host.example.invalid/v1/auth/provider/uri?"));
}

#[test]
fn reads_uri_field_from_provider_response() {
    let v: Value = serde_json::from_str(r#"{"uri":"https://accounts.example/o"}"#).unwrap();
    assert_eq!(authorization_target(&v), Some("https://accounts.example/o"));
    let v: Value = serde_json::from_str(r#"{"data":{"url":"https://a.example/x"}}"#).unwrap();
    assert_eq!(authorization_target(&v), Some("https://a.example/x"));
    let v: Value = serde_json::from_str(r#"{"uri":"http://insecure.example"}"#).unwrap();
    assert_eq!(authorization_target(&v), None);
}

#[test]
fn validates_callback_state_like_the_live_flow() {
    let state = state_payload("s", "https://local.example.invalid/auth");
    let returned_state = percent_encode(&state);
    let url = format!("https://local.example.invalid/auth?state={returned_state}&code=synthetic");
    assert!(parse_callback(&url, "https://local.example.invalid/auth", &state).is_ok());
    let fragment =
        format!("https://local.example.invalid/auth#state={returned_state}&code=synthetic");
    assert!(parse_callback(&fragment, "https://local.example.invalid/auth", &state).is_ok());
    // A single-encoded state is not the double-encoded one we sent.
    let single = format!("https://local.example.invalid/auth?state={state}&code=x");
    assert!(parse_callback(&single, "https://local.example.invalid/auth", &state).is_err());
    let wrong = "https://local.example.invalid/auth?state=wrong&code=x";
    assert!(parse_callback(wrong, "https://local.example.invalid/auth", &state).is_err());
    let denied =
        format!("https://local.example.invalid/auth?state={returned_state}&error=access_denied");
    assert!(parse_callback(&denied, "https://local.example.invalid/auth", &state).is_err());
    let other_target = format!("https://evil.example/auth?state={returned_state}&code=x");
    assert!(parse_callback(&other_target, "https://local.example.invalid/auth", &state).is_err());
    let no_code = format!("https://local.example.invalid/auth?state={returned_state}");
    assert!(parse_callback(&no_code, "https://local.example.invalid/auth", &state).is_err());
}

#[test]
fn state_is_hex_and_payload_carries_the_redirect() {
    let s = state().unwrap();
    assert_eq!(s.len(), 32);
    assert!(s.chars().all(|c| c.is_ascii_hexdigit()));
    let payload = state_payload("abc", "https://x.invalid/cb");
    assert!(payload.contains("%7B%22state%22"));
}

#[test]
fn r11_redirect_selection_and_absent_origin() {
    let subject = id();
    assert_eq!(
        redirect_for(&subject, OAuthProvider::Google).unwrap(),
        subject.redirect_uri
    );
    assert_eq!(
        redirect_for(&subject, OAuthProvider::Apple).unwrap(),
        "https://web.example.invalid"
    );
    assert_eq!(
        redirect_for(&subject, OAuthProvider::Facebook).unwrap(),
        "https://web.example.invalid"
    );
    let no_origin = Identity {
        login_web_origin: None,
        login_web_client_id: None,
        ..subject
    };
    assert!(redirect_for(&no_origin, OAuthProvider::Apple).is_err());
    assert!(redirect_for(&no_origin, OAuthProvider::Facebook).is_err());
    assert!(redirect_for(&no_origin, OAuthProvider::Google).is_ok());
}

#[test]
fn r11_bare_origin_callback_tolerates_trailing_slash() {
    let redirect = "https://web.example.invalid";
    let payload = state_payload("cafe", redirect);
    let echoed = percent_encode(&payload);
    let url = format!("{redirect}/?state={echoed}&code=synthetic");
    let callback = parse_callback(&url, redirect, &payload).expect("slash-normalized match");
    assert_eq!(callback.code.as_deref(), Some("synthetic"));
    let fragment = format!("{redirect}/#state={echoed}&code=synthetic");
    assert!(parse_callback(&fragment, redirect, &payload).is_ok());
}

#[test]
fn browser_echo_of_the_url_state_round_trips_through_parse() {
    // Exactly the chain the real flow takes: payload → provider/uri param →
    // server-embedded state in the returned Google uri → echo → verify.
    let subject = id();
    let inner_state = "deadbeef";
    let payload = state_payload(inner_state, &subject.redirect_uri);
    let url = authorization_url(
        &subject,
        OAuthProvider::Google.provider_id(),
        &payload,
        &subject.redirect_uri,
    );
    let echoed_state = url.split("state=").nth(1).expect("state param present");
    let echo = format!(
        "{}?state={echoed_state}&code=synthetic-auth-code",
        subject.redirect_uri
    );
    let callback =
        parse_callback(&echo, &subject.redirect_uri, &payload).expect("echo must validate");
    assert_eq!(callback.code.as_deref(), Some("synthetic-auth-code"));
}
