//! CLI-R2: opens and closes the control pipe according to the allow switch.
//! The preference lands in a later step, so `control_allowed()` defaults to
//! `false` with a test override. Two quick calls to `set_allowed` always
//! converge to the last requested state.

use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_core::tasks::{TaskRegistry, TaskScope};
use tokio::sync::watch;

#[cfg(windows)]
use crate::platform::{
    control_pipe::{Access, ControlHandler, ControlServer, OpenError},
    diag::{DiagEvent, LogLevel, log_event},
};

static ALLOWED_OVERRIDE: AtomicBool = AtomicBool::new(false);
static HAS_OVERRIDE: AtomicBool = AtomicBool::new(false);

/// Reads whether command-line control is allowed (CLI-R2).
/// Returns `false` until the preference is wired in a later step.
// reuse-ignore: CLI allow switch defaulting to off until the preference lands
pub fn control_allowed() -> bool {
    if HAS_OVERRIDE.load(Ordering::Acquire) {
        ALLOWED_OVERRIDE.load(Ordering::Acquire)
    } else {
        false
    }
}

/// Test entry point for overriding `control_allowed()`.
#[cfg(test)]
pub fn set_control_allowed_for_test(allowed: Option<bool>) {
    match allowed {
        Some(value) => {
            ALLOWED_OVERRIDE.store(value, Ordering::Release);
            HAS_OVERRIDE.store(true, Ordering::Release);
        }
        None => {
            HAS_OVERRIDE.store(false, Ordering::Release);
            ALLOWED_OVERRIDE.store(false, Ordering::Release);
        }
    }
}

/// Serializes runtime open/close transitions so rapid toggles always converge
/// to the last requested value (CLI-R2).
pub struct ControlGate {
    desired_tx: watch::Sender<bool>,
    running_tx: watch::Sender<bool>,
}

impl ControlGate {
    /// Starts the gate reconciler on `registry`. Nothing opens until `set_allowed(true)`
    /// (or `initial == true`).
    #[cfg(windows)]
    // reuse-ignore: opens or closes ControlServer when the allow switch changes; ControlServer::open creates the pipe
    pub fn start(
        pipe_name: String,
        access: Arc<Access>,
        handler: Arc<dyn ControlHandler>,
        registry: TaskRegistry,
        scope: TaskScope,
        initial: bool,
    ) -> Self {
        let (desired_tx, mut desired_rx) = watch::channel(initial);
        let (running_tx, _running_rx) = watch::channel(false);
        let loop_running_tx = running_tx.clone();
        let loop_registry = registry.clone();
        let loop_scope = scope.clone();

        drop(registry.spawn("control.gate", scope, async move {
            let mut server: Option<ControlServer> = None;
            loop {
                let desired = *desired_rx.borrow_and_update();
                if desired && server.is_none() {
                    match ControlServer::open(
                        pipe_name.clone(),
                        Arc::clone(&access),
                        Arc::clone(&handler),
                        loop_registry.clone(),
                        loop_scope.clone(),
                    ) {
                        Ok(opened) => {
                            server = Some(opened);
                            let _ = loop_running_tx.send(true);
                        }
                        Err(error) => {
                            log_open_failure(&error);
                            let _ = loop_running_tx.send(false);
                        }
                    }
                } else if !desired && let Some(opened) = server.take() {
                    opened.close().await;
                    let _ = loop_running_tx.send(false);
                }

                if desired_rx.changed().await.is_err() {
                    break;
                }
            }
            if let Some(opened) = server.take() {
                opened.close().await;
                let _ = loop_running_tx.send(false);
            }
        }));

        Self {
            desired_tx,
            running_tx,
        }
    }

    #[cfg(not(windows))]
    // reuse-ignore: no-op control gate on platforms without a named pipe
    pub fn start(initial: bool) -> Self {
        let (desired_tx, _desired_rx) = watch::channel(initial);
        let (running_tx, _running_rx) = watch::channel(false);
        Self {
            desired_tx,
            running_tx,
        }
    }

