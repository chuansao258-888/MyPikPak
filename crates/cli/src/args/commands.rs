//! The commands of the first version and their flags.

pub(super) struct Flag {
    pub(super) name: &'static str,
    /// The name of the value, for a flag that takes one.
    pub(super) value: Option<&'static str>,
    pub(super) help: &'static str,
}

const fn switch(name: &'static str, help: &'static str) -> Flag {
    Flag {
        name,
        value: None,
        help,
    }
}

const fn valued(name: &'static str, value: &'static str, help: &'static str) -> Flag {
    Flag {
        name,
        value: Some(value),
        help,
    }
}

const JSON: Flag = switch("--json", "Print one JSON document");
const TIMEOUT: Flag = valued("--timeout", "s", "Give up waiting after s seconds");
const NO_LAUNCH: Flag = switch("--no-launch", "Do not start MyPikPak");
const HELP: Flag = switch("--help", "Show help");
const VERSION: Flag = switch("--version", "Show the version");
pub(super) const GLOBAL_FLAGS: &[Flag] = &[JSON, TIMEOUT, NO_LAUNCH, HELP, VERSION];

const LIMIT: Flag = valued("--limit", "n", "At most n rows (100)");
const ALL_ROWS: Flag = switch("--all", "Every row");
const TYPE: Flag = valued(
    "--type",
    "type",
    "starred, audio, image, video, folder, shared or uploaded",
);
const PARENTS: Flag = switch("--parents", "Make missing parent folders too");
const DRY_RUN: Flag = switch("--dry-run", "Only list what would happen");
const YES: Flag = switch("--yes", "Do not ask");
const TO_FOLDER: Flag = valued("--to", "folder", "The folder in the drive");
const TO_DIR: Flag = valued("--to", "dir", "Local folder (the one of the settings)");
const ON_CONFLICT: Flag = valued(
    "--on-conflict",
    "mode",
    "Taken names: skip, keep-both or fail (fail)",
);
const WAIT: Flag = switch("--wait", "Wait until the work has ended");
const FOLLOW: Flag = switch("--follow", "Wait and show every change");
const ALL_TRANSFERS: Flag = switch("--all", "Every transfer");
const STATE: Flag = valued(
    "--state",
    "state",
    "queued, running, paused, completed, failed, removed or outcome_unknown",
);
const TO_LANG: Flag = valued("--to-lang", "lang", "Language of the subtitle (zh)");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Status,
    Quota,
    Ls,
    Info,
    Search,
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
    Completion,
    Help,
}

/// How many operands a command takes.
#[derive(Clone, Copy)]
pub(super) enum Operands {
    Nothing,
    AtMostOne,
    One,
    Two,
    OneOrMore,
    /// One or more items and then the folder.
    ItemsAndFolder,
    /// Ids, or none with `--all`.
    Ids,
    /// The words of a command, for `help`.
    Words,
}

pub(super) struct Spec {
    pub(super) kind: Kind,
    /// One or two words.
    pub(super) name: &'static str,
    /// The operands as the help shows them.
    pub(super) synopsis: &'static str,
    pub(super) operands: Operands,
    pub(super) purpose: &'static str,
    pub(super) flags: &'static [Flag],
    pub(super) example: &'static str,
}

macro_rules! spec {
    ($kind:ident, $name:literal, $synopsis:literal, $operands:ident, $flags:expr,
     $purpose:literal, $example:literal) => {
        Spec {
            kind: Kind::$kind,
            name: $name,
            synopsis: $synopsis,
            operands: Operands::$operands,
            purpose: $purpose,
            flags: $flags,
            example: $example,
        }
    };
}

