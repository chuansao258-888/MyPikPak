//! Upload, download, transfers, offline tasks and subtitles.

use super::flags::*;
use super::{Spec, spec};

pub(super) const UPLOAD: Spec = spec!(
    Upload,
    "upload",
    "<local>... --to <folder>",
    OneOrMore,
    &[TO_FOLDER, ON_CONFLICT, WAIT, FOLLOW, DRY_RUN],
    "Upload files and folders",
    "mypikpak upload a.mkv --to /Movies --wait",
    true,
    false
);
pub(super) const DOWNLOAD: Spec = spec!(
    Download,
    "download",
    "<item>...",
    OneOrMore,
    &[FROM, TO_DIR, WAIT, FOLLOW, DRY_RUN],
    "Download items",
    "mypikpak download /Movies/a.mkv --to D:\\Videos",
    true,
    false
);
pub(super) const TRANSFERS_LIST: Spec = spec!(
    TransfersList,
    "transfers list",
    "",
    Nothing,
    &[TRANSFER_STATE, LIMIT, ALL_ROWS],
    "List the transfer queue",
    "mypikpak transfers list",
    false,
    false
);
pub(super) const TRANSFERS_PAUSE: Spec = spec!(
    TransfersPause,
    "transfers pause",
    "<id>...|--all",
    Ids,
    &[ALL_TRANSFERS, DRY_RUN],
    "Pause transfers",
    "mypikpak transfers pause --all",
    true,
    false
);
pub(super) const TRANSFERS_RESUME: Spec = spec!(
    TransfersResume,
    "transfers resume",
    "<id>...|--all",
    Ids,
    &[ALL_TRANSFERS, DRY_RUN],
    "Resume transfers",
    "mypikpak transfers resume --all",
    true,
    false
);
pub(super) const TRANSFERS_CANCEL: Spec = spec!(
    TransfersCancel,
    "transfers cancel",
    "<id>...|--all",
    Ids,
    &[ALL_TRANSFERS, YES, DRY_RUN],
    "Cancel transfers",
    "mypikpak transfers cancel t1 --yes",
    true,
    true
);
pub(super) const ADD: Spec = spec!(
    Add,
    "add",
    "<link>...|-",
    OneOrMore,
    &[TO_FOLDER, WAIT, DRY_RUN],
    "Add offline tasks; - reads links from stdin",
    "mypikpak add - --to /Movies",
    true,
    false
);
pub(super) const TASKS_LIST: Spec = spec!(
    TasksList,
    "tasks list",
    "",
    Nothing,
    &[STATE, LIMIT],
    "List offline tasks",
    "mypikpak tasks list --state failed",
    false,
    false
);
pub(super) const SUBTITLE: Spec = spec!(
    Subtitle,
    "subtitle",
    "<video>",
    One,
    &[TO_LANG, FROM_LANG, WAIT, FOLLOW, DRY_RUN],
    "Make an AI subtitle beside a video",
    "mypikpak subtitle /Movies/a.mkv --wait",
    true,
    false
);
