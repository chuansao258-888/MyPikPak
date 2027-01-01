//! From the arguments to a request. A usage error names the wrong part and the
//! nearest right one.

mod drive;
mod library;
mod look;
mod queue;
mod shares;
mod when;

use std::time::Duration;

use mypikpak_domain::{
    control::{ControlError, ControlErrorCode, ControlRequest, ControlWait, ControlWrite},
    limits,
};

use super::{
    commands::{COMMANDS, Flag, GLOBAL_FLAGS, Kind, Operands, Spec, find},
    nearest::nearest,
};

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Globals {
    pub(crate) json: bool,
    pub(crate) timeout: Option<Duration>,
    pub(crate) no_launch: bool,
}

/// What `--from` fills after parsing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FromKind {
    Items,
    Pairs,
}

/// A request for the app. The request id is filled in when it is sent.
// reuse-ignore: one parsed CLI call, not the upload runner
#[derive(Debug, PartialEq)]
pub(crate) struct Call {
    pub(crate) request: ControlRequest,
    pub(crate) yes: bool,
    /// `add -`.
    pub(crate) links_from_stdin: bool,
    /// `--from <file|->`.
    pub(crate) from: Option<(String, FromKind)>,
    pub(crate) password_stdin: bool,
    pub(crate) passcode_stdin: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Action {
    /// The help of one command, or of the whole program.
    Help(Option<&'static str>),
    Version,
    Completion,
    Send(Box<Call>),
}

const GIT_BASH_HINT: &str =
    "Write /A/B or id:<id>. Git Bash changes a leading /: write //A/B or set MSYS_NO_PATHCONV=1.";

fn looks_like_windows_path(typed: &str) -> bool {
    let bytes = typed.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

pub(crate) fn item_of(typed: &str) -> Result<String, ControlError> {
    if let Some(rest) = typed.strip_prefix("//") {
        let stripped = rest.trim_start_matches('/');
        return Ok(format!("/{stripped}"));
    }
    if typed.starts_with('/') || typed.strip_prefix("id:").is_some_and(|id| !id.is_empty()) {
        return Ok(typed.to_owned());
    }
    let hint = if looks_like_windows_path(typed) {
        GIT_BASH_HINT
    } else {
        "Write /A/B or id:<id>."
    };
    Err(usage(format!("Not an item of the drive: {typed}"), hint))
}

pub(super) struct TwoOperands<'a> {
    pub(super) list: &'a [String],
    pub(super) first: &'a str,
    pub(super) second: &'a str,
}

pub(super) fn operand(operands: &[String], index: usize) -> &str {
    operands.get(index).map(String::as_str).unwrap_or_default()
}

pub(super) fn usage(message: impl Into<String>, hint: impl Into<String>) -> ControlError {
    ControlError::new(ControlErrorCode::Usage, message, hint)
}

pub(super) fn see(spec: &Spec) -> String {
    format!("See: mypikpak {} --help", spec.name)
}

/// The arguments before `--`.
fn flag_part(args: &[String]) -> &[String] {
    args.split(|arg| arg == "--").next().unwrap_or(args)
}

/// Read before parsing, so that a usage error is a JSON document too.
pub(crate) fn wants_json(args: &[String]) -> bool {
    flag_part(args).iter().any(|arg| arg == "--json")
}

fn all_flags() -> impl Iterator<Item = &'static Flag> {
    GLOBAL_FLAGS
        .iter()
        .chain(COMMANDS.iter().flat_map(|spec| spec.flags))
}

struct Words {
    operands: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

/// Splits operands from flags. A flag with a value takes it after `=` or from
/// the next argument.
fn split(args: &[String]) -> Result<Words, ControlError> {
    let mut words = Words {
        operands: Vec::new(),
        flags: Vec::new(),
    };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--" {
            words.operands.extend(rest.by_ref().cloned());
        } else if arg == "-h" {
            words.flags.push(("--help".to_owned(), None));
        } else if arg.len() > 1 && arg.starts_with('-') {
            let (name, mut value) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (arg.as_str(), None),
            };
            // A name means the same kind of flag in every command.
            let takes_value = all_flags().any(|flag| flag.name == name && flag.value.is_some());
            if takes_value && value.is_none() {
                value = rest.next().filter(|next| !next.starts_with("--")).cloned();
                if value.is_none() {
                    return Err(usage(
                        format!("{name} needs a value."),
                        "See: mypikpak --help",
                    ));
                }
            }
            if !takes_value && value.is_some() && all_flags().any(|flag| flag.name == name) {
                if name == "--password" {
                    return Err(usage(
                        "--password is never a flag value.",
                        "Use --password-stdin.",
                    ));
                }
                return Err(usage(
                    format!("{name} takes no value."),
                    "See: mypikpak --help",
                ));
            }
            words.flags.push((name.to_owned(), value));
        } else {
            words.operands.push(arg.clone());
        }
    }
    Ok(words)
}

