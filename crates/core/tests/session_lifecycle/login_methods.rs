use std::time::Duration;

pub use crate::session_common::*;
use mypikpak_domain::session::{LoginAttemptOutcome, LoginMethod, OAuthProvider};
use tokio::sync::mpsc;

// Every async wait is bounded: under the paused clock the timeout itself is a
// timer, so a stalled flow surfaces as a test failure instead of a hang.
async fn next_event(
    events: &mut mpsc::UnboundedReceiver<LoginEvent>,
) -> mypikpak_core::session::LoginEvent {
    tokio::time::timeout(Duration::from_secs(120), events.recv())
        .await
        .expect("login event stream stalled")
        .expect("login event stream closed")
}

fn steps_of(event: &LoginEvent) -> String {
    format!("{:?}", event.step)
}

#[tokio::test(start_paused = true)]
async fn lgn01_password_never_in_events() {
    const SENTINEL: &str = "SENTINEL-PASSWORD";
    let fixture = Fixture::default();
    fixture.0.lock().unwrap().next_account = "synthetic-a";
    let service = fixture.build("lgn01");
    let mut attempt = service
        .start_login_with_method(LoginMethod::Password {
            username: "someone@example.invalid".into(),
            password: SENTINEL.into(),
        })
        .await
        .unwrap();
    let mut seen = Vec::new();
    loop {
        let event = next_event(&mut attempt.events).await;
        let terminal = matches!(event.step, LoginStep::Settled(_));
        seen.push(event);
        if terminal {
            break;
        }
    }
    assert!(
        matches!(seen[0].step, LoginStep::Verifying),
        "password flow: {:?}",
        seen.iter().map(steps_of).collect::<Vec<_>>()
    );
    assert!(matches!(
        seen[1].step,
        LoginStep::Settled(LoginAttemptOutcome::Authenticated(_))
    ));
    // Nothing on the event channel — not even the Debug rendering — carries it.
    let rendered = seen
        .iter()
        .map(|event| format!("{event:?}"))
        .collect::<String>();
    assert!(!rendered.contains(SENTINEL));
    assert_eq!(fixture.calls(Step::Save), 1);
    assert!(!fixture.stored_account().unwrap().contains(SENTINEL));

    // The rejected path leaks it either.
    let fixture = Fixture::default();
    fixture.fail(Step::Password, AuthDenied);
    let service = fixture.build("lgn01-denied");
    let mut attempt = service
        .start_login_with_method(LoginMethod::Password {
            username: "someone@example.invalid".into(),
            password: SENTINEL.into(),
        })
        .await
        .unwrap();
    let mut seen = Vec::new();
    loop {
        let event = next_event(&mut attempt.events).await;
        let terminal = matches!(event.step, LoginStep::Settled(_));
        seen.push(event);
        if terminal {
            break;
        }
    }
    let rendered = seen
        .iter()
        .map(|event| format!("{event:?}"))
        .collect::<String>();
    assert!(!rendered.contains(SENTINEL));
    assert!(rendered.contains("AuthDenied"));
    assert_eq!(fixture.calls(Step::Save), 0);
}

#[tokio::test(start_paused = true)]
async fn lgn04_wrong_code_keeps_attempt_for_retry() {
    // Ruling R8: a wrong code returns the error to the caller but keeps the
    // attempt alive in WaitingCode — no settle, no second CodeSent event.
    let fixture = Fixture::default();
    fixture.0.lock().unwrap().next_account = "synthetic-a";
    let service = fixture.build("lgn04-retry");
    let mut attempt = service
        .start_login_with_method(LoginMethod::PhoneCode {
            phone: "+1005550100".into(),
        })
        .await
        .unwrap();
    let id = attempt.attempt_id.clone();
    let sent = next_event(&mut attempt.events).await;
    assert!(matches!(sent.step, LoginStep::WaitingCode));

    fixture.fail(Step::PhoneCode, AuthDenied);
    assert_eq!(
        service.submit_login_code(&id, "000000").await.err(),
        Some(AuthDenied)
    );
    // Exactly one event followed the rejected submit: Verifying. Not WaitingCode.
    let verifying = next_event(&mut attempt.events).await;
    assert!(matches!(verifying.step, LoginStep::Verifying));
    assert_eq!(
        service.restore_or_get_session().await.unwrap().phase,
        WaitingCode,
        "a wrong code must not settle the attempt"
    );
    assert!(
        matches!(service.start_login().await.err(), Some(RequestConflict)),
        "the attempt is still live"
    );
    assert_eq!(fixture.calls(Step::Save), 0);

    // Retry with the correct code: same attempt, normal completion, one save.
    service.submit_login_code(&id, "123456").await.unwrap();
    let verifying = next_event(&mut attempt.events).await;
    assert!(matches!(verifying.step, LoginStep::Verifying));
    let settled = next_event(&mut attempt.events).await;
    assert!(
        matches!(
            settled.step,
            LoginStep::Settled(LoginAttemptOutcome::Authenticated(_))
        ),
        "{}",
        steps_of(&settled)
    );
    assert_eq!(fixture.calls(Step::Save), 1);
    assert_eq!(fixture.stored_account().as_deref(), Some("synthetic-a"));
}

