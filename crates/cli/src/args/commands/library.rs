//! Library, scrape and organize commands.

use super::flags::*;
use super::{Spec, spec};

pub(super) const ROOTS: Spec = spec!(
    LibraryRoots,
    "library roots",
    "",
    Nothing,
    &[],
    "List the library folders",
    "mypikpak library roots",
    false,
    false
);
pub(super) const ADD: Spec = spec!(
    LibraryAdd,
    "library add",
    "<folder>...",
    OneOrMore,
    &[DRY_RUN],
    "Add folders to the library",
    "mypikpak library add /Films --dry-run",
    true,
    false
);
pub(super) const REMOVE: Spec = spec!(
    LibraryRemove,
    "library remove",
    "<folder>",
    One,
    &[YES, DRY_RUN],
    "Take a folder out of the library; the folder stays in the drive",
    "mypikpak library remove /Films --yes",
    true,
    true
);
pub(super) const WORKS: Spec = spec!(
    LibraryWorks,
    "library works",
    "",
    Nothing,
    &[
        TEXT,
        ACTOR,
        super::flags::TAG,
        DIRECTOR,
        SERIES,
        STUDIO,
        LABEL,
        WORK_STATE,
        SUBTITLE,
        WORK_SORT,
        LIMIT,
        ALL_ROWS
    ],
    "List library works",
    "mypikpak library works --actor A --sort date",
    false,
    false
);
pub(super) const INFO: Spec = spec!(
    LibraryInfo,
    "library info",
    "<work>",
    One,
    &[],
    "Show one library work",
    "mypikpak library info /Films/A",
    false,
    false
);
pub(super) const NAMES: Spec = spec!(
    LibraryNames,
    "library names",
    "<kind> [text]",
    OneOrTwo,
    &[LIMIT],
    "List actor, tag, director, series, studio or label names",
    "mypikpak library names actor",
    false,
    false
);
pub(super) const TAG: Spec = spec!(
    LibraryTag,
    "library tag",
    "<work>...",
    OneOrMore,
    &[super::flags::ADD, super::flags::REMOVE, DRY_RUN],
    "Add or take off tags of works",
    "mypikpak library tag /Films/A --add keep",
    true,
    false
);
pub(super) const TAG_RENAME: Spec = spec!(
    LibraryTagRename,
    "library tag-rename",
    "<tag> <name>",
    Two,
    &[YES, DRY_RUN],
    "Rename a tag",
    "mypikpak library tag-rename old new --yes",
    true,
    true
);
pub(super) const CODE: Spec = spec!(
    LibraryCode,
    "library code",
    "<work> <code>",
    OneOrTwo,
    &[CLEAR, DRY_RUN],
    "Set or clear the code of a work",
    "mypikpak library code /Films/A ABC-1",
    true,
    false
);
pub(super) const SYNC: Spec = spec!(
    LibrarySync,
    "library sync",
    "",
    Nothing,
    &[DRY_RUN],
    "Sync the library",
    "mypikpak library sync --dry-run",
    true,
    false
);
pub(super) const SCRAPE: Spec = spec!(
    LibraryScrape,
    "library scrape",
    "<work>...",
    OneOrMore,
    &[WAIT, DRY_RUN],
    "Look up works and keep a plan",
    "mypikpak library scrape /Films/A --wait",
    true,
    false
);
pub(super) const SCRAPE_RESULTS: Spec = spec!(
    LibraryScrapeResults,
    "library scrape-results",
    "[job]",
    AtMostOne,
    &[LIMIT],
    "Show the scrape plan",
    "mypikpak library scrape-results",
    false,
    false
);
pub(super) const SCRAPE_CHOOSE: Spec = spec!(
    LibraryScrapeChoose,
    "library scrape-choose",
    "<job> <work> <candidate>",
    OneOrMore,
    &[DRY_RUN],
    "Choose one scrape candidate",
    "mypikpak library scrape-choose j1 /Films/A c2",
    true,
    false
);
pub(super) const SCRAPE_APPLY: Spec = spec!(
    LibraryScrapeApply,
    "library scrape-apply",
    "<job> [<work>...]",
    OneOrMore,
    &[OVERWRITE_COVER, SUBTITLES, YES, WAIT, DRY_RUN],
    "Write a scrape plan",
    "mypikpak library scrape-apply j1 --yes --wait",
    true,
    true
);
pub(super) const ORGANIZE: Spec = spec!(
    LibraryOrganize,
    "library organize",
    "<work>... --to <folder>",
    OneOrMore,
    &[TO_FOLDER, ALL_TOGETHER, DRY_RUN],
    "Plan how works move",
    "mypikpak library organize /Films/A --to /Sorted --dry-run",
    true,
    false
);
pub(super) const ORGANIZE_RUN: Spec = spec!(
    LibraryOrganizeRun,
    "library organize-run",
    "<plan>",
    One,
    &[ROWS, YES, WAIT, DRY_RUN],
    "Run an organize plan",
    "mypikpak library organize-run p1 --yes --wait",
    true,
    true
);
pub(super) const ORGANIZE_STATUS: Spec = spec!(
    LibraryOrganizeStatus,
    "library organize-status",
    "",
    Nothing,
    &[],
    "Show the organize work",
    "mypikpak library organize-status",
    false,
    false
);
pub(super) const ORGANIZE_STOP: Spec = spec!(
    LibraryOrganizeStop,
    "library organize-stop",
    "",
    Nothing,
    &[DRY_RUN],
    "Stop the organize work",
    "mypikpak library organize-stop",
    true,
    false
);
pub(super) const ORGANIZE_RESUME: Spec = spec!(
    LibraryOrganizeResume,
    "library organize-resume",
    "",
    Nothing,
    &[DRY_RUN],
    "Resume the organize work",
    "mypikpak library organize-resume",
    true,
    false
);
pub(super) const ORGANIZE_UNDO: Spec = spec!(
    LibraryOrganizeUndo,
    "library organize-undo",
    "",
    Nothing,
    &[YES, WAIT, DRY_RUN],
    "Undo the last organize run",
    "mypikpak library organize-undo --yes --wait",
    true,
    true
);
