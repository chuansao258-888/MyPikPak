//! Drive, trash, star and archive commands.

use super::flags::*;
use super::{Spec, spec};

pub(super) const MKDIR: Spec = spec!(
    Mkdir,
    "mkdir",
    "<path>",
    One,
    &[PARENTS, DRY_RUN],
    "Make a folder",
    "mypikpak mkdir /Movies/2026 --parents",
    true,
    false
);
pub(super) const MV: Spec = spec!(
    Mv,
    "mv",
    "<item>... <folder>",
    ItemsAndFolder,
    &[FROM, DRY_RUN],
    "Move items",
    "mypikpak mv /a.mkv /b.mkv /Movies",
    true,
    false
);
pub(super) const CP: Spec = spec!(
    Cp,
    "cp",
    "<item>... <folder>",
    ItemsAndFolder,
    &[FROM, DRY_RUN],
    "Copy items",
    "mypikpak cp /a.mkv /Movies",
    true,
    false
);
pub(super) const RENAME: Spec = spec!(
    Rename,
    "rename",
    "<item> <name>",
    Two,
    &[FROM, DRY_RUN],
    "Rename an item",
    "mypikpak rename /a.mkv b.mkv",
    true,
    false
);
pub(super) const RM: Spec = spec!(
    Rm,
    "rm",
    "<item>...",
    OneOrMore,
    &[FROM, YES, DRY_RUN],
    "Move items to the trash",
    "mypikpak rm /Movies/a.mkv --yes",
    true,
    true
);
pub(super) const TRASH_LIST: Spec = spec!(
    TrashList,
    "trash list",
    "",
    Nothing,
    &[LIMIT],
    "List the trash",
    "mypikpak trash list",
    false,
    false
);
pub(super) const TRASH_RESTORE: Spec = spec!(
    TrashRestore,
    "trash restore",
    "<id>...",
    OneOrMore,
    &[DRY_RUN],
    "Take items out of the trash",
    "mypikpak trash restore VNabc",
    true,
    false
);
pub(super) const STAR: Spec = spec!(
    Star,
    "star",
    "<item>...",
    OneOrMore,
    &[DRY_RUN],
    "Star items",
    "mypikpak star /Movies/a.mkv",
    true,
    false
);
pub(super) const UNSTAR: Spec = spec!(
    Unstar,
    "unstar",
    "<item>...",
    OneOrMore,
    &[DRY_RUN],
    "Take the star off items",
    "mypikpak unstar /Movies/a.mkv",
    true,
    false
);
pub(super) const ARCHIVE_LIST: Spec = spec!(
    ArchiveList,
    "archive list",
    "<archive> [inner]",
    OneOrTwo,
    &[PASSWORD_STDIN, LIMIT],
    "List an archive in the drive",
    "mypikpak archive list /a.zip --password-stdin",
    false,
    false
);
pub(super) const ARCHIVE_STATUS: Spec = spec!(
    ArchiveStatus,
    "archive status",
    "<id>",
    One,
    &[],
    "Show an unpack operation",
    "mypikpak archive status operation-id",
    false,
    false
);
pub(super) const ARCHIVE_UNPACK: Spec = spec!(
    ArchiveUnpack,
    "archive unpack",
    "<archive>",
    One,
    &[TO_FOLDER, ONLY, PASSWORD_STDIN, WAIT, DRY_RUN],
    "Unpack an archive in the drive",
    "mypikpak archive unpack /a.zip --to /Movies --wait",
    true,
    false
);
