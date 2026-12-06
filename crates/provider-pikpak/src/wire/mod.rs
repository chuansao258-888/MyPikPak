pub mod account;
pub mod error;
pub mod file;
pub mod flex;
pub mod links;
pub mod media;
pub mod page;
pub mod resumable;
pub mod share;
pub mod subtitle;
pub mod task;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireDecodeError {
    /// The payload shape is unusable as a whole (wrong envelope container or
    /// type), so the caller must fail the request.
    Invalid,
    /// One readable field is absent or unusable. Carries the field name only,
    /// never the value, so it can be printed in a `mypikpak-diag` line.
    Field(&'static str),
}

impl WireDecodeError {
    /// Redacted field-level reason for diagnostics.
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Invalid => "envelope",
            Self::Field(field) => field,
        }
    }
}

pub use account::{account_fields, space_quota, transfer_quota, vip_tier};
pub use error::{WireError, map_error};
pub use file::{FileWire, decode_detail, decode_detail_wire, decode_entry, decode_file};
pub use links::DownloadWire;
pub use media::{MediaLink, decode_media};
pub use page::{PageWire, decode_files, decode_page, decode_row_entries, next_token};
pub use resumable::ProbeWire;
pub use task::{TaskPageWire, TaskPhase, TaskWire, decode_task, decode_task_page};
