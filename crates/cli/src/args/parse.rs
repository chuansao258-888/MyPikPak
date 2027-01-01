//! From the arguments to a request. A usage error names the wrong part and the
//! nearest right one.

use std::time::Duration;

use mypikpak_domain::{
    cloud::CloudTaskState,
    control::{
        ControlError, ControlErrorCode, ControlRequest, ControlWait, ControlWrite, OnConflict,
        TransferSelection,
    },
    limits,
    search::SearchFilter,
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

/// A request for the app. The request id is filled in when it is sent.
#[derive(Debug, PartialEq)]
pub(crate) struct Call {
    pub(crate) request: ControlRequest,
    pub(crate) yes: bool,
    /// `add -`.
    pub(crate) links_from_stdin: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Action {
    /// The help of one command, or of the whole program.
    Help(Option<&'static str>),
    Version,
    Completion,
    Send(Box<Call>),
}

fn usage(message: impl Into<String>, hint: impl Into<String>) -> ControlError {
    ControlError::new(ControlErrorCode::Usage, message, hint)
}

fn see(spec: &Spec) -> String {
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

struct Given<'a> {
    spec: &'static Spec,
    flags: &'a [(String, Option<String>)],
}

impl Given<'_> {
    fn has(&self, name: &str) -> bool {
        self.flags.iter().any(|(flag, _)| flag == name)
    }

    /// The last one wins.
    fn value(&self, name: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|(flag, _)| flag == name)
            .and_then(|(_, value)| value.as_deref())
    }

    fn one_of<T: Copy>(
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

    fn rows(&self) -> Result<Option<u32>, ControlError> {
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

    fn write(&self) -> ControlWrite {
        ControlWrite {
            request_id: String::new(),
            dry_run: self.has("--dry-run"),
        }
    }

    fn wait(&self) -> ControlWait {
        if self.has("--follow") {
            ControlWait::Follow
        } else if self.has("--wait") {
            ControlWait::Done
        } else {
            ControlWait::Queued
        }
    }

    /// CLI-R9: `/A/B` or `id:<id>`.
    fn item(&self, typed: &str) -> Result<String, ControlError> {
        if typed.starts_with('/') || typed.strip_prefix("id:").is_some_and(|id| !id.is_empty()) {
            return Ok(typed.to_owned());
        }
        Err(usage(
            format!("Not an item of the drive: {typed}"),
            "Write /A/B or id:<id>.",
        ))
    }

    fn items(&self, typed: &[String]) -> Result<Vec<String>, ControlError> {
        typed.iter().map(|item| self.item(item)).collect()
    }

    /// CLI-R9: the app takes absolute local paths only.
    fn local(&self, typed: &str) -> Result<String, ControlError> {
        std::path::absolute(typed)
            .ok()
            .and_then(|path| path.into_os_string().into_string().ok())
            .ok_or_else(|| usage(format!("Not a local path: {typed}"), see(self.spec)))
    }
}

/// A trash or transfer id, with or without `id:`.
fn ids(typed: &[String]) -> Vec<String> {
    typed
        .iter()
        .map(|id| id.strip_prefix("id:").unwrap_or(id).to_owned())
        .collect()
}

/// At most `CONTROL_WRITE_MAX_ITEMS` items in one writing command.
pub(crate) fn check_count(count: usize) -> Result<(), ControlError> {
    if count <= limits::CONTROL_WRITE_MAX_ITEMS {
        return Ok(());
    }
    Err(usage(
        format!(
            "{count} items; one command takes at most {}.",
            limits::CONTROL_WRITE_MAX_ITEMS
        ),
        "Split them into several commands.",
    ))
}

fn check_operands(spec: &Spec, operands: &[String], all: bool) -> Result<(), ControlError> {
    let count = operands.len();
    let (enough, too_many) = match spec.operands {
        Operands::Nothing => (true, count > 0),
        Operands::AtMostOne => (true, count > 1),
        Operands::One => (count >= 1, count > 1),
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
    let first = || operands.first().map(String::as_str).unwrap_or_default();
    let second = || operands.get(1).map(String::as_str).unwrap_or_default();
    // `mv` and `cp`: the last one is the folder.
    let sources_and_folder = || -> Result<(Vec<String>, String), ControlError> {
        let mut items = given.items(operands)?;
        let folder = items.pop().unwrap_or_default();
        check_count(items.len())?;
        Ok((items, folder))
    };
    let many = || -> Result<Vec<String>, ControlError> {
        check_count(operands.len())?;
        given.items(operands)
    };
    let transfers = || -> Result<TransferSelection, ControlError> {
        if given.has("--all") {
            return Ok(TransferSelection::All);
        }
        check_count(operands.len())?;
        Ok(TransferSelection::Ids(ids(operands)))
    };
    if given.spec.kind == Kind::Status {
        return Ok(ControlRequest::AppStatus);
    }
    Ok(match given.spec.kind {
        Kind::Quota => ControlRequest::Quota,
        Kind::Ls => ControlRequest::Ls {
            folder: operands
                .first()
                .map(|folder| given.item(folder))
                .transpose()?,
            limit: given.rows()?,
        },
        Kind::Info => ControlRequest::Info {
            item: given.item(first())?,
        },
        Kind::Search => ControlRequest::Search {
            text: first().to_owned(),
            filter: given.one_of(
                "--type",
                &[
                    ("starred", SearchFilter::Starred),
                    ("audio", SearchFilter::Audio),
                    ("image", SearchFilter::Image),
                    ("video", SearchFilter::Video),
                    ("folder", SearchFilter::Folder),
                    ("shared", SearchFilter::Shared),
                    ("uploaded", SearchFilter::Uploaded),
                ],
            )?,
            limit: given.rows()?,
        },
        Kind::Mkdir => {
            if !first().starts_with('/') {
                return Err(usage(
                    format!("Not a path of the drive: {}", first()),
                    "Write /A/B.",
                ));
            }
            ControlRequest::Mkdir {
                write: given.write(),
                path: first().to_owned(),
                parents: given.has("--parents"),
            }
        }
        Kind::Mv => {
            let (items, folder) = sources_and_folder()?;
            ControlRequest::Mv {
                write: given.write(),
                items,
                folder,
            }
        }
        Kind::Cp => {
            let (items, folder) = sources_and_folder()?;
            ControlRequest::Cp {
                write: given.write(),
                items,
                folder,
            }
        }
        Kind::Rename => {
            if second().is_empty() || second().contains('/') {
                return Err(usage(
                    format!("Not a name: {}", second()),
                    "A new name is not empty and has no /.",
                ));
            }
            ControlRequest::Rename {
                write: given.write(),
                item: given.item(first())?,
                name: second().to_owned(),
            }
        }
        Kind::Rm => ControlRequest::Rm {
            write: given.write(),
            items: many()?,
            confirmed: given.has("--yes"),
        },
        Kind::TrashList => ControlRequest::TrashList {
            limit: given.rows()?,
        },
        Kind::TrashRestore => {
            check_count(operands.len())?;
            ControlRequest::TrashRestore {
                write: given.write(),
                ids: ids(operands),
            }
        }
        Kind::Upload => {
            check_count(operands.len())?;
            let Some(folder) = given.value("--to") else {
                return Err(usage("upload needs --to <folder>.", see(given.spec)));
            };
            ControlRequest::Upload {
                write: given.write(),
                local_paths: operands
                    .iter()
                    .map(|path| given.local(path))
                    .collect::<Result<_, _>>()?,
                folder: given.item(folder)?,
                on_conflict: given
                    .one_of(
                        "--on-conflict",
                        &[
                            ("skip", OnConflict::Skip),
                            ("keep-both", OnConflict::KeepBoth),
                            ("fail", OnConflict::Fail),
                        ],
                    )?
                    .unwrap_or_default(),
                wait: given.wait(),
            }
        }
        Kind::Download => ControlRequest::Download {
            write: given.write(),
            items: many()?,
            local_folder: given
                .value("--to")
                .map(|dir| given.local(dir))
                .transpose()?,
            wait: given.wait(),
        },
        Kind::TransfersList => ControlRequest::TransfersList,
        Kind::TransfersPause => ControlRequest::TransfersPause {
            write: given.write(),
            transfers: transfers()?,
        },
        Kind::TransfersResume => ControlRequest::TransfersResume {
            write: given.write(),
            transfers: transfers()?,
        },
        Kind::TransfersCancel => ControlRequest::TransfersCancel {
            write: given.write(),
            transfers: transfers()?,
            confirmed: given.has("--yes"),
        },
        Kind::Add => {
            check_count(operands.len())?;
            ControlRequest::Add {
                write: given.write(),
                links: operands
                    .iter()
                    .filter(|link| *link != "-")
                    .cloned()
                    .collect(),
                folder: given.value("--to").map(|to| given.item(to)).transpose()?,
                wait: given.wait(),
            }
        }
        Kind::TasksList => ControlRequest::TasksList {
            state: given.one_of(
                "--state",
                &[
                    ("queued", CloudTaskState::Queued),
                    ("running", CloudTaskState::Running),
                    ("paused", CloudTaskState::Paused),
                    ("completed", CloudTaskState::Completed),
                    ("failed", CloudTaskState::Failed),
                    ("removed", CloudTaskState::Removed),
                    ("outcome_unknown", CloudTaskState::OutcomeUnknown),
                ],
            )?,
            limit: given.rows()?,
        },
        Kind::Subtitle => ControlRequest::Subtitle {
            write: given.write(),
            video: given.item(first())?,
            to_lang: given.value("--to-lang").unwrap_or("zh").to_owned(),
            wait: given.wait(),
        },
        // `parse` answers these two itself.
        _ => {
            return Err(usage("Nothing to send.", "See: mypikpak --help"));
        }
    })
}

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
    let own: &[Flag] = spec.map_or(&[], |spec| spec.flags);
    let known = || GLOBAL_FLAGS.iter().chain(own).map(|flag| flag.name);
    if let Some((wrong, _)) = words
        .flags
        .iter()
        .find(|(flag, _)| !known().any(|name| name == flag))
    {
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
    check_operands(spec, &words.operands, given.has("--all"))?;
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
        _ => Action::Send(Box::new(Call {
            request: request(&given, &words.operands)?,
            yes: given.has("--yes"),
            links_from_stdin: spec.kind == Kind::Add
                && words.operands.iter().any(|link| link == "-"),
        })),
    };
    Ok((globals, action))
}

#[cfg(test)]
mod tests;
