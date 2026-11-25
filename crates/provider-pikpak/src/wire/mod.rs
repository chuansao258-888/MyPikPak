pub mod error;
pub mod file;
pub mod flex;
pub mod links;
pub mod page;
pub mod resumable;
pub mod share;
pub mod task;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireDecodeError {
    Invalid,
}

pub use error::{WireError, map_error};
pub use file::{FileWire, decode_detail, decode_entry, decode_file};
pub use links::DownloadWire;
pub use page::{PageWire, decode_files, decode_page, next_token};
pub use resumable::ProbeWire;
pub use task::{TaskPageWire, TaskPhase, TaskWire, decode_task, decode_task_page};
