//! The commands and their flags. The parser, the help and the completion read
//! this list.

mod drive;
mod flags;
mod library;
mod look;
mod queue;
mod shares;

pub(super) use flags::GLOBAL_FLAGS;

#[derive(Clone, Copy)]
pub(super) struct Flag {
    pub(super) name: &'static str,
    /// The name of the value, for a flag that takes one.
    pub(super) value: Option<&'static str>,
    pub(super) help: &'static str,
}

pub(super) const fn switch(name: &'static str, help: &'static str) -> Flag {
    Flag {
        name,
        value: None,
        help,
    }
}

pub(super) const fn valued(name: &'static str, value: &'static str, help: &'static str) -> Flag {
    Flag {
        name,
        value: Some(value),
        help,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    AppStatus,
    Quota,
    Ls,
    Info,
    Search,
    Find,
    Mkdir,
    Mv,
    Cp,
    Rename,
    Rm,
    TrashList,
    TrashRestore,
    Upload,
    Download,
    TransfersList,
    TransfersPause,
    TransfersResume,
    TransfersCancel,
    Add,
    TasksList,
    Subtitle,
    Star,
    Unstar,
    Duplicates,
    ArchiveList,
    ArchiveStatus,
    ArchiveUnpack,
    History,
    LibraryRoots,
    LibraryAdd,
    LibraryRemove,
    LibraryWorks,
    LibraryInfo,
    LibraryNames,
    LibraryTag,
    LibraryTagRename,
    LibraryCode,
    LibrarySync,
    LibraryScrape,
    LibraryScrapeResults,
    LibraryScrapeChoose,
    LibraryScrapeApply,
    LibraryOrganize,
    LibraryOrganizeRun,
    LibraryOrganizeStatus,
    LibraryOrganizeStop,
    LibraryOrganizeResume,
    LibraryOrganizeUndo,
    CollectionsList,
    CollectionsShow,
    CollectionsCreate,
    CollectionsRename,
    CollectionsMove,
    CollectionsAdd,
    CollectionsRemove,
    SharesList,
    SharesInfo,
    SharesCreate,
    SharesView,
    SharesSave,
    Completion,
    Help,
}

/// How many operands a command takes.
#[derive(Clone, Copy)]
pub(super) enum Operands {
    Nothing,
    AtMostOne,
    One,
    OneOrTwo,
    Two,
    OneOrMore,
    /// One or more items and then the folder.
    ItemsAndFolder,
    /// Ids, or none with `--all`.
    Ids,
    /// The words of a command, for `help`.
    Words,
}

#[derive(Clone, Copy)]
pub(crate) struct Spec {
    pub(super) kind: Kind,
    /// One or two words.
    pub(crate) name: &'static str,
    /// The operands as the help shows them.
    pub(super) synopsis: &'static str,
    pub(super) operands: Operands,
    pub(super) purpose: &'static str,
    pub(super) flags: &'static [Flag],
    pub(super) example: &'static str,
    /// The command writes.
    pub(crate) changes: bool,
    /// CLI-R8: the command asks, or the app may ask.
    pub(crate) asks: bool,
}

macro_rules! spec {
    ($kind:ident, $name:literal, $synopsis:literal, $operands:ident, $flags:expr,
     $purpose:literal, $example:literal, $changes:literal, $asks:literal) => {
        $crate::args::commands::Spec {
            kind: $crate::args::commands::Kind::$kind,
            name: $name,
            synopsis: $synopsis,
            operands: $crate::args::commands::Operands::$operands,
            purpose: $purpose,
            flags: $flags,
            example: $example,
            changes: $changes,
            asks: $asks,
        }
    };
}

pub(super) use spec;

pub(crate) const COMMANDS: &[Spec] = &[
    look::STATUS,
    look::QUOTA,
    look::LS,
    look::INFO,
    look::SEARCH,
    look::FIND,
    drive::MKDIR,
    drive::MV,
    drive::CP,
    drive::RENAME,
    drive::RM,
    drive::TRASH_LIST,
    drive::TRASH_RESTORE,
    queue::UPLOAD,
    queue::DOWNLOAD,
    queue::TRANSFERS_LIST,
    queue::TRANSFERS_PAUSE,
    queue::TRANSFERS_RESUME,
    queue::TRANSFERS_CANCEL,
    queue::ADD,
    queue::TASKS_LIST,
    queue::SUBTITLE,
    drive::STAR,
    drive::UNSTAR,
    look::DUPLICATES,
    drive::ARCHIVE_LIST,
    drive::ARCHIVE_STATUS,
    drive::ARCHIVE_UNPACK,
    look::HISTORY,
    library::ROOTS,
    library::ADD,
    library::REMOVE,
    library::WORKS,
    library::INFO,
    library::NAMES,
    library::TAG,
    library::TAG_RENAME,
    library::CODE,
    library::SYNC,
    library::SCRAPE,
    library::SCRAPE_RESULTS,
    library::SCRAPE_CHOOSE,
    library::SCRAPE_APPLY,
    library::ORGANIZE,
    library::ORGANIZE_RUN,
    library::ORGANIZE_STATUS,
    library::ORGANIZE_STOP,
    library::ORGANIZE_RESUME,
    library::ORGANIZE_UNDO,
    shares::COLLECTIONS_LIST,
    shares::COLLECTIONS_SHOW,
    shares::COLLECTIONS_CREATE,
    shares::COLLECTIONS_RENAME,
    shares::COLLECTIONS_MOVE,
    shares::COLLECTIONS_ADD,
    shares::COLLECTIONS_REMOVE,
    shares::SHARES_LIST,
    shares::SHARES_INFO,
    shares::SHARES_CREATE,
    shares::SHARES_VIEW,
    shares::SHARES_SAVE,
    look::COMPLETION,
    look::HELP,
];

// reuse-ignore: looks up a CLI command by its name in the command table
pub(super) fn find(name: &str) -> Option<&'static Spec> {
    COMMANDS.iter().find(|spec| spec.name == name)
}
