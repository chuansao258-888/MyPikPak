use std::{collections::HashMap, sync::Mutex};

use mypikpak_core::session::{
    AuthLaunchTicket, AuthRemote, DeviceLoginPoll, DeviceLoginTicket, PortFuture, PortResult,
    VerifiedAccountTokens,
};
use mypikpak_core::sync;
use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, AttemptId},
};
use tokio::sync::oneshot;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AuthStep {
    Launch,
    BrowserReturn,
    Verify,
    Refresh,
}

#[derive(Clone, Copy, Default)]
pub enum Account {
    #[default]
    A,
    B,
}

impl Account {
    pub fn credential(self) -> VerifiedAccountTokens {
        let (scope, label) = match self {
            Self::A => ("synthetic-a", "合成账号 A"),
            Self::B => ("synthetic-b", "合成账号 B"),
        };
        VerifiedAccountTokens {
            account_scope: scope.into(),
            account_label: label.into(),
            access_token: format!("synthetic-access-{scope}"),
            refresh_token: format!("synthetic-refresh-{scope}"),
        }
    }
}

pub struct Pause {
    pub entered: oneshot::Receiver<()>,
    pub release: oneshot::Sender<()>,
}

type Gate = (oneshot::Sender<()>, oneshot::Receiver<()>);

#[derive(Clone, Copy, Default)]
struct Scenario {
    account: Account,
    error: Option<DomainError>,
}

#[derive(Default)]
struct Controls {
    next: Scenario,
    attempts: HashMap<String, Scenario>,
    /// R2 demo switch: the next `send_phone_code` marks its attempt as an
    /// unregistered phone, so `sign_in_phone_code` yields `PhoneNotRegistered`.
    unregistered_next: bool,
    registered: HashMap<String, bool>,
    /// R8: one-shot error on the next code submit; the attempt survives it.
    phone_submit_error: Option<DomainError>,
    /// R12 repro: error answered by the next N device polls (access_denied).
    device_poll_error: Option<DomainError>,
    device_poll_denials: u32,
    device_poll_scans: u32,
    /// Device attempts: (scenario, polls already made).
    devices: HashMap<String, (Scenario, u32)>,
    pauses: HashMap<AuthStep, Gate>,
    calls: HashMap<AuthStep, usize>,
    refresh_error: Option<DomainError>,
    refresh_generations: Option<HashMap<AccountScope, u64>>,
}

#[derive(Default)]
pub struct FakeAuth {
    controls: Mutex<Controls>,
    browser_return: Option<fn() -> PortFuture<'static, ()>>,
}

impl FakeAuth {
    pub fn with_refresh_rotation(self) -> Self {
        sync::lock(&self.controls).refresh_generations = Some(HashMap::new());
        self
    }

    pub fn with_browser_return(browser_return: fn() -> PortFuture<'static, ()>) -> Self {
        Self {
            browser_return: Some(browser_return),
            ..Self::default()
        }
    }

    pub fn next_login(&self, account: Account, error: Option<DomainError>) {
        sync::lock(&self.controls).next = Scenario { account, error };
    }

    /// Dev scenario (ruling R2): the next phone-code send is for a number that
    /// has no account; submitting its code fails with `PhoneNotRegistered`.
    pub fn next_phone_unregistered(&self) {
        sync::lock(&self.controls).unregistered_next = true;
    }

    /// Dev scenario (ruling R8): the next code submit fails (e.g. wrong code)
    /// but the verification attempt stays alive for a retry.
    pub fn fail_next_phone_submit(&self, error: DomainError) {
        sync::lock(&self.controls).phone_submit_error = Some(error);
    }

    pub fn fail_next_refresh(&self, error: DomainError) {
        sync::lock(&self.controls).refresh_error = Some(error);
    }

    /// R12 repro: the next device poll that would settle answers this error
    /// (e.g. AuthDenied for access_denied) instead of tokens.
    pub fn fail_next_device_poll(&self, error: DomainError) {
        let mut c = sync::lock(&self.controls);
        c.device_poll_error = Some(error);
        c.device_poll_denials = 2;
    }

    pub fn next_device_poll_scanned(&self) {
        sync::lock(&self.controls).device_poll_scans += 1;
    }

