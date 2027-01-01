//! Collections and shares.

use super::flags::*;
use super::{Spec, spec};

pub(super) const COLLECTIONS_LIST: Spec = spec!(
    CollectionsList,
    "collections list",
    "",
    Nothing,
    &[],
    "List collections",
    "mypikpak collections list",
    false,
    false
);
pub(super) const COLLECTIONS_SHOW: Spec = spec!(
    CollectionsShow,
    "collections show",
    "<collection>",
    One,
    &[BELOW, LIMIT],
    "Show the items of a collection",
    "mypikpak collections show Films --below",
    false,
    false
);
pub(super) const COLLECTIONS_CREATE: Spec = spec!(
    CollectionsCreate,
    "collections create",
    "<name>",
    One,
    &[IN_COLLECTION, DRY_RUN],
    "Make a collection",
    "mypikpak collections create Films",
    true,
    false
);
pub(super) const COLLECTIONS_RENAME: Spec = spec!(
    CollectionsRename,
    "collections rename",
    "<collection> <name>",
    Two,
    &[DRY_RUN],
    "Rename a collection",
    "mypikpak collections rename Films Movies",
    true,
    false
);
pub(super) const COLLECTIONS_MOVE: Spec = spec!(
    CollectionsMove,
    "collections move",
    "<collection>",
    One,
    &[IN_COLLECTION, DRY_RUN],
    "Move a collection",
    "mypikpak collections move Films --in Archive",
    true,
    false
);
pub(super) const COLLECTIONS_ADD: Spec = spec!(
    CollectionsAdd,
    "collections add",
    "<collection> <item>...",
    OneOrMore,
    &[DRY_RUN],
    "Add items to a collection",
    "mypikpak collections add Films /a.mkv",
    true,
    false
);
pub(super) const COLLECTIONS_REMOVE: Spec = spec!(
    CollectionsRemove,
    "collections remove",
    "<collection> <item>...",
    OneOrMore,
    &[DRY_RUN],
    "Take items out of a collection; nothing is deleted",
    "mypikpak collections remove Films /a.mkv",
    true,
    false
);
pub(super) const SHARES_LIST: Spec = spec!(
    SharesList,
    "shares list",
    "",
    Nothing,
    &[LIMIT],
    "List shares",
    "mypikpak shares list",
    false,
    false
);
pub(super) const SHARES_INFO: Spec = spec!(
    SharesInfo,
    "shares info",
    "<id>",
    One,
    &[],
    "Show one share",
    "mypikpak shares info s1",
    false,
    false
);
pub(super) const SHARES_CREATE: Spec = spec!(
    SharesCreate,
    "shares create",
    "<item>...",
    OneOrMore,
    &[DAYS, UNTIL, PASSWORD, YES, DRY_RUN],
    "Make a share; the link is the answer",
    "mypikpak shares create /Movies/a.mkv --days 7 --yes",
    true,
    true
);
pub(super) const SHARES_VIEW: Spec = spec!(
    SharesView,
    "shares view",
    "<link> [folder]",
    OneOrTwo,
    &[PASSCODE_STDIN, LIMIT],
    "See a share of somebody else",
    "mypikpak shares view https://mypikpak.com/s/x --passcode-stdin",
    false,
    false
);
pub(super) const SHARES_SAVE: Spec = spec!(
    SharesSave,
    "shares save",
    "<link> [<id>...]",
    OneOrMore,
    &[PASSCODE_STDIN, TO_FOLDER, DRY_RUN],
    "Save a share of somebody else",
    "mypikpak shares save https://mypikpak.com/s/x --to /Saved",
    true,
    false
);