/// The command named by the first one or two operands, which are taken off.
// reuse-ignore: names the CLI command from the first operands
fn command(operands: &mut Vec<String>) -> Result<Option<&'static Spec>, ControlError> {
    let Some(first) = operands.first() else {
        return Ok(None);
    };
    if let Some(spec) = find(first) {
        operands.remove(0);
        return Ok(Some(spec));
    }
    let two = operands.get(1).map(|second| format!("{first} {second}"));
    if let Some(spec) = two.as_deref().and_then(find) {
        operands.drain(..2);
        return Ok(Some(spec));
    }
    let group = format!("{first} ");
    let typed = match two {
        Some(two) if COMMANDS.iter().any(|spec| spec.name.starts_with(&group)) => two,
        _ => first.clone(),
    };
    let names = COMMANDS.iter().map(|spec| spec.name);
    let hint = nearest(&typed, names).unwrap_or("help");
    Err(usage(
        format!("Unknown command: {typed}"),
        format!("Did you mean: mypikpak {hint}"),
    ))
}

pub(super) struct Given<'a> {
    pub(super) spec: &'static Spec,
    flags: &'a [(String, Option<String>)],
}

impl Given<'_> {
    pub(super) fn has(&self, name: &str) -> bool {
        self.flags.iter().any(|(flag, _)| flag == name)
    }

    /// The last one wins.
    pub(super) fn value(&self, name: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|(flag, _)| flag == name)
            .and_then(|(_, value)| value.as_deref())
    }

    pub(super) fn values(&self, name: &str) -> Vec<&str> {
        self.flags
            .iter()
            .filter(|(flag, _)| flag == name)
            .filter_map(|(_, value)| value.as_deref())
            .collect()
    }

    pub(super) fn one_of<T: Copy>(
        &self,
        name: &str,
        choices: &[(&str, T)],
    ) -> Result<Option<T>, ControlError> {
        let Some(typed) = self.value(name) else {
            return Ok(None);
        };
        if let Some((_, value)) = choices.iter().find(|(word, _)| *word == typed) {
            return Ok(Some(*value));
        }
        let words = choices.iter().map(|(word, _)| *word);
        let hint = nearest(typed, words).unwrap_or_default();
        Err(usage(
            format!("{name} does not know {typed}."),
            format!("Did you mean: {name} {hint}"),
        ))
    }

    fn number(&self, name: &str) -> Result<Option<u32>, ControlError> {
        self.value(name)
            .map(|typed| {
                typed
                    .parse()
                    .ok()
                    .filter(|number| *number > 0)
                    .ok_or_else(|| {
                        usage(
                            format!("{name} needs a whole number above 0, not {typed}."),
                            see(self.spec),
                        )
                    })
            })
            .transpose()
    }

    pub(super) fn rows(&self) -> Result<Option<u32>, ControlError> {
        if self.has("--all") {
            if self.has("--limit") {
                return Err(usage(
                    "--all and --limit do not go together.",
                    see(self.spec),
                ));
            }
            return Ok(None);
        }
        Ok(Some(
            self.number("--limit")?
                .unwrap_or(limits::CONTROL_LIST_DEFAULT_ROWS),
        ))
    }

    // reuse-ignore: the write part of a parsed CLI command
    pub(super) fn write(&self) -> ControlWrite {
        ControlWrite {
            request_id: String::new(),
            dry_run: self.has("--dry-run"),
        }
    }

    // reuse-ignore: --wait and --follow of a parsed CLI command
    pub(super) fn wait(&self) -> ControlWait {
        if self.has("--follow") {
            ControlWait::Follow
        } else if self.has("--wait") {
            ControlWait::Done
        } else {
            ControlWait::Queued
        }
    }

    pub(super) fn size(&self, name: &str) -> Result<Option<u64>, ControlError> {
        self.value(name)
            .map(|typed| when::size_bytes(name, typed, self.spec))
            .transpose()
    }

    pub(super) fn day(&self, name: &str) -> Result<Option<String>, ControlError> {
        self.value(name)
            .map(|typed| when::day_start_utc(name, typed, self.spec))
            .transpose()
    }

    /// CLI-R9: `/A/B` or `id:<id>`.
    pub(super) fn item(&self, typed: &str) -> Result<String, ControlError> {
        item_of(typed)
    }

    pub(super) fn items(&self, typed: &[String]) -> Result<Vec<String>, ControlError> {
        typed.iter().map(|item| self.item(item)).collect()
    }

    /// CLI-R9: the app takes absolute local paths only.
    pub(super) fn local(&self, typed: &str) -> Result<String, ControlError> {
        std::path::absolute(typed)
            .ok()
            .and_then(|path| path.into_os_string().into_string().ok())
            .ok_or_else(|| usage(format!("Not a local path: {typed}"), see(self.spec)))
    }
}

