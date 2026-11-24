use std::sync::mpsc;

pub trait PowerPort: Send + Sync {
    fn set_active(&self, active: bool);
}

pub struct WindowsPowerPort {
    sender: mpsc::Sender<bool>,
}

impl WindowsPowerPort {
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            #[cfg(windows)]
            for active in receiver {
                use windows_sys::Win32::System::Power::{
                    ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
                };
                unsafe {
                    SetThreadExecutionState(if active {
                        ES_CONTINUOUS | ES_SYSTEM_REQUIRED
                    } else {
                        ES_CONTINUOUS
                    });
                }
            }
            #[cfg(not(windows))]
            for _ in receiver {}
            #[cfg(windows)]
            unsafe {
                windows_sys::Win32::System::Power::SetThreadExecutionState(
                    windows_sys::Win32::System::Power::ES_CONTINUOUS,
                );
            }
        });
        Self { sender }
    }
}

impl Default for WindowsPowerPort {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerPort for WindowsPowerPort {
    fn set_active(&self, active: bool) {
        let _ = self.sender.send(active);
    }
}
