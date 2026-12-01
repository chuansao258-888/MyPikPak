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
        let Some((epoch, mut cancelled)) = self.attempt_cancel(id) else {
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
        let base_interval = ticket.interval_secs.max(1);
        let mut interval_secs = base_interval;
        let mut scanned = false;
        // The core clock seam forbids Instant in core; the poll budget is the
        // sum of the intervals actually slept (LGN-05 expiry).
        let mut slept_secs: u64 = 0;
        loop {
            if !self.advance(id, epoch, SessionPhase::WaitingScan, LoginStep::WaitingScan) {
                return;
            }
            // LGN-05: the interval sleep must end at once when the attempt is
            // cancelled or the login window closes, not up to interval later.
            tokio::select! {
                woke = cancelled.changed() => {
                    if woke.is_err() || *cancelled.borrow_and_update() {
                        return;
                    }
                }
                _ = tokio::time::sleep(Duration::from_secs(interval_secs)) => {
                    slept_secs = slept_secs.saturating_add(interval_secs);
                }
            }
            if self.attempt_epoch(id) != Some(epoch) {
                return;
            }
            let outcome = match self.auth_remote() {
                Ok(remote) => remote.poll_device_login(id).await,
                Err(error) => Err(error),
            };
            match outcome {
                Ok(DeviceLoginPoll::Pending) => interval_secs = base_interval,
                Ok(DeviceLoginPoll::Scanned) => {
                    interval_secs = base_interval;
                    if !scanned {
                        scanned = true;
                        if !self.advance(id, epoch, SessionPhase::WaitingScan, LoginStep::QrScanned)
                        {
                            return;
                        }
                    }
                }
                Ok(DeviceLoginPoll::SlowDown) => interval_secs = base_interval.saturating_mul(2),
                Ok(DeviceLoginPoll::Authenticated(tokens)) => {
                    self.complete_login_attempt(id, epoch, Ok(tokens)).await;
                    return;
                }
                Err(error) => {
                    let mut state = self.state();
                    if state.is_attempt(id, epoch) {
                        Self::fail_attempt(&mut state, error);
                    }
                    return;
                }
            }
            if slept_secs >= ticket.expires_in_secs {
                let mut state = self.state();
                if state.is_attempt(id, epoch) {
                    Self::fail_attempt(&mut state, DomainError::AuthExpired);
                }
                return;
            }
        }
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
