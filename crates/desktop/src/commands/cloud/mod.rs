use std::collections::HashMap;

use mypikpak_core::cloud::{
    CLOUD_CREATE_OPERATION as CREATE_OPERATION, CLOUD_LIST_OPERATION as LIST_OPERATION,
    CLOUD_REMOVE_OPERATION as REMOVE_OPERATION, CLOUD_STATUS_OPERATION as RECONCILE_OPERATION,
    CloudCreateInput as CoreCloudCreateInput, CloudCreateLine, CloudEvent, ReconcileOutcome,
    TAR_CREATE_OPERATION, TAR_STATUS_OPERATION, TAR_UNPACK_OPERATION, TarCreateInput,
    precheck::{LinkInput, MAX_PRECHECK_LINES, TorrentInput, precheck_lines},
    state::MAX_CLOUD_LINES,
};
use mypikpak_core::share::SHARE_RESOLVE_OPERATION;
use mypikpak_core::thumbnails::ThumbnailCancelToken;
use mypikpak_domain::{
    cloud::{CloudTaskKind, TarAction, TarPackRequest},
    drive::EntryId,
    error::DomainError,
    transfers::OperationId,
};
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    commands::page_snapshot::{load_page_snapshot, save_page_snapshot},
    ipc::{
        command::{WindowScope, require_scope, timed_command},
        dto::{
            ClipboardLinkKindDto, ClipboardMagnetDto, ClipboardMagnetHitDto, ClipboardShareDto,
            CloudAdmissionDto, CloudClearInput, CloudClearResultDto, CloudClipboardInput,
            CloudCreateInput, CloudListInput, CloudListingDto, CloudPickTorrentInput,
            CloudPollingDto, CloudPollingInput, CloudPrecheckInput, CloudReconcileInput,
            CloudReconcileOutcomeDto, CloudReconcileResultDto, CloudRemoveInput,
            CloudRemoveResultDto, CloudSnapshotDto, CloudSubscribeInput, CloudTasksSnapshotInput,
            LineCheckDto, TarCreateInputDto, TarCreateResultDto, TarStatusInputDto,
            TarTaskSnapshotDto, TarUnpackInputDto, TorrentPickDto,
        },
        error::IpcError,
    },
    wiring::{AppState, StreamKind, thumb_handle_url},
};

const PAGE_SNAPSHOT_KEY: &str = "cloud:first";

const PICK_TORRENT_OPERATION: &str = "cloud.pick_torrent";
const PRECHECK_OPERATION: &str = "cloud.precheck_links";
const CLIPBOARD_OPERATION: &str = "cloud.read_clipboard_magnet";
const CLIPBOARD_SHARE_OPERATION: &str = "cloud.read_clipboard_share";
const CLIPBOARD_DETECT_OPERATION: &str = "cloud.detect_clipboard_magnet";
const TAKE_PENDING_OPERATION: &str = "cloud.take_pending_magnet";

pub(crate) mod popup;
pub(crate) mod preview;
pub(crate) mod read;
pub(crate) mod transfer;
pub(crate) mod write;

pub use popup::*;
pub use preview::*;
pub use read::*;
pub use transfer::*;
pub use write::*;

pub(super) async fn require_session(state: &AppState, expected: &str) -> Result<(), DomainError> {
    if expected.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    let projection = state.session.restore_or_get_session().await?;
    match projection.session {
        Some(session) if session.session_id == expected => Ok(()),
        _ => Err(DomainError::SessionChanged),
    }
}

/// CLIP-3b: the committed account scope, for a preview handle's ownership.
pub(crate) async fn session_account(
    state: &AppState,
    expected: &str,
) -> Result<String, DomainError> {
    let projection = state.session.restore_or_get_session().await?;
    match projection.session {
        Some(session) if session.session_id == expected => Ok(session.account_scope),
        _ => Err(DomainError::SessionChanged),
    }
}
