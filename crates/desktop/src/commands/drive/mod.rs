use mypikpak_core::{
    drive::{
        COPY_OPERATION, CREATE_FOLDER_OPERATION, FACET_OPERATION, GET_OPERATION, LIST_OPERATION,
        MOVE_OPERATION, RENAME_OPERATION, STAR_OPERATION,
    },
    thumbnails::ThumbnailCancelToken,
};
use mypikpak_domain::drive::{EntryId, EntryKind};
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    ipc::{
        command::{
            WindowScope, reconcile_mutation_command, require_scope, run_blocking, timed_command,
        },
        dto::{
            CreateFolderResultDto, DriveBatchInputDto, DriveBatchResultDto,
            DriveCancelThumbnailsInputDto, DriveChangeDto, DriveCreateFolderInputDto,
            DriveDisplayListInputDto, DriveDisplayListOutputDto, DriveDisplaySetInputDto,
            DriveEntryDetailDto, DriveFolderPreviewsInputDto, DriveFoldersDto,
            DriveForceSyncInputDto, DriveGetInputDto, DriveListFacetInputDto,
            DriveListFoldersInputDto, DriveListInputDto, DrivePageDto, DrivePreviewChildDto,
            DriveRenameInputDto, DriveSetStarredInputDto, DriveSubscribeChangesInputDto,
            DriveThumbnailHandleDto, DriveThumbnailHandlesInputDto, FolderDisplayModeDto,
            ReconcileInputDto, ReconcileResultDto, RenameResultDto,
        },
        error::{DriveContext, IpcError},
    },
    wiring::{AppState, StreamKind, thumb_handle_url},
};

const ROOT_LABEL: &str = "全部文件";
const INITIAL_PREVIEW_FOLDERS: usize = 48;
const CANCEL_THUMBNAILS_OPERATION: &str = "drive.thumbnails.cancel";
const DISPLAY_SET_OPERATION: &str = "drive.display.set";
const RECONCILE_MUTATION_OPERATION: &str = "drive.reconcile_mutation";

pub(crate) mod display;
pub(crate) mod preview;
pub(crate) mod read;
pub(crate) mod transfer;
pub(crate) mod write;

pub use display::*;
pub use preview::*;
pub use read::*;
pub use transfer::*;
pub use write::*;

#[cfg(test)]
use read::inline_preview_folder_ids;
use write::{mutation_unknown_error, target_label};
