//! The only place that starts a program (SAI): full path inside the folder of
//! the parts, no window, below normal priority, in a job object that ends it
//! with the app, a time limit, its output read by us. `clippy.toml` bans
//! `Command::new` everywhere else; the one permitted call is
//! `spawn::engine_command`. SAI-R8: what a program prints never goes to the log.
#![cfg(windows)]

mod job;
mod output;
mod running;
mod spawn;

pub use running::{Output, Running};
pub use spawn::{EngineSpec, run, start};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// The path is not absolute, not a file or not inside the folder given.
    Refused,
    /// The program could not be started in a job of its own.
    Launch,
    TimedOut,
    /// Its end could not be observed.
    Lost,
}

#[cfg(test)]
mod tests;
