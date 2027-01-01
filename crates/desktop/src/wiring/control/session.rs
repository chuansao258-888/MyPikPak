//! CLI-R6 (F18): waits for session restoration within the plan budget, reports
//! `not_logged_in` or `captcha_required`, and lets only `status` proceed without
//! a session.

use std::{future::Future, pin::Pin, time::Duration};

use mypikpak_domain::{
    control::{ControlError, ControlErrorCode, ControlRequest},
    error::DomainError,
};

use super::errors::{fixed_error, to_control_error};

/// Cold-start wait limit for session restoration before answering `not_logged_in`.
pub use crate::limits::CONTROL_SESSION_WAIT;

/// Result of waiting for the session on a control request.
// reuse-ignore: control-pipe session outcome; playback history SessionState is a different record
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionState {
    Ready {
        account: Option<String>,
        account_scope: Option<String>,
        session_id: Option<String>,
    },
    SignedOut,
    CaptchaRequired,
    Failed(DomainError),
}

/// Verified session identity handed to request dispatch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionIdentity {
    pub account: Option<String>,
    pub account_scope: Option<String>,
    pub session_id: Option<String>,
}

/// Minimal session view required by control dispatch so tests need no `AppState`.
pub trait SessionCheck: Send + Sync {
    // reuse-ignore: control-pipe wait for restore; SessionService::wait_restored is the service method
    fn wait_restored(&self) -> Pin<Box<dyn Future<Output = SessionState> + Send + '_>>;
    // reuse-ignore: reads the control-pipe captcha flag; AppSessionCheck::captcha_required delegates here
    fn captcha_required(&self) -> bool;
}

/// Ensures a request has the session state it requires (CLI-R6).
// reuse-ignore: CLI-R6 session gate before dispatch; status may proceed signed out
pub async fn require_session(
    request: &ControlRequest,
    check: &dyn SessionCheck,
    wait_limit: Duration,
) -> Result<SessionIdentity, ControlError> {
    let is_status = matches!(request, ControlRequest::AppStatus);

    let state = match tokio::time::timeout(wait_limit, check.wait_restored()).await {
        Ok(state) => state,
        Err(_) => {
            if check.captcha_required() {
                SessionState::CaptchaRequired
            } else {
                SessionState::SignedOut
            }
        }
    };

    if is_status {
        return Ok(match state {
            SessionState::Ready {
                account,
                account_scope,
                session_id,
            } => SessionIdentity {
                account,
                account_scope,
                session_id,
            },
            SessionState::SignedOut | SessionState::CaptchaRequired | SessionState::Failed(_) => {
                SessionIdentity {
                    account: None,
                    account_scope: None,
                    session_id: None,
                }
            }
        });
    }

    if check.captcha_required() {
        return Err(fixed_error(ControlErrorCode::CaptchaRequired));
    }

    match state {
        SessionState::Ready {
            account,
            account_scope,
            session_id,
        } => Ok(SessionIdentity {
            account,
            account_scope,
            session_id,
        }),
        SessionState::CaptchaRequired => Err(fixed_error(ControlErrorCode::CaptchaRequired)),
        SessionState::SignedOut => Err(fixed_error(ControlErrorCode::NotLoggedIn)),
        SessionState::Failed(error) => Err(to_control_error(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use tokio::sync::Notify;

    struct WaitingSession {
        ready: Arc<Notify>,
        state: SessionState,
        captcha: bool,
        waited: Arc<AtomicBool>,
    }

    impl SessionCheck for WaitingSession {
        fn wait_restored(&self) -> Pin<Box<dyn Future<Output = SessionState> + Send + '_>> {
            let ready = Arc::clone(&self.ready);
            let waited = Arc::clone(&self.waited);
            let state = self.state.clone();
            Box::pin(async move {
                waited.store(true, Ordering::Release);
                ready.notified().await;
                state
            })
        }

        fn captcha_required(&self) -> bool {
            self.captcha
        }
    }

    struct ImmediateSession {
        state: SessionState,
        captcha: bool,
    }

    impl SessionCheck for ImmediateSession {
        fn wait_restored(&self) -> Pin<Box<dyn Future<Output = SessionState> + Send + '_>> {
            let state = self.state.clone();
            Box::pin(async move { state })
        }

        fn captcha_required(&self) -> bool {
            self.captcha
        }
    }

    #[tokio::test]
    async fn cli_r6_a_command_waits_for_the_session_and_then_says_not_logged_in() {
        let ready = Arc::new(Notify::new());
        let waited = Arc::new(AtomicBool::new(false));
        let check = Arc::new(WaitingSession {
            ready: Arc::clone(&ready),
            state: SessionState::SignedOut,
            captcha: false,
            waited: Arc::clone(&waited),
        });

        let task_check = Arc::clone(&check);
        let task = tokio::spawn(async move {
            require_session(
                &ControlRequest::Quota,
                task_check.as_ref(),
                Duration::from_secs(2),
            )
            .await
        });

        // Wait until the check has entered wait_restored, then release it.
        while !waited.load(Ordering::Acquire) {
            tokio::task::yield_now().await;
        }
        assert!(!task.is_finished());
        ready.notify_one();

        let error = task.await.unwrap().expect_err("signed out must fail");
        assert_eq!(error.code, ControlErrorCode::NotLoggedIn);
        assert!(error.hint.contains("MyPikPak"));

        // Status still works without a session.
        let status_check = ImmediateSession {
            state: SessionState::SignedOut,
            captcha: false,
        };
        let identity = require_session(
            &ControlRequest::AppStatus,
            &status_check,
            Duration::from_secs(1),
        )
        .await
        .expect("status works signed out");
        assert_eq!(identity.account, None);
        assert_eq!(identity.session_id, None);
    }

    #[tokio::test]
    async fn cli_r6_an_open_human_check_is_told() {
        let check = ImmediateSession {
            state: SessionState::SignedOut,
            captcha: true,
        };
        let error = require_session(&ControlRequest::Quota, &check, Duration::from_secs(1))
            .await
            .expect_err("captcha must block non-status commands");
        assert_eq!(error.code, ControlErrorCode::CaptchaRequired);
        assert!(error.hint.contains("MyPikPak"));

        let identity = require_session(&ControlRequest::AppStatus, &check, Duration::from_secs(1))
            .await
            .expect("status works during captcha");
        assert_eq!(identity.account, None);
    }

    #[tokio::test]
    async fn cli_r6_a_start_without_network_is_not_called_signed_out() {
        let check = ImmediateSession {
            state: SessionState::Failed(DomainError::NetworkFailed),
            captcha: false,
        };
        let error = require_session(&ControlRequest::Quota, &check, Duration::from_secs(1))
            .await
            .expect_err("network failure must be reported");
        assert_eq!(error.code, ControlErrorCode::NetworkFailed);

        // Status still succeeds without a session.
        let identity = require_session(&ControlRequest::AppStatus, &check, Duration::from_secs(1))
            .await
            .expect("status works when restore fails");
        assert_eq!(identity.account, None);

        // A noted human check still comes first even when restore failed.
        let captcha_check = ImmediateSession {
            state: SessionState::Failed(DomainError::NetworkFailed),
            captcha: true,
        };
        let captcha_error = require_session(
            &ControlRequest::Quota,
            &captcha_check,
            Duration::from_secs(1),
        )
        .await
        .expect_err("captcha must take precedence over restore failure");
        assert_eq!(captcha_error.code, ControlErrorCode::CaptchaRequired);
    }
}
