//! The named pipe of the command line (CLI-R3): this user only, no remote
//! clients, frames of a length (u32, little endian) and JSON, at most
//! `CONTROL_FRAME_MAX_BYTES`. It knows no service; `wiring::control` answers.

pub use crate::limits::{CONTROL_ANSWER_KEEP, CONTROL_MAX_CONNECTIONS};
