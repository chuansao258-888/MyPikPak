#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#![cfg(windows)]

//! TRF-D02 (audit #9): the Windows staging delete reports whether anything of
//! ours is left, and never touches a file whose identity differs.

use std::{path::Path, sync::Arc};

use mypikpak_core::transfers::ports::{DeleteOutcome, RevealOutcome, TransferFileSystem};
use mypikpak_desktop::platform::transfer_fs::{Revealer, WindowsTransferFs};
use mypikpak_domain::{
    error::DomainError,
    transfers::{FileIdentity, PrivatePath, StagingFile, TransferId},
};

struct NoReveal;

impl Revealer for NoReveal {
    fn reveal(&self, _path: &Path) -> Result<RevealOutcome, DomainError> {
        Ok(RevealOutcome::Revealed)
    }
}

fn foreign_identity() -> FileIdentity {
    FileIdentity {
        volume_serial: "synthetic-foreign-volume".into(),
        file_index: "synthetic-foreign-index".into(),
    }
}

#[tokio::test]
async fn trf_d02_windows_staging_delete_reports_the_outcome_by_identity() {
    let dir = tempfile::tempdir().unwrap();
    let files = WindowsTransferFs::new(dir.path().join("staging"), Arc::new(NoReveal));
    let id = TransferId("t-1".into());
    let staging = files.create_staging(&id, "owner-1").await.unwrap();
    let path = Path::new(&staging.path.0);
    assert!(path.exists(), "staging is created under the staging root");

    // A replacement at our staging path is not ours to delete.
    let replaced = StagingFile {
        identity: Some(foreign_identity()),
        ..staging.clone()
    };
    assert_eq!(
        files.delete_owned_staging(&replaced).await.unwrap(),
        DeleteOutcome::IdentityMismatch
    );
    assert!(path.exists(), "a file with a different identity stays");

    assert_eq!(
        files.delete_owned_staging(&staging).await.unwrap(),
        DeleteOutcome::Deleted
    );
    assert!(!path.exists());
    assert_eq!(
        files.delete_owned_staging(&staging).await.unwrap(),
        DeleteOutcome::Missing,
        "the second attempt reports the file as already gone"
    );

    // Outside the staging root there is never a file of ours.
    let outside = StagingFile {
        path: PrivatePath(
            dir.path()
                .join("outside.bin")
                .to_string_lossy()
                .into_owned(),
        ),
        owner: "owner-1".into(),
        identity: None,
    };
    std::fs::write(&outside.path.0, b"keep").unwrap();
    assert_eq!(
        files.delete_owned_staging(&outside).await.unwrap(),
        DeleteOutcome::Missing
    );
    assert!(Path::new(&outside.path.0).exists(), "untouched");
}
