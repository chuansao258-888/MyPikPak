//! What the command line (`crates/cli`) and the app say to each other over the
//! pipe (`docs/plans/headless-cli.md`). Types only.
//!
//! One connection serves one command: the client sends [`ClientFrame::Hello`],
//! the app answers with [`AppFrame::Hello`], the client sends one
//! [`ClientFrame::Request`], and the app sends any number of
//! [`AppFrame::Event`] and one [`AppFrame::Reply`].

mod error;
mod place;
mod reply;
mod request;

pub use error::{ControlError, ControlErrorCode};
pub use place::{
    CONTROL_APP_IDENTIFIER, CONTROL_SWITCH_VALUE, control_pipe_name, control_switch_key,
};
pub use reply::{
    AppFrame, AppHello, ArchiveRow, CollectionRow, ControlData, ControlEvent, ControlOutcome,
    ControlReply, ControlRow, DuplicateRow, EntryRow, HistoryRow, ItemRow, NameRow, OrganizeRow,
    RootRow, ScrapeCandidate, ScrapeRow, ShareRow, TaskRow, TransferRow, WorkMore, WorkRow,
};
pub use request::{
    ClientFrame, ClientHello, ControlRequest, ControlSecret, ControlWait, ControlWrite, FindSort,
    OnConflict, RenamePair, TransferSelection,
};

/// Both sides must have the same number, else `version_mismatch`. It changes
/// with every change of a type in this module. Only the two hello types keep
/// their form for ever, because another version has to be able to read them.
pub const PROTOCOL_VERSION: u32 = 1;
