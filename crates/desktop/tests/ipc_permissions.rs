#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
// IPC surface contract tests split by module (REF-1a); shared fixtures live in
// `ipc_common` and every aspect file below is one `mod` of this test binary.
#[path = "ipc_common/mod.rs"]
mod ipc_common;

#[path = "ipc_permissions/acl1.rs"]
mod acl1;
#[path = "ipc_permissions/archive.rs"]
mod archive;
#[path = "ipc_permissions/capability.rs"]
mod capability;
#[path = "ipc_permissions/cloud.rs"]
mod cloud;
#[path = "ipc_permissions/collections.rs"]
mod collections;
#[path = "ipc_permissions/drive.rs"]
mod drive;
#[path = "ipc_permissions/drive_write.rs"]
mod drive_write;
#[path = "ipc_permissions/duplicates.rs"]
mod duplicates;
#[path = "ipc_permissions/library.rs"]
mod library;
#[path = "ipc_permissions/m7a.rs"]
mod m7a;
#[path = "ipc_permissions/net_page_snapshots.rs"]
mod net_page_snapshots;
#[path = "ipc_permissions/playback.rs"]
mod playback;
#[path = "ipc_permissions/session.rs"]
mod session;
#[path = "ipc_permissions/shares.rs"]
mod shares;
#[path = "ipc_permissions/tar_pack_refresh.rs"]
mod tar_pack_refresh;
#[path = "ipc_permissions/transfers.rs"]
mod transfers;
#[path = "ipc_permissions/transfers_lifecycle.rs"]
mod transfers_lifecycle;
#[path = "ipc_permissions/trash.rs"]
mod trash;
#[cfg(windows)]
#[path = "ipc_permissions/uploads.rs"]
mod uploads;