pub(super) const COMMANDS: &[Spec] = &[
    spec!(
        Status,
        "status",
        "",
        Nothing,
        &[],
        "App, account and state of the index",
        "mypikpak status"
    ),
    spec!(
        Quota,
        "quota",
        "",
        Nothing,
        &[],
        "Space and transfer quota",
        "mypikpak quota --json"
    ),
    spec!(
        Ls,
        "ls",
        "[folder]",
        AtMostOne,
        &[LIMIT, ALL_ROWS],
        "List a folder",
        "mypikpak ls /Movies --all"
    ),
    spec!(
        Info,
        "info",
        "<item>",
        One,
        &[],
        "Show one item",
        "mypikpak info /Movies/a.mkv"
    ),
    spec!(
        Search,
        "search",
        "<text>",
        One,
        &[TYPE, LIMIT],
        "Find names in the index",
        "mypikpak search holiday --type video"
    ),
    spec!(
        Mkdir,
        "mkdir",
        "<path>",
        One,
        &[PARENTS, DRY_RUN],
        "Make a folder",
        "mypikpak mkdir /Movies/2026 --parents"
    ),
    spec!(
        Mv,
        "mv",
        "<item>... <folder>",
        ItemsAndFolder,
        &[DRY_RUN],
        "Move items",
        "mypikpak mv /a.mkv /b.mkv /Movies"
    ),
    spec!(
        Cp,
        "cp",
        "<item>... <folder>",
        ItemsAndFolder,
        &[DRY_RUN],
        "Copy items",
        "mypikpak cp /a.mkv /Movies"
    ),
    spec!(
        Rename,
        "rename",
        "<item> <name>",
        Two,
        &[DRY_RUN],
        "Rename an item",
        "mypikpak rename /a.mkv b.mkv"
    ),
    spec!(
        Rm,
        "rm",
        "<item>...",
        OneOrMore,
        &[YES, DRY_RUN],
        "Move items to the trash",
        "mypikpak rm /Movies/a.mkv --yes"
    ),
    spec!(
        TrashList,
        "trash list",
        "",
        Nothing,
        &[LIMIT],
        "List the trash",
        "mypikpak trash list"
    ),
    spec!(
        TrashRestore,
        "trash restore",
        "<id>...",
        OneOrMore,
        &[DRY_RUN],
        "Take items out of the trash",
        "mypikpak trash restore VNabc"
    ),
    spec!(
        Upload,
        "upload",
        "<local>... --to <folder>",
        OneOrMore,
        &[TO_FOLDER, ON_CONFLICT, WAIT, FOLLOW, DRY_RUN],
        "Upload files and folders",
        "mypikpak upload a.mkv --to /Movies --wait"
    ),
    spec!(
        Download,
        "download",
        "<item>...",
        OneOrMore,
        &[TO_DIR, WAIT, FOLLOW, DRY_RUN],
        "Download items",
        "mypikpak download /Movies/a.mkv --to D:\\Videos"
    ),
    spec!(
        TransfersList,
        "transfers list",
        "",
        Nothing,
        &[],
        "List the transfer queue",
        "mypikpak transfers list"
    ),
    spec!(
        TransfersPause,
        "transfers pause",
        "<id>...|--all",
        Ids,
        &[ALL_TRANSFERS, DRY_RUN],
        "Pause transfers",
        "mypikpak transfers pause --all"
    ),
    spec!(
        TransfersResume,
        "transfers resume",
        "<id>...|--all",
        Ids,
        &[ALL_TRANSFERS, DRY_RUN],
        "Resume transfers",
        "mypikpak transfers resume --all"
    ),
    spec!(
        TransfersCancel,
        "transfers cancel",
        "<id>...|--all",
        Ids,
        &[ALL_TRANSFERS, YES, DRY_RUN],
        "Cancel transfers",
        "mypikpak transfers cancel t1 --yes"
    ),
    spec!(
        Add,
        "add",
        "<link>...|-",
        OneOrMore,
        &[TO_FOLDER, WAIT, DRY_RUN],
        "Add offline tasks; - reads links from stdin",
        "mypikpak add - --to /Movies"
    ),
    spec!(
        TasksList,
        "tasks list",
        "",
        Nothing,
        &[STATE, LIMIT],
        "List offline tasks",
        "mypikpak tasks list --state failed"
    ),
    spec!(
        Subtitle,
        "subtitle",
        "<video>",
        One,
        &[TO_LANG, WAIT, FOLLOW, DRY_RUN],
        "Make an AI subtitle beside a video",
        "mypikpak subtitle /Movies/a.mkv --wait"
    ),
    spec!(
        Completion,
        "completion",
        "powershell",
        One,
        &[],
        "Print the completion script",
        "mypikpak completion powershell >> $PROFILE"
    ),
    spec!(
        Help,
        "help",
        "[command]",
        Words,
        &[],
        "Show help",
        "mypikpak help trash list"
    ),
];

pub(super) fn find(name: &str) -> Option<&'static Spec> {
    COMMANDS.iter().find(|spec| spec.name == name)
}
