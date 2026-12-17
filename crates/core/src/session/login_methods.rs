use std::time::Duration;

use mypikpak_domain::{
    error::DomainError,
    session::{AttemptId, SessionPhase},
};
use tokio::sync::watch;

use crate::session::{SessionService, ports::DeviceLoginPoll, state::LoginStep};

impl SessionService {
    pub async fn run_password_login(&self, id: &AttemptId, username: &str, password: &str) {
        let epoch = match self.attempt_epoch(id) {
            Some(epoch) => epoch,
            None => return,
        };
        if !self.advance_to_verifying(id, epoch) {
            return;
        }
        let result = match self.auth_remote() {
            Ok(remote) => remote.sign_in_password(username, password).await,
            Err(error) => Err(error),
        };
        self.complete_login_attempt(id, epoch, result).await;
    }

    pub async fn run_phone_start(&self, id: &AttemptId, phone: &str) {
        let Some(epoch) = self.attempt_epoch(id) else {
            return;
        };
        let result = match self.auth_remote() {
            Ok(remote) => remote.send_phone_code(id, phone).await,
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => {
                let _ = self.advance(id, epoch, SessionPhase::WaitingCode, LoginStep::WaitingCode);
            }
            Err(error) => {
                let mut state = self.state();
                if state.is_attempt(id, epoch) {
                    Self::fail_attempt(&mut state, error);
                }
            }
        }
    }

    pub async fn submit_login_code(&self, id: &AttemptId, code: &str) -> Result<(), DomainError> {
        let epoch = self.attempt_epoch(id).ok_or(DomainError::SessionChanged)?;
        if !self.advance_to_verifying(id, epoch) {
            return Err(DomainError::SessionChanged);
        }
        let result = self.auth_remote()?.sign_in_phone_code(id, code).await;
        match result {
            Ok(credential) => {
                self.complete_login_attempt(id, epoch, Ok(credential)).await;
                Ok(())
            }
            // R2: an unregistered phone is terminal, settled as a failed attempt.
            Err(error @ DomainError::PhoneNotRegistered) => {
                self.complete_login_attempt(id, epoch, Err(error)).await;
                Ok(())
            }
            // R8 (official `signInByVerifyCode`): a wrong code or any other
            // retryable failure is returned to the caller for the inline
            // notice; the attempt stays alive in WaitingCode so the same
            // verification_id can be retried, and no second CodeSent event
            // is emitted (the resend countdown must not reset).
            Err(error) => {
                self.revert_to_waiting_code(id, epoch);
                Err(error)
            }
        }
    }

    pub async fn run_device_login(&self, id: &AttemptId) {
        let Some((epoch, cancelled)) = self.attempt_cancel(id) else {
            return;
        };
        let remote = match self.auth_remote() {
            Ok(remote) => remote,
            Err(error) => {
                let mut state = self.state();
                if state.is_attempt(id, epoch) {
                    Self::fail_attempt(&mut state, error);
                }
                return;
            }
        };
        let ticket = match remote.begin_device_login(id).await {
            Ok(ticket) => ticket,
            Err(error) => {
                let mut state = self.state();
                if state.is_attempt(id, epoch) {
                    Self::fail_attempt(&mut state, error);
                }
                return;
            }
        };
        if !self.advance(
            id,
            epoch,
            SessionPhase::WaitingScan,
            LoginStep::QrReady {
                url: ticket.url,
                expires_in_secs: ticket.expires_in_secs,
            },
        ) {
            return;
        }
        struct DeviceLoginPoller<'a> {
            service: &'a SessionService,
            id: &'a AttemptId,
            epoch: u64,
            cancelled: watch::Receiver<bool>,
            base_interval: u64,
            interval_secs: u64,
            scanned: bool,
            slept_secs: u64,
            expires_in_secs: u64,
        }

