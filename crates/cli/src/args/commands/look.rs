//! Commands that look: status, lists, find, history, duplicates.

use super::flags::*;
use super::{Spec, spec};

pub(super) const STATUS: Spec = spec!(
    AppStatus,
    "status",
    "",
    Nothing,
    &[],
    "App, account and state of the index",
    "mypikpak status",
    false,
    false
);
pub(super) const QUOTA: Spec = spec!(
    Quota,
    "quota",
    "",
    Nothing,
    &[],
    "Space and transfer quota",
    "mypikpak quota --json",
    false,
    false
);
pub(super) const LS: Spec = spec!(
    Ls,
    "ls",
    "[folder]",
    AtMostOne,
    &[LIMIT, ALL_ROWS],
    "List a folder",
    "mypikpak ls /Movies --all",
    false,
    false
);
pub(super) const INFO: Spec = spec!(
    Info,
    "info",
    "<item>",
    One,
    &[],
    "Show one item",
    "mypikpak info /Movies/a.mkv",
    false,
    false
);
pub(super) const SEARCH: Spec = spec!(
    Search,
    "search",
    "<text>",
    One,
    &[TYPE, LIMIT, ALL_ROWS],
    "Find names in the index",
    "mypikpak search holiday --type video",
    false,
    false
);
pub(super) const FIND: Spec = spec!(
    Find,
    "find",
    "[folder]",
    AtMostOne,
    &[
        NAME, TYPE, LARGER, SMALLER, OLDER, NEWER, SORT, LIMIT, ALL_ROWS
    ],
    "Find items below a folder",
    "mypikpak find / --larger 2GB --older 2026-01-01",
    false,
    false
);
pub(super) const DUPLICATES: Spec = spec!(
    Duplicates,
    "duplicates",
    "[folder]",
    AtMostOne,
    &[DUPLICATES_LARGER, VERIFY, LIMIT],
    "Find duplicate files; nothing is deleted",
    "mypikpak duplicates / --larger 500MB",
    false,
    false
);
pub(super) const HISTORY: Spec = spec!(
    History,
    "history",
    "",
    Nothing,
    &[LIMIT],
    "Read the play history",
    "mypikpak history --limit 20",
    false,
    false
);
pub(super) const COMPLETION: Spec = spec!(
    Completion,
    "completion",
    "powershell",
    One,
    &[],
    "Print the completion script",
    "mypikpak completion powershell >> $PROFILE",
    false,
    false
);
pub(super) const HELP: Spec = spec!(
    Help,
    "help",
    "[command]",
    Words,
    &[],
    "Show help",
    "mypikpak help trash list",
    false,
    false
);
