use std::{collections::HashMap, sync::Mutex};

use mypikpak_core::session::{
    AuthLaunchTicket, AuthRemote, PortFuture, PortResult, VerifiedAccountTokens,
};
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
    pub fn with_refresh_rotation(mut self) -> Self {
        self.controls.get_mut().unwrap().refresh_generations = Some(HashMap::new());
        self
    }

    pub fn with_browser_return(browser_return: fn() -> PortFuture<'static, ()>) -> Self {
        Self {
            browser_return: Some(browser_return),
            ..Self::default()
        }
    }

    pub fn next_login(&self, account: Account, error: Option<DomainError>) {
        self.controls.lock().unwrap().next = Scenario { account, error };
    }

    pub fn fail_next_refresh(&self, error: DomainError) {
        self.controls.lock().unwrap().refresh_error = Some(error);
    }

    pub fn calls(&self, step: AuthStep) -> usize {
        self.controls
            .lock()
            .unwrap()
            .calls
            .get(&step)
            .copied()
            .unwrap_or(0)
    }

    pub fn pause_next(&self, step: AuthStep) -> Pause {
        let (signal, entered) = oneshot::channel();
        let (release, wait) = oneshot::channel();
        assert!(
            self.controls
                .lock()
                .unwrap()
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
                let mut controls = self.controls.lock().unwrap();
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
            let gate = Self::take_gate(&mut self.controls.lock().unwrap(), AuthStep::BrowserReturn);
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
                let mut controls = self.controls.lock().unwrap();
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
            self.controls.lock().unwrap().attempts.remove(&attempt_id.0);
            Ok(())
        })
    }

    fn refresh_tokens<'a>(
        &'a self,
        scope: &'a AccountScope,
        refresh_token: &'a str,
    ) -> PortResult<'a, VerifiedAccountTokens> {
        Box::pin(async move {
            let (error, gate) = {
                let mut controls = self.controls.lock().unwrap();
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
            let mut controls = self.controls.lock().unwrap();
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