#[tokio::test(start_paused = true)]
async fn lgn05_device_flow_polls_at_interval_until_tokens() {
    let fixture = Fixture::default();
    fixture.0.lock().unwrap().next_account = "synthetic-a";
    fixture.script_device(
        2,
        20,
        vec![
            Ok(DeviceLoginPoll::Pending),
            Ok(DeviceLoginPoll::Pending),
            Ok(DeviceLoginPoll::Authenticated(credential("synthetic-a"))),
        ],
    );
    let service = fixture.build("lgn05");
    let attempt = service.start_login().await.unwrap();
    let id = attempt.attempt_id.clone();
    let mut events = attempt.events;
    let runner = service.clone();
    let run_id = id.clone();
    let task = tokio::spawn(async move { runner.run_device_login(&run_id).await });

    let ready = next_event(&mut events).await;
    assert!(
        matches!(
            &ready.step,
            LoginStep::QrReady { url, expires_in_secs: 20, .. }
                if url == "https://device.example.invalid/qr"
        ),
        "{}",
        steps_of(&ready)
    );
    for round in 1..=3 {
        let scan = next_event(&mut events).await;
        assert!(matches!(scan.step, LoginStep::WaitingScan), "round {round}");
        tokio::time::advance(Duration::from_secs(2)).await;
    }
    let settled = next_event(&mut events).await;
    assert!(
        matches!(
            settled.step,
            LoginStep::Settled(LoginAttemptOutcome::Authenticated(_))
        ),
        "{}",
        steps_of(&settled)
    );
    task.await.unwrap();
    assert_eq!(fixture.device_poll_at(), vec![2, 4, 6]);
    assert_eq!(fixture.calls(Step::DeviceBegin), 1);
    assert_eq!(fixture.calls(Step::Save), 1);
    assert_eq!(fixture.stored_account().as_deref(), Some("synthetic-a"));
}

#[tokio::test(start_paused = true)]
async fn lgn05_scanned_emits_once_and_keeps_polling() {
    let fixture = Fixture::default();
    fixture.script_device(
        2,
        60,
        vec![
            Ok(DeviceLoginPoll::Scanned),
            Ok(DeviceLoginPoll::Scanned),
            Ok(DeviceLoginPoll::Authenticated(credential("synthetic-a"))),
        ],
    );
    let service = fixture.build("lgn05-scanned");
    let attempt = service.start_login().await.unwrap();
    let id = attempt.attempt_id.clone();
    let mut events = attempt.events;
    let runner = service.clone();
    let task = tokio::spawn(async move { runner.run_device_login(&id).await });
    assert!(matches!(
        next_event(&mut events).await.step,
        LoginStep::QrReady { .. }
    ));
    assert!(matches!(
        next_event(&mut events).await.step,
        LoginStep::WaitingScan
    ));
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(matches!(
        next_event(&mut events).await.step,
        LoginStep::QrScanned
    ));
    assert!(matches!(
        next_event(&mut events).await.step,
        LoginStep::WaitingScan
    ));
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(matches!(
        next_event(&mut events).await.step,
        LoginStep::WaitingScan
    ));
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(matches!(
        next_event(&mut events).await.step,
        LoginStep::Settled(LoginAttemptOutcome::Authenticated(_))
    ));
    task.await.unwrap();
    assert_eq!(fixture.device_poll_at(), vec![2, 4, 6]);
}