        let base_interval = ticket.interval_secs.max(1);
        let mut poller = DeviceLoginPoller {
            service: self,
            id,
            epoch,
            cancelled,
            base_interval,
            interval_secs: base_interval,
            scanned: false,
            // The core clock seam forbids Instant in core; the poll budget is the
            // sum of the intervals actually slept (LGN-05 expiry).
            slept_secs: 0,
            expires_in_secs: ticket.expires_in_secs,
        };
        crate::shared::tasks::run_poller_with_state(
            &mut poller,
            crate::shared::tasks::PollSpec::new(0),
            |state, _poll| {
                Box::pin(async move {
                    if !state.service.advance(
                        state.id,
                        state.epoch,
                        SessionPhase::WaitingScan,
                        LoginStep::WaitingScan,
                    ) {
                        return crate::shared::tasks::PollTick::Stop;
                    }
                    // LGN-05: the interval sleep must end at once when the attempt is
                    // cancelled or the login window closes, not up to interval later.
                    let interval_secs = state.interval_secs;
                    tokio::select! {
                        woke = state.cancelled.changed() => {
                            if woke.is_err() || *state.cancelled.borrow_and_update() {
                                return crate::shared::tasks::PollTick::Stop;
                            }
                        }
                        _ = crate::shared::retry::sleep_for(Duration::from_secs(interval_secs)) => {
                            state.slept_secs =
                                state.slept_secs.saturating_add(interval_secs);
                        }
                    }
                    if state.service.attempt_epoch(state.id) != Some(state.epoch) {
                        return crate::shared::tasks::PollTick::Stop;
                    }
                    let service = state.service;
                    let id = state.id;
                    let epoch = state.epoch;
                    let outcome = match service.auth_remote() {
                        Ok(remote) => remote.poll_device_login(id).await,
                        Err(error) => Err(error),
                    };
                    match outcome {
                        Ok(DeviceLoginPoll::Pending) => {
                            state.interval_secs = state.base_interval;
                        }
                        Ok(DeviceLoginPoll::Scanned) => {
                            state.interval_secs = state.base_interval;
                            if !state.scanned {
                                state.scanned = true;
                                if !service.advance(
                                    id,
                                    epoch,
                                    SessionPhase::WaitingScan,
                                    LoginStep::QrScanned,
                                ) {
                                    return crate::shared::tasks::PollTick::Stop;
                                }
                            }
                        }
                        Ok(DeviceLoginPoll::SlowDown) => {
                            state.interval_secs = state.base_interval.saturating_mul(2);
                        }
                        Ok(DeviceLoginPoll::Authenticated(tokens)) => {
                            service.complete_login_attempt(id, epoch, Ok(tokens)).await;
                            return crate::shared::tasks::PollTick::Stop;
                        }
                        Err(error) => {
                            let mut state = service.state();
                            if state.is_attempt(id, epoch) {
                                SessionService::fail_attempt(&mut state, error);
                            }
                            return crate::shared::tasks::PollTick::Stop;
                        }
                    }
                    if state.slept_secs >= state.expires_in_secs {
                        let mut session_state = service.state();
                        if session_state.is_attempt(id, epoch) {
                            SessionService::fail_attempt(
                                &mut session_state,
                                DomainError::AuthExpired,
                            );
                        }
                        return crate::shared::tasks::PollTick::Stop;
                    }
                    crate::shared::tasks::PollTick::Idle
                })
            },
        )
        .await;
    }

    fn attempt_epoch(&self, id: &AttemptId) -> Option<u64> {
        let state = self.state();
        state
            .attempt
            .as_ref()
            .filter(|attempt| attempt.id == *id)
            .map(|attempt| attempt.epoch)
    }

    /// R8: phase-only revert published through the session projection; the
    /// attempt channel stays open and no `LoginStep` event is sent.
    fn revert_to_waiting_code(&self, id: &AttemptId, epoch: u64) {
        let mut state = self.state();
        if !state.is_attempt(id, epoch) {
            return;
        }
        state.phase = SessionPhase::WaitingCode;
        state.publish();
    }

    fn attempt_cancel(&self, id: &AttemptId) -> Option<(u64, watch::Receiver<bool>)> {
        let state = self.state();
        let attempt = state.attempt.as_ref().filter(|attempt| attempt.id == *id)?;
        Some((attempt.epoch, attempt.cancel.subscribe()))
    }
}