    pub fn calls(&self, step: AuthStep) -> usize {
        sync::lock(&self.controls)
            .calls
            .get(&step)
            .copied()
            .unwrap_or(0)
    }

    pub fn pause_next(&self, step: AuthStep) -> Pause {
        let (signal, entered) = oneshot::channel();
        let (release, wait) = oneshot::channel();
        assert!(
            sync::lock(&self.controls)
                .pauses
                .insert(step, (signal, wait))
                .is_none()
        );
        Pause { entered, release }
    }

    fn take_gate(controls: &mut Controls, step: AuthStep) -> Option<Gate> {
        *controls.calls.entry(step).or_default() += 1;
        controls.pauses.remove(&step)
    }
}

async fn wait_gate(gate: Option<Gate>) {
    if let Some((signal, wait)) = gate {
        let _ = signal.send(());
        let _ = wait.await;
    }
}

impl AuthRemote for FakeAuth {
    fn begin_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        Box::pin(async move {
            let (scenario, gate) = {
                let mut controls = sync::lock(&self.controls);
                let scenario = std::mem::take(&mut controls.next);
                if scenario.error != Some(DomainError::LaunchFailed) {
                    controls.attempts.insert(attempt_id.0.clone(), scenario);
                }
                (scenario, Self::take_gate(&mut controls, AuthStep::Launch))
            };
            wait_gate(gate).await;
            if scenario.error == Some(DomainError::LaunchFailed) {
                return Err(DomainError::LaunchFailed);
            }
            let gate = Self::take_gate(&mut sync::lock(&self.controls), AuthStep::BrowserReturn);
            let auto_return = self.browser_return;
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async move {
                    if gate.is_some() {
                        wait_gate(gate).await;
                    } else if let Some(auto_return) = auto_return {
                        auto_return().await;
                    }
                }),
            })
        })
    }

    fn verify_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
    ) -> PortResult<'a, VerifiedAccountTokens> {
        Box::pin(async move {
            let (scenario, gate) = {
                let mut controls = sync::lock(&self.controls);
                let scenario = controls
                    .attempts
                    .remove(&attempt_id.0)
                    .ok_or(DomainError::Cancelled)?;
                (scenario, Self::take_gate(&mut controls, AuthStep::Verify))
            };
            wait_gate(gate).await;
            scenario
                .error
                .map_or_else(|| Ok(scenario.account.credential()), Err)
        })
    }

    fn cancel_login<'a>(&'a self, attempt_id: &'a AttemptId) -> PortResult<'a, ()> {
        Box::pin(async move {
            let mut controls = sync::lock(&self.controls);
            controls.attempts.remove(&attempt_id.0);
            controls.devices.remove(&attempt_id.0);
            controls.registered.remove(&attempt_id.0);
            Ok(())
        })
    }

    fn sign_in_password<'a>(
        &'a self,
        username: &'a str,
        password: &'a str,
    ) -> PortResult<'a, VerifiedAccountTokens> {
        Box::pin(async move {
            if username.is_empty() || password.is_empty() {
                return Err(DomainError::InvalidInput);
            }
            let scenario = std::mem::take(&mut sync::lock(&self.controls).next);
            match scenario.error {
                Some(error) => Err(error),
                None => Ok(scenario.account.credential()),
            }
        })
    }

    fn send_phone_code<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
        phone: &'a str,
    ) -> PortResult<'a, ()> {
        Box::pin(async move {
            if phone.is_empty() {
                return Err(DomainError::InvalidInput);
            }
            let mut controls = sync::lock(&self.controls);
            let scenario = std::mem::take(&mut controls.next);
            if let Some(error) = scenario.error {
                return Err(error);
            }
            let unregistered = controls.unregistered_next;
            controls.unregistered_next = false;
            controls.attempts.insert(attempt_id.0.clone(), scenario);
            controls
                .registered
                .insert(attempt_id.0.clone(), !unregistered);
            Ok(())
        })
    }

    fn sign_in_phone_code<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
        code: &'a str,
    ) -> PortResult<'a, VerifiedAccountTokens> {
        Box::pin(async move {
            if code.is_empty() {
                return Err(DomainError::InvalidInput);
            }
            let mut controls = sync::lock(&self.controls);
            let scenario = *controls
                .attempts
                .get(&attempt_id.0)
                .ok_or(DomainError::Cancelled)?;
            // Ruling R2: an unregistered phone is terminal (and the fake, like
            // the real client, never signs anyone up): the attempt is cleared.
            if !controls
                .registered
                .get(&attempt_id.0)
                .copied()
                .unwrap_or(true)
            {
                controls.attempts.remove(&attempt_id.0);
                controls.registered.remove(&attempt_id.0);
                return Err(DomainError::PhoneNotRegistered);
            }
            // Ruling R8: a retryable failure keeps the attempt for the next
            // submit; only success consumes it.
            if let Some(error) = controls.phone_submit_error.take() {
                return Err(error);
            }
            if let Some(error) = scenario.error {
                return Err(error);
            }
            controls.attempts.remove(&attempt_id.0);
            controls.registered.remove(&attempt_id.0);
            Ok(scenario.account.credential())
        })
    }

    fn begin_device_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
    ) -> PortResult<'a, DeviceLoginTicket> {
        Box::pin(async move {
            let mut controls = sync::lock(&self.controls);
            let scenario = std::mem::take(&mut controls.next);
            if let Some(error) = scenario.error {
                return Err(error);
            }
            controls.devices.insert(attempt_id.0.clone(), (scenario, 0));
            Ok(DeviceLoginTicket {
                url: "https://example.invalid/device".into(),
                interval_secs: crate::limits::DEVICE_POLL_INTERVAL_SECS,
                expires_in_secs: 300,
            })
        })
    }

    fn poll_device_login<'a>(
        &'a self,
        attempt_id: &'a AttemptId,
    ) -> PortResult<'a, DeviceLoginPoll> {
        Box::pin(async move {
            let mut controls = sync::lock(&self.controls);
            let entry = controls
                .devices
                .get_mut(&attempt_id.0)
                .ok_or(DomainError::Cancelled)?;
            entry.1 += 1;
            // Dev flow sequence (LGN-05): first poll stays pending, the second
            // delivers tokens — the UI sees WaitingScan before it sees success.
            if entry.1 < 2 {
                return Ok(DeviceLoginPoll::Pending);
            }
            if controls.device_poll_scans > 0 {
                controls.device_poll_scans -= 1;
                return Ok(DeviceLoginPoll::Scanned);
            }
            let (scenario, _) = controls
                .devices
                .remove(&attempt_id.0)
                .ok_or(DomainError::Cancelled)?;
            if controls.device_poll_denials > 0 {
                controls.device_poll_denials -= 1;
                if let Some(error) = controls.device_poll_error {
                    return Err(error);
                }
            }
            match scenario.error {
                Some(error) => Err(error),
                None => Ok(DeviceLoginPoll::Authenticated(
                    scenario.account.credential(),
                )),
            }
        })
    }

    fn refresh_tokens<'a>(
        &'a self,
        scope: &'a AccountScope,
        refresh_token: &'a str,
    ) -> PortResult<'a, VerifiedAccountTokens> {
        Box::pin(async move {
            let (error, gate) = {
                let mut controls = sync::lock(&self.controls);
                (
                    controls.refresh_error.take(),
                    Self::take_gate(&mut controls, AuthStep::Refresh),
                )
            };
            wait_gate(gate).await;
            if let Some(error) = error {
                return Err(error);
            }
            let account = match scope.as_str() {
                "synthetic-a" => Account::A,
                "synthetic-b" => Account::B,
                _ => return Err(DomainError::AuthExpired),
            };
            let mut credential = account.credential();
            let mut controls = sync::lock(&self.controls);
            if let Some(generations) = &mut controls.refresh_generations {
                let generation = generations.entry(scope.clone()).or_default();
                let base = &credential.refresh_token;
                let current = if *generation == 0 {
                    base.clone()
                } else {
                    format!("{base}-{generation}")
                };
                if current != refresh_token {
                    return Err(DomainError::AuthExpired);
                }
                *generation += 1;
                credential.refresh_token = format!("{base}-{generation}");
            } else if credential.refresh_token != refresh_token {
                return Err(DomainError::AuthExpired);
            }
            Ok(credential)
        })
    }

    fn revoke_tokens<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _access_token: &'a str,
    ) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}