/// A trash or transfer id, with or without `id:`.
pub(super) fn ids(typed: &[String]) -> Vec<String> {
    typed
        .iter()
        .map(|id| id.strip_prefix("id:").unwrap_or(id).to_owned())
        .collect()
}

/// At most `CONTROL_WRITE_MAX_ITEMS` items in one writing command.
pub(crate) fn check_count(count: usize) -> Result<(), ControlError> {
    check_count_at_most(count, limits::CONTROL_WRITE_MAX_ITEMS)
}

fn check_count_at_most(count: usize, max: usize) -> Result<(), ControlError> {
    if count <= max {
        return Ok(());
    }
    Err(usage(
        format!("{count} items; one command takes at most {}.", max),
        "Split them into several commands.",
    ))
}

fn from_kind(kind: Kind) -> Option<FromKind> {
    match kind {
        Kind::Mv | Kind::Cp | Kind::Rm | Kind::Download => Some(FromKind::Items),
        Kind::Rename => Some(FromKind::Pairs),
        _ => None,
    }
}

fn check_operands(
    spec: &Spec,
    operands: &[String],
    all: bool,
    from: bool,
) -> Result<(), ControlError> {
    if from {
        if from_kind(spec.kind).is_none() {
            return Err(usage(
                format!("{} does not take --from.", spec.name),
                see(spec),
            ));
        }
        let expected = match spec.kind {
            Kind::Mv | Kind::Cp => 1,
            _ => 0,
        };
        if operands.len() != expected {
            return Err(usage(
                "--from and items on the command line do not go together.",
                format!(
                    "Usage: mypikpak {} --from <file> {}",
                    spec.name, spec.synopsis
                ),
            ));
        }
        return Ok(());
    }
    let count = operands.len();
    let (enough, too_many) = match spec.operands {
        Operands::Nothing => (true, count > 0),
        Operands::AtMostOne => (true, count > 1),
        Operands::One => (count >= 1, count > 1),
        Operands::OneOrTwo => (count >= 1, count > 2),
        Operands::Two => (count >= 2, count > 2),
        Operands::OneOrMore => (count >= 1, false),
        Operands::ItemsAndFolder => (count >= 2, false),
        Operands::Ids if all => (true, count > 0),
        Operands::Ids => (count >= 1, false),
        Operands::Words => (true, false),
    };
    let expected = format!("Usage: mypikpak {} {}", spec.name, spec.synopsis);
    if !enough {
        return Err(usage(format!("{} needs more.", spec.name), expected));
    }
    if too_many {
        let extra = operands.last().map(String::as_str).unwrap_or_default();
        return Err(usage(format!("Unexpected argument: {extra}"), expected));
    }
    Ok(())
}

