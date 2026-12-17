use std::sync::mpsc;

pub trait PowerPort: Send + Sync {
    fn set_active(&self, active: bool);
}

enum PowerCommand {
    SetActive(bool),
    Stop,
}

pub struct WindowsPowerPort {
    sender: mpsc::Sender<PowerCommand>,
}

impl WindowsPowerPort {
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        let stop_sender = sender.clone();
        let spawned = crate::platform::tasks::registry().spawn_os_thread_with_stop(
            "mypikpak-power",
            crate::platform::tasks::TaskScope::Global,
            move || {
                let _ = stop_sender.send(PowerCommand::Stop);
            },
            move || run_power_loop(receiver),
        );
        if spawned.is_err() {
            crate::platform::diag::log_event(
                crate::platform::diag::LogLevel::Warn,
                "power",
                &crate::platform::diag::DiagEvent {
                    op: "power.worker",
                    code: "spawn_failed",
                    elapsed_ms: None,
                    fields: &[],
                },
            );
        }
        Self { sender }
    }
}

fn run_power_loop(receiver: mpsc::Receiver<PowerCommand>) {
    #[cfg(windows)]
    for command in receiver {
        use windows_sys::Win32::System::Power::{
            ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
        };
        match command {
            PowerCommand::SetActive(active) => unsafe {
                SetThreadExecutionState(if active {
                    ES_CONTINUOUS | ES_SYSTEM_REQUIRED
                } else {
                    ES_CONTINUOUS
                });
            },
            PowerCommand::Stop => break,
        }
    }
    #[cfg(not(windows))]
    for command in receiver {
        if matches!(command, PowerCommand::Stop) {
            break;
        }
    }
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Power::SetThreadExecutionState(
            windows_sys::Win32::System::Power::ES_CONTINUOUS,
        );
    }
}

impl Default for WindowsPowerPort {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerPort for WindowsPowerPort {
    fn set_active(&self, active: bool) {
        let _ = self.sender.send(PowerCommand::SetActive(active));
    }
}