    /// Requests that the control server be opened (`true`) or closed (`false`).
    /// Concurrent or back-to-back calls always end in the last requested state.
    // reuse-ignore: ControlGate allow-switch update; process set_allowed forwards here
    pub fn set_allowed(&self, allowed: bool) {
        self.desired_tx.send_replace(allowed);
    }

    /// Waits until the running state matches `expected` or the gate closes.
    // reuse-ignore: waits for the control gate running flag; session wait_restored is unrelated
    pub async fn wait_running(&self, expected: bool) {
        let mut rx = self.running_tx.subscribe();
        let _ = rx.wait_for(|value| *value == expected).await;
    }

    // reuse-ignore: reads whether the control pipe is currently open
    pub fn is_running(&self) -> bool {
        *self.running_tx.borrow()
    }
}

static PROCESS_GATE: OnceLock<ControlGate> = OnceLock::new();

// reuse-ignore: stores the process-wide ControlGate once at start
pub(super) fn install_process_gate(gate: ControlGate) {
    let _ = PROCESS_GATE.set(gate);
}

/// Opens or closes the process-wide control pipe at run time (CLI-R2).
// reuse-ignore: process-wide CLI allow switch; ControlGate::set_allowed is the instance method
pub fn set_allowed(allowed: bool) {
    if let Some(gate) = PROCESS_GATE.get() {
        gate.set_allowed(allowed);
    }
}

#[cfg(windows)]
// reuse-ignore: logs a control-pipe open failure; server log_open_error is the accept-loop helper
fn log_open_failure(error: &OpenError) {
    let code = match error {
        OpenError::Taken => "taken",
        OpenError::Failed(_) => "failed",
    };
    log_event(
        LogLevel::Warn,
        "control",
        &DiagEvent {
            op: "control.gate.open",
            code,
            elapsed_ms: None,
            fields: &[],
        },
    );
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use crate::platform::control_pipe::{Connection, user_sid};
    use std::{future::Future, pin::Pin, time::Duration};
    use tokio::net::windows::named_pipe::ClientOptions;

    const TEST_TIMEOUT: Duration = Duration::from_secs(3);

    struct NoopHandler;

    impl ControlHandler for NoopHandler {
        fn handle(&self, _connection: Connection) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(async {})
        }
    }

    fn random_name() -> String {
        crate::platform::control_pipe::random_test_pipe_name("gate")
    }

    #[tokio::test]
    async fn cli_r2_nothing_listens_until_it_is_allowed() {
        set_control_allowed_for_test(None);
        assert!(!control_allowed());

        let access = Arc::new(Access::new(&user_sid().unwrap()).unwrap());
        let name = random_name();
        let gate = ControlGate::start(
            name.clone(),
            access,
            Arc::new(NoopHandler),
            TaskRegistry::new(),
            TaskScope::named("test.gate"),
            control_allowed(),
        );

        assert!(!gate.is_running());
        assert!(ClientOptions::new().open(&name).is_err());

        // Rapid toggle: on then off ends closed.
        gate.set_allowed(true);
        gate.set_allowed(false);
        tokio::time::timeout(TEST_TIMEOUT, gate.wait_running(false))
            .await
            .unwrap();
        assert!(ClientOptions::new().open(&name).is_err());

        // Rapid toggle: off then on ends open.
        gate.set_allowed(false);
        gate.set_allowed(true);
        tokio::time::timeout(TEST_TIMEOUT, gate.wait_running(true))
            .await
            .unwrap();
        let client = ClientOptions::new().open(&name).expect("pipe must listen");
        drop(client);

        gate.set_allowed(false);
        tokio::time::timeout(TEST_TIMEOUT, gate.wait_running(false))
            .await
            .unwrap();
        assert!(ClientOptions::new().open(&name).is_err());
    }
}