// reuse-ignore: parses arguments into the existing control request
fn request(given: &Given<'_>, operands: &[String]) -> Result<ControlRequest, ControlError> {
    match given.spec.kind {
        Kind::AppStatus
        | Kind::Quota
        | Kind::Ls
        | Kind::Info
        | Kind::Search
        | Kind::Find
        | Kind::Duplicates
        | Kind::History => look::request(given, operands, operand(operands, 0)),
        Kind::Mkdir
        | Kind::Mv
        | Kind::Cp
        | Kind::Rename
        | Kind::Rm
        | Kind::TrashList
        | Kind::TrashRestore
        | Kind::Star
        | Kind::Unstar
        | Kind::ArchiveList
        | Kind::ArchiveStatus
        | Kind::ArchiveUnpack => drive::request(
            given,
            &TwoOperands {
                list: operands,
                first: operand(operands, 0),
                second: operand(operands, 1),
            },
        ),
        Kind::Upload
        | Kind::Download
        | Kind::TransfersList
        | Kind::TransfersPause
        | Kind::TransfersResume
        | Kind::TransfersCancel
        | Kind::Add
        | Kind::TasksList
        | Kind::Subtitle => queue::request(given, operands, operand(operands, 0)),
        Kind::LibraryRoots
        | Kind::LibraryAdd
        | Kind::LibraryRemove
        | Kind::LibraryWorks
        | Kind::LibraryInfo
        | Kind::LibraryNames
        | Kind::LibraryTag
        | Kind::LibraryTagRename
        | Kind::LibraryCode
        | Kind::LibrarySync
        | Kind::LibraryScrape
        | Kind::LibraryScrapeResults
        | Kind::LibraryScrapeChoose
        | Kind::LibraryScrapeApply
        | Kind::LibraryOrganize
        | Kind::LibraryOrganizeRun
        | Kind::LibraryOrganizeStatus
        | Kind::LibraryOrganizeStop
        | Kind::LibraryOrganizeResume
        | Kind::LibraryOrganizeUndo => library::request(
            given,
            &TwoOperands {
                list: operands,
                first: operand(operands, 0),
                second: operand(operands, 1),
            },
        ),
        Kind::CollectionsList
        | Kind::CollectionsShow
        | Kind::CollectionsCreate
        | Kind::CollectionsRename
        | Kind::CollectionsMove
        | Kind::CollectionsAdd
        | Kind::CollectionsRemove
        | Kind::SharesList
        | Kind::SharesInfo
        | Kind::SharesCreate
        | Kind::SharesView
        | Kind::SharesSave => shares::request(
            given,
            &TwoOperands {
                list: operands,
                first: operand(operands, 0),
                second: operand(operands, 1),
            },
        ),
        Kind::Completion | Kind::Help => Err(usage("Nothing to send.", "See: mypikpak --help")),
    }
}

fn valued_secret_flag(name: &str) -> bool {
    matches!(
        name,
        "--password" | "--passcode" | "--password-stdin" | "--passcode-stdin"
    ) && name != "--password-stdin"
        && name != "--passcode-stdin"
}

