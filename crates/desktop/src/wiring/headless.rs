//! CLI-R4, CLI-R5: the app without a window.

pub use crate::limits::HEADLESS_IDLE_END;

/// CLI-R5: one source of work that keeps an app without a window alive, such as
/// open connections, transfers or an AI subtitle run. The app ends only when all
/// of them are at zero.
pub trait BusyGauge: Send + Sync {
    fn work_under_way(&self) -> usize;
}
