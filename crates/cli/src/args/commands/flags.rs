//! Flags shared by the commands.

use super::{Flag, switch, valued};

pub(super) const JSON: Flag = switch("--json", "Print one JSON document");
pub(super) const TIMEOUT: Flag = valued("--timeout", "s", "Give up waiting after s seconds");
pub(super) const NO_LAUNCH: Flag = switch("--no-launch", "Do not start MyPikPak");
pub(super) const HELP: Flag = switch("--help", "Show help");
pub(super) const VERSION: Flag = switch("--version", "Show the version");
pub(in crate::args) const GLOBAL_FLAGS: &[Flag] = &[JSON, TIMEOUT, NO_LAUNCH, HELP, VERSION];

pub(super) const LIMIT: Flag = valued("--limit", "n", "At most n rows (100)");
pub(super) const ALL_ROWS: Flag = switch("--all", "Every row");
pub(super) const TYPE: Flag = valued(
    "--type",
    "type",
    "starred, audio, image, video, folder, shared or uploaded",
);
pub(super) const PARENTS: Flag = switch("--parents", "Make missing parent folders too");
pub(super) const DRY_RUN: Flag = switch("--dry-run", "Only list what would happen");
pub(super) const YES: Flag = switch("--yes", "Do not ask");
pub(super) const FROM: Flag = valued("--from", "file", "Items from a file, or - for stdin");
pub(super) const TO_FOLDER: Flag = valued("--to", "folder", "The folder in the drive");
pub(super) const TO_DIR: Flag = valued("--to", "dir", "Local folder (the one of the settings)");
pub(super) const ON_CONFLICT: Flag = valued(
    "--on-conflict",
    "mode",
    "Taken names: skip, keep-both or fail (fail)",
);
pub(super) const WAIT: Flag = switch("--wait", "Wait until the work has ended");
pub(super) const FOLLOW: Flag = switch("--follow", "Wait and show every change");
pub(super) const ALL_TRANSFERS: Flag = switch("--all", "Every transfer");
pub(super) const STATE: Flag = valued(
    "--state",
    "state",
    "queued, running, paused, completed, failed, removed or outcome_unknown",
);
pub(super) const TRANSFER_STATE: Flag = valued(
    "--state",
    "state",
    "waiting, running, paused, failed, completed or open",
);
pub(super) const TO_LANG: Flag = valued("--to-lang", "lang", "Language of the subtitle (zh)");
pub(super) const FROM_LANG: Flag = valued(
    "--from-lang",
    "lang",
    "Language that is spoken; found by itself when left out",
);
pub(super) const NAME: Flag = valued(
    "--name",
    "text",
    "Name contains this text; * and ? make a pattern of the whole name",
);
pub(super) const LARGER: Flag = valued("--larger", "size", "Larger than this size, as 2GB");
pub(super) const DUPLICATES_LARGER: Flag =
    valued("--larger", "size", "Only files larger than this size (1MB)");
pub(super) const SMALLER: Flag = valued("--smaller", "size", "Smaller than this size, as 500MB");
pub(super) const OLDER: Flag = valued("--older", "date", "Older than the start of this day");
pub(super) const NEWER: Flag = valued("--newer", "date", "Newer than the start of this day");
pub(super) const SORT: Flag = valued("--sort", "key", "size, date or name");
pub(super) const VERIFY: Flag = switch("--verify", "Ask the cloud about the groups shown");
pub(super) const PASSWORD_STDIN: Flag =
    switch("--password-stdin", "Read the archive password from stdin");
pub(super) const PASSCODE_STDIN: Flag =
    switch("--passcode-stdin", "Read the share passcode from stdin");
pub(super) const ONLY: Flag = valued("--only", "inner", "One path inside the archive");
pub(super) const TEXT: Flag = valued("--text", "text", "Words in the title or the code");
pub(super) const ACTOR: Flag = valued("--actor", "name", "Actor, as a name or id:<n>");
pub(super) const TAG: Flag = valued("--tag", "name", "Tag, as a name or id:<n>");
pub(super) const DIRECTOR: Flag = valued("--director", "name", "Director, as a name or id:<n>");
pub(super) const SERIES: Flag = valued("--series", "name", "Series, as a name or id:<n>");
pub(super) const STUDIO: Flag = valued("--studio", "name", "Studio, as a name or id:<n>");
pub(super) const LABEL: Flag = valued("--label", "name", "Label, as a name or id:<n>");
pub(super) const WORK_STATE: Flag = valued("--state", "state", "State of the work");
pub(super) const SUBTITLE: Flag = valued("--subtitle", "yes", "yes or no");
pub(super) const WORK_SORT: Flag = valued("--sort", "key", "added, date, code or title");
pub(super) const ADD: Flag = valued("--add", "tag", "Tag to add; may stand more than once");
pub(super) const REMOVE: Flag = valued(
    "--remove",
    "tag",
    "Tag to take off; may stand more than once",
);
pub(super) const CLEAR: Flag = switch("--clear", "Clear the code");
pub(super) const OVERWRITE_COVER: Flag =
    switch("--overwrite-cover", "Replace a cover that is there");
pub(super) const SUBTITLES: Flag = switch("--subtitles", "Write the subtitles too");
pub(super) const ALL_TOGETHER: Flag = switch("--all-together", "Put every work in one folder");
pub(super) const ROWS: Flag = valued(
    "--rows",
    "id",
    "One row of the plan; may stand more than once",
);
pub(super) const IN_COLLECTION: Flag = valued("--in", "collection", "The parent collection");
pub(super) const BELOW: Flag = switch("--below", "Items of this collection and those below it");
pub(super) const DAYS: Flag = valued(
    "--days",
    "n",
    "7, 14 or 30; omit both --days and --until for no end",
);
pub(super) const PASSWORD: Flag = switch("--password", "The share needs a passcode");
pub(super) const UNTIL: Flag = valued("--until", "date", "End on this date (YYYY-MM-DD)");