// reuse-ignore: parses the CLI arguments by hand
pub(crate) fn parse(args: &[String]) -> Result<(Globals, Action), ControlError> {
    let mut words = split(args)?;
    let asked = |name: &str| words.flags.iter().any(|(flag, _)| flag == name);
    let (help, version) = (asked("--help"), asked("--version"));
    let mut globals = Globals {
        json: asked("--json"),
        timeout: None,
        no_launch: asked("--no-launch"),
    };
    let spec = command(&mut words.operands)?;
    // Help wins over everything else that is wrong with the command.
    if help {
        return Ok((globals, Action::Help(spec.map(|spec| spec.name))));
    }
    if let Some((name, _)) = words.flags.iter().find(|(name, value)| {
        matches!(name.as_str(), "--password" | "--passcode") && value.is_some()
    }) {
        return Err(usage(
            format!("{name} is never a flag value."),
            "Use --password-stdin or --passcode-stdin.",
        ));
    }
    let own: &[Flag] = spec.map_or(&[], |spec| spec.flags);
    let known = || GLOBAL_FLAGS.iter().chain(own).map(|flag| flag.name);
    if let Some((wrong, value)) = words
        .flags
        .iter()
        .find(|(flag, _)| !known().any(|name| name == flag))
    {
        if valued_secret_flag(wrong) || matches!(wrong.as_str(), "--password" | "--passcode") {
            return Err(usage(
                format!("{wrong} is never a flag value."),
                "Use --password-stdin or --passcode-stdin.",
            ));
        }
        let _ = value;
        let hint = nearest(wrong, known()).unwrap_or("--help");
        return Err(usage(
            format!("Unknown flag: {wrong}"),
            format!("Did you mean: {hint}"),
        ));
    }
    let Some(spec) = spec else {
        if version {
            return Ok((globals, Action::Version));
        }
        return Err(usage("No command.", "See: mypikpak --help"));
    };
    if version {
        return Err(usage("--version stands alone.", "Run: mypikpak --version"));
    }
    let given = Given {
        spec,
        flags: &words.flags,
    };
    if let Some(typed) = given.value("--timeout") {
        let seconds = typed.parse().map_err(|_| {
            usage(
                format!("--timeout needs whole seconds, not {typed}."),
                see(spec),
            )
        })?;
        globals.timeout = Some(Duration::from_secs(seconds));
    }
    if given.has("--password") && given.value("--password").is_some() {
        return Err(usage(
            "--password is never a flag value.",
            "Use --password-stdin.",
        ));
    }
    check_operands(
        spec,
        &words.operands,
        given.has("--all"),
        given.has("--from"),
    )?;
    let action = match spec.kind {
        Kind::Help => {
            let mut named = words.operands.clone();
            Action::Help(command(&mut named)?.map(|spec| spec.name))
        }
        Kind::Completion => {
            if words.operands.first().map(String::as_str) != Some("powershell") {
                return Err(usage(
                    "Only PowerShell has a completion script.",
                    "Run: mypikpak completion powershell",
                ));
            }
            Action::Completion
        }
        _ => {
            let from = given
                .value("--from")
                .zip(from_kind(spec.kind))
                .map(|(path, kind)| (path.to_owned(), kind));
            let password_stdin = given.has("--password-stdin");
            let passcode_stdin = given.has("--passcode-stdin");
            if from.as_ref().is_some_and(|(path, _)| path == "-")
                && (password_stdin || passcode_stdin)
            {
                return Err(usage(
                    "--from - and a password from stdin do not go together.",
                    see(spec),
                ));
            }
            Action::Send(Box::new(Call {
                request: request(&given, &words.operands)?,
                yes: given.has("--yes"),
                links_from_stdin: spec.kind == Kind::Add
                    && words.operands.iter().any(|link| link == "-"),
                from,
                password_stdin,
                passcode_stdin,
            }))
        }
    };
    Ok((globals, action))
}

#[cfg(test)]
mod tests;
