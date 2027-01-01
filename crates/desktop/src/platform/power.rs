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
        let spawned = crate::wiring::registry().spawn_os_thread_with_stop(
            "mypikpak-power",
            mypikpak_core::tasks::TaskScope::Global,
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

/// Reads the current battery percentage when running on battery power.
/// Returns `None` on mains, without a battery, or when the state is unknown (SAI-R9).
pub fn battery_percent() -> Option<u8> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

        let mut status = SYSTEM_POWER_STATUS {
            ACLineStatus: 0,
            BatteryFlag: 0,
            BatteryLifePercent: 0,
            SystemStatusFlag: 0,
            BatteryLifeTime: 0,
            BatteryFullLifeTime: 0,
        };
        // SAFETY: `status` is a valid writable `SYSTEM_POWER_STATUS` struct.
        if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
            return None;
        }
        battery_percent_of(
            status.ACLineStatus,
            status.BatteryFlag,
            status.BatteryLifePercent,
        )
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Pure conversion of Win32 `SYSTEM_POWER_STATUS` fields (SAI-R9).
pub fn battery_percent_of(
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
) -> Option<u8> {
    // ACLineStatus: 0 = offline (battery), 1 = online (mains), 255 = unknown.
    if ac_line_status != 0 {
        return None;
    }
    // BatteryFlag: 0x80 = no system battery, 255 = unknown.
    if battery_flag == u8::MAX || (battery_flag & 0x80) != 0 {
        return None;
    }
    (battery_life_percent <= 100).then_some(battery_life_percent)
}