#[tokio::test(start_paused = true)]
async fn lgn05_slow_down_doubles_base_interval() {
    let fixture = Fixture::default();
    fixture.script_device(
        2,
        60,
        vec![
            Ok(DeviceLoginPoll::Pending),
            Ok(DeviceLoginPoll::SlowDown),
            Ok(DeviceLoginPoll::Pending),
            Ok(DeviceLoginPoll::Authenticated(credential("synthetic-a"))),
        ],
    );
    let service = fixture.build("lgn05-slow");
    let attempt = service.start_login().await.unwrap();
    let id = attempt.attempt_id.clone();
    let mut events = attempt.events;
    let runner = service.clone();
    let run_id = id.clone();
    let task = tokio::spawn(async move { runner.run_device_login(&run_id).await });

    let ready = next_event(&mut events).await;
    assert!(matches!(ready.step, LoginStep::QrReady { .. }));
    for gap in [2, 2, 4, 2] {
        let scan = next_event(&mut events).await;
        assert!(matches!(scan.step, LoginStep::WaitingScan));
        tokio::time::advance(Duration::from_secs(gap)).await;
    }
    let settled = next_event(&mut events).await;
    assert!(matches!(
        settled.step,
        LoginStep::Settled(LoginAttemptOutcome::Authenticated(_))
    ));
    task.await.unwrap();
    assert_eq!(fixture.device_poll_at(), vec![2, 4, 8, 10]);
}

#[tokio::test(start_paused = true)]
async fn lgn05_expired_ends_attempt() {
    // (a) The server answers the poll with `expired_token` (mapped AuthExpired).
    let fixture = Fixture::default();
    fixture.script_device(2, 60, vec![Ok(DeviceLoginPoll::Pending), Err(AuthExpired)]);
    let service = fixture.build("lgn05-expired");
    let attempt = service.start_login().await.unwrap();
    let id = attempt.attempt_id.clone();
    let mut events = attempt.events;
    let runner = service.clone();
    let run_id = id.clone();
    let task = tokio::spawn(async move { runner.run_device_login(&run_id).await });
    let ready = next_event(&mut events).await;
    assert!(matches!(ready.step, LoginStep::QrReady { .. }));
    let scan = next_event(&mut events).await;
    assert!(matches!(scan.step, LoginStep::WaitingScan));
    tokio::time::advance(Duration::from_secs(2)).await;
    let scan = next_event(&mut events).await;
    assert!(matches!(scan.step, LoginStep::WaitingScan));
    tokio::time::advance(Duration::from_secs(2)).await;
    let settled = next_event(&mut events).await;
    assert!(matches!(
        settled.step,
        LoginStep::Settled(LoginAttemptOutcome::Failed(AuthExpired))
    ));
    task.await.unwrap();
    assert_eq!(fixture.calls(Step::Save), 0);
    assert!(events.recv().await.is_none());

    // (b) No server error, the ticket lifetime simply runs out while pending.
    let fixture = Fixture::default();
    fixture.script_device(
        2,
        5,
        vec![
            Ok(DeviceLoginPoll::Pending),
            Ok(DeviceLoginPoll::Pending),
            Ok(DeviceLoginPoll::Pending),
        ],
    );
    let service = fixture.build("lgn05-deadline");
    let attempt = service.start_login().await.unwrap();
    let id = attempt.attempt_id.clone();
    let mut events = attempt.events;
    let runner = service.clone();
    let run_id = id.clone();
    let task = tokio::spawn(async move { runner.run_device_login(&run_id).await });
    let ready = next_event(&mut events).await;
    assert!(matches!(ready.step, LoginStep::QrReady { .. }));
    let settled = loop {
        let event = next_event(&mut events).await;
        if let LoginStep::Settled(outcome) = event.step {
            break outcome;
        }
    };
    assert!(matches!(settled, LoginAttemptOutcome::Failed(AuthExpired)));
    task.await.unwrap();
    assert_eq!(fixture.device_poll_at(), vec![2, 4, 6]);
    assert_eq!(fixture.calls(Step::Save), 0);
}

#[tokio::test]
async fn lgn05_cancel_stops_polling() {
    // Real clock on purpose: the sleep is 30 s, so this proves the cancel
    // interrupts it. The bounded await is the assertion.
    let fixture = Fixture::default();
    fixture.script_device(30, 300, vec![]);
    let service = fixture.build("lgn05-cancel");
    let attempt = service.start_login().await.unwrap();
    let id = attempt.attempt_id.clone();
    let mut events = attempt.events;
    let runner = service.clone();
    let run_id = id.clone();
    let task = tokio::spawn(async move { runner.run_device_login(&run_id).await });

    let ready = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("QrReady never arrived")
        .expect("stream closed");
    assert!(matches!(ready.step, LoginStep::QrReady { .. }));
    let scan = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("WaitingScan never arrived")
        .expect("stream closed");
    assert!(matches!(scan.step, LoginStep::WaitingScan));

    service.cancel_login(&id).await.unwrap();
    tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .expect("poll loop outlived its 30 s interval after cancel")
        .unwrap();
    assert!(fixture.device_poll_at().is_empty(), "poll ran after cancel");

    let terminal = events.recv().await.expect("terminal event missing");
    assert!(matches!(
        terminal.step,
        LoginStep::Settled(LoginAttemptOutcome::Failed(Cancelled))
    ));
    assert!(events.recv().await.is_none());
    assert_eq!(fixture.calls(Step::Save), 0);
}

