use mypikpak_core::transfers::ports::{
    CandidateState, CommitOutcome, DeleteOutcome, PreparedCommit, RevealOutcome, SegmentedWriter,
    StagingWriter, TransferFileSystem, TransferFuture,
};
use mypikpak_domain::{
    error::DomainError,
    transfers::{FileIdentity, FinalFile, PrivatePath, StagingFile, TransferId},
};

mod disabled;
pub use disabled::DisabledFs;

#[cfg(windows)]
mod windows_fs;
#[cfg(windows)]
pub use windows_fs::{Revealer, ShellRevealer, WindowsTransferFs};
