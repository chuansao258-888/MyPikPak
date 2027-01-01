//! The named pipe of the command line (CLI-R3): this user only, no remote
//! clients, frames of a length (u32, little endian) and JSON, at most
//! `CONTROL_FRAME_MAX_BYTES`. It knows no service; `wiring::control` answers.

pub use crate::limits::{
    CONTROL_ANSWER_KEEP, CONTROL_BUSY_WRITE_TIMEOUT, CONTROL_CLOSE_GRACE,
    CONTROL_INSTANCE_RETRY_POLICY, CONTROL_MAX_CONNECTIONS, CONTROL_PIPE_INSTANCE_HEADROOM,
};

mod frames;

pub use frames::{read_frame, write_frame};

#[cfg(windows)]
mod access;
#[cfg(windows)]
mod server;
#[cfg(windows)]
pub use access::{Access, OpenError, pipe_name, user_sid};
#[cfg(windows)]
pub use server::{Connection, ControlHandler, ControlServer};

#[cfg(test)]
#[cfg(windows)]
pub(crate) fn random_test_pipe_name(tag: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let suffix = crate::platform::clock::random_hash_tag(
        &[tag.as_bytes(), &pid.to_le_bytes(), &seq.to_le_bytes()],
        0x5a,
    );
    pipe_name(&format!("{tag}.{pid}.{seq}.{suffix}"))
}