#[tokio::test(start_paused = true)]
async fn lgn06_every_method_completes_through_same_store_path() {
    let cases = [
        (
            LoginMethod::Provider(OAuthProvider::Google),
            vec![LoginStep::WaitingBrowser, LoginStep::Verifying],
        ),
        (
            LoginMethod::Password {
                username: "someone@example.invalid".into(),
                password: "pw".into(),
            },
            vec![LoginStep::Verifying],
        ),
        (
            LoginMethod::PhoneCode {
                phone: "+1005550100".into(),
            },
            vec![LoginStep::WaitingCode],
        ),
        (
            LoginMethod::QrCode,
            vec![LoginStep::QrReady {
                url: "https://device.example.invalid/qr".into(),
                expires_in_secs: 10,
            }],
        ),
    ];
    let mut store_path: Option<Vec<Step>> = None;
    for (method, expected) in cases {
        let fixture = Fixture::default();
        fixture.0.lock().unwrap().next_account = "synthetic-a";
        fixture.script_device(
            1,
            10,
            vec![Ok(DeviceLoginPoll::Authenticated(credential(
                "synthetic-a",
            )))],
        );
        let service = fixture.build("lgn06");
        let mut attempt = service
            .start_login_with_method(method.clone())
            .await
            .unwrap();
        for step in expected {
            let event = next_event(&mut attempt.events).await;
            assert_eq!(
                std::mem::discriminant(&event.step),
                std::mem::discriminant(&step),
                "{method:?}"
            );
        }
        if matches!(method, LoginMethod::PhoneCode { .. }) {
            // LGN-04: the code arrives through a second call, same completion.
            let id = attempt.attempt_id.clone();
            service.submit_login_code(&id, "123456").await.unwrap();
        }
        let settled = loop {
            let event = next_event(&mut attempt.events).await;
            if let LoginStep::Settled(outcome) = event.step {
                break outcome;
            }
        };
        assert!(
            matches!(settled, LoginAttemptOutcome::Authenticated(ref session) if session.account_scope == "synthetic-a"),
            "{method:?}: {settled:?}"
        );
        // LGN-06: every method ends in the one attempt-completion store path:
        // identical ordered store mutations (an empty store skips Clear) and
        // exactly one credential save of the same record shape.
        let path = fixture.store_calls();
        assert_eq!(
            path.iter().filter(|step| **step == Step::Save).count(),
            1,
            "{method:?}: {path:?}"
        );
        match &store_path {
            Some(prev) => assert_eq!(
                &path, prev,
                "{method:?} diverged from the Google store path"
            ),
            None => store_path = Some(path),
        }
        assert_eq!(fixture.stored_account().as_deref(), Some("synthetic-a"));
        let projection = service.restore_or_get_session().await.unwrap();
        assert_eq!(projection.phase, Authenticated);
        assert!(matches!(
            projection.session.unwrap().account_scope.as_str(),
            "synthetic-a"
        ));
    }
}

#[tokio::test(start_paused = true)]
async fn poller_device_login_timing() {
    let fixture = Fixture::default();
    fixture.0.lock().unwrap().next_account = "synthetic-a";
    fixture.script_device(
        2,
        60,
        vec![
            Ok(DeviceLoginPoll::Pending),
            Ok(DeviceLoginPoll::Scanned),
            Ok(DeviceLoginPoll::SlowDown),
            Ok(DeviceLoginPoll::Pending),
            Ok(DeviceLoginPoll::Authenticated(credential("synthetic-a"))),
        ],
    );
    let service = fixture.build("poller-device-timing");
    let attempt = service.start_login().await.unwrap();
    let id = attempt.attempt_id.clone();
    let _events = attempt.events;
    service.run_device_login(&id).await;
    assert_eq!(
        fixture.device_poll_at(),
        vec![2, 4, 6, 10, 12],
        "first poll after the base interval, SlowDown doubles the next gap only"
    );
    assert_eq!(fixture.calls(Step::DevicePoll), 5);
    assert_eq!(fixture.calls(Step::DeviceBegin), 1);
}
