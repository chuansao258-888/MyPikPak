//! From the arguments to the exit code (CLI-R11).

use std::io::BufRead;

use mypikpak_domain::control::{
    ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow, ControlSecret,
    RenamePair, TransferSelection,
};
use serde_json::json;

use crate::{
    args::{self, Action, Call, FromKind, Globals},
    connect::{self, Deadline, Host},
    exchange,
    output::Output,
};

const DONE: u8 = 0;

/// Standard input.
pub(crate) struct Input<'a> {
    pub(crate) lines: &'a mut dyn BufRead,
    pub(crate) terminal: bool,
}

impl Input<'_> {
    /// `None`: the end. A byte order mark and bytes that are no UTF-8 do not
    /// stop the reading.
    fn line(&mut self) -> Option<String> {
        let mut bytes = Vec::new();
        match self.lines.read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(
                String::from_utf8_lossy(&bytes)
                    .trim_start_matches('\u{feff}')
                    .trim()
                    .to_owned(),
            ),
        }
    }

    /// One line as it is, without the end of the line.
    fn raw_line(&mut self) -> Option<String> {
        let mut bytes = Vec::new();
        match self.lines.read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => None,
            Ok(_) => {
                if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
                    bytes.drain(..3);
                }
                if bytes.last() == Some(&b'\n') {
                    bytes.pop();
                }
                if bytes.last() == Some(&b'\r') {
                    bytes.pop();
                }
                String::from_utf8(bytes).ok()
            }
        }
    }
}

pub(crate) fn run(
    args: &[String],
    input: &mut Input<'_>,
    host: &dyn Host,
    output: &mut Output<'_>,
) -> u8 {
    output.set_json(args::wants_json(args));
    if args.is_empty() {
        output.message(&args::text_of(None));
        return ControlErrorCode::Usage.exit_code();
    }
    let outcome = args::parse(args).and_then(|(globals, action)| match action {
        Action::Help(command) => {
            output.local(args::help_tree(command), &args::text_of(command));
            Ok(DONE)
        }
        Action::Version => {
            let version = env!("CARGO_PKG_VERSION");
            output.local(
                json!({ "version": version }),
                &format!("mypikpak {version}\n"),
            );
            Ok(DONE)
        }
        Action::Completion => {
            let script = args::powershell();
            output.local(json!({ "script": script }), &script);
            Ok(DONE)
        }
        Action::Send(call) => send(*call, &globals, input, host, output),
    });
    outcome.unwrap_or_else(|error| output.error(None, &error))
}

/// `add -`: one link per line.
fn read_links(request: &mut ControlRequest, input: &mut Input<'_>) -> Result<(), ControlError> {
    let ControlRequest::Add { links, .. } = request else {
        return Ok(());
    };
    while let Some(line) = input.line() {
        if !line.is_empty() {
            links.push(line);
        }
        args::check_count(links.len())?;
    }
    if links.is_empty() {
        return Err(ControlError::new(
            ControlErrorCode::Usage,
            "No link came in.",
            "Write one link per line.",
        ));
    }
    Ok(())
}

fn usage(message: impl Into<String>, hint: impl Into<String>) -> ControlError {
    ControlError::new(ControlErrorCode::Usage, message, hint)
}

use crate::args::item_of;

/// Lines of `--from`, with their numbers. Empty lines are skipped.
fn from_lines(path: &str, input: &mut Input<'_>) -> Result<Vec<(usize, String)>, ControlError> {
    let bytes = if path == "-" {
        let mut bytes = Vec::new();
        input
            .lines
            .read_to_end(&mut bytes)
            .map_err(|_| usage("Could not read stdin.", "Write one item per line."))?;
        bytes
    } else {
        std::fs::read(path).map_err(|_| usage(format!("Could not read {path}."), "See --from."))?
    };
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let mut lines = Vec::new();
    for (index, raw) in bytes.split(|byte| *byte == b'\n').enumerate() {
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        let line = std::str::from_utf8(raw).map_err(|_| {
            usage(
                format!("Line {} is not UTF-8.", index + 1),
                "Write UTF-8, with or without a BOM.",
            )
        })?;
        let line = line.trim();
        if !line.is_empty() {
            lines.push((index + 1, line.to_owned()));
        }
    }
    args::check_count(lines.len())?;
    if lines.is_empty() {
        return Err(usage("No item came in.", "Write one item per line."));
    }
    Ok(lines)
}

fn fill_from(call: &mut Call, input: &mut Input<'_>) -> Result<(), ControlError> {
    let Some((path, kind)) = call.from.clone() else {
        return Ok(());
    };
    let lines = from_lines(&path, input)?;
    match kind {
        FromKind::Items => {
            let mut items = Vec::new();
            for (number, line) in lines {
                items.push(item_of(&line).map_err(|error| {
                    usage(format!("Line {number}: {}", error.message), error.hint)
                })?);
            }
            match &mut call.request {
                ControlRequest::Mv { items: dest, .. }
                | ControlRequest::Cp { items: dest, .. }
                | ControlRequest::Rm { items: dest, .. }
                | ControlRequest::Download { items: dest, .. } => *dest = items,
                _ => {}
            }
        }
        FromKind::Pairs => {
            let mut pairs = Vec::new();
            for (number, line) in lines {
                let value: serde_json::Value = serde_json::from_str(&line).map_err(|_| {
                    usage(
                        format!("Line {number} is not JSON with item and name."),
                        "Write {\"item\",\"name\"} on each line.",
                    )
                })?;
                let (Some(item), Some(name)) = (value["item"].as_str(), value["name"].as_str())
                else {
                    return Err(usage(
                        format!("Line {number} is not JSON with item and name."),
                        "Write {\"item\",\"name\"} on each line.",
                    ));
                };
                let item = item_of(item).map_err(|error| {
                    usage(format!("Line {number}: {}", error.message), error.hint)
                })?;
                if name.is_empty() || name.contains('/') {
                    return Err(usage(
                        format!("Line {number}: not a name: {name}"),
                        "A new name is not empty and has no /.",
                    ));
                }
                pairs.push(RenamePair {
                    item,
                    name: name.to_owned(),
                });
            }
            if let ControlRequest::RenameMany { pairs: dest, .. } = &mut call.request {
                *dest = pairs;
            }
        }
    }
    Ok(())
}

fn fill_secret(call: &mut Call, input: &mut Input<'_>) -> Result<(), ControlError> {
    if !call.password_stdin && !call.passcode_stdin {
        return Ok(());
    }
    let Some(line) = input.raw_line() else {
        return Err(usage(
            "No password came in.",
            "Write the password on one line of stdin.",
        ));
    };
    let secret = ControlSecret(line);
    match &mut call.request {
        ControlRequest::ArchiveList { password, .. } | ControlRequest::Unpack { password, .. }
            if call.password_stdin =>
        {
            *password = Some(secret);
        }
        ControlRequest::ShareView { passcode, .. } | ControlRequest::ShareSave { passcode, .. }
            if call.passcode_stdin =>
        {
            *passcode = Some(secret);
        }
        _ => {}
    }
    Ok(())
}

/// What CLI-R8 asks about, when the command needs a yes.
// reuse-ignore: the question before a command that needs a yes; command_op gives the name for the log
fn question(request: &ControlRequest) -> Option<String> {
    let count = |count: usize, one: &str| match count {
        1 => format!("1 {one}"),
        _ => format!("{count} {one}s"),
    };
    match request {
        ControlRequest::Rm { write, items, .. } if !write.dry_run => {
            Some(format!("Move {} to the trash?", count(items.len(), "item")))
        }
        ControlRequest::TransfersCancel {
            write, transfers, ..
        } if !write.dry_run => Some(match transfers {
            TransferSelection::All => "Cancel all transfers?".to_owned(),
            TransferSelection::Ids(ids) => format!("Cancel {}?", count(ids.len(), "transfer")),
        }),
        ControlRequest::LibraryRootRemove { write, folder, .. } if !write.dry_run => {
            Some(format!("Take {folder} out of the library?"))
        }
        ControlRequest::ScrapeApply { write, job, .. } if !write.dry_run => {
            Some(format!("Write the scrape plan {job}?"))
        }
        ControlRequest::OrganizeRun { write, plan, .. } if !write.dry_run => {
            Some(format!("Run the organize plan {plan}?"))
        }
        ControlRequest::OrganizeUndo { write, .. } if !write.dry_run => {
            Some("Undo the last organize run?".to_owned())
        }
        ControlRequest::ShareCreate { write, items, .. } if !write.dry_run => {
            Some(format!("Make {} public?", count(items.len(), "item")))
        }
        _ => None,
    }
}

fn set_confirmed(request: &mut ControlRequest) {
    match request {
        ControlRequest::Rm { confirmed, .. }
        | ControlRequest::TransfersCancel { confirmed, .. }
        | ControlRequest::LibraryRootRemove { confirmed, .. }
        | ControlRequest::LibraryTagRename { confirmed, .. }
        | ControlRequest::ScrapeApply { confirmed, .. }
        | ControlRequest::OrganizeRun { confirmed, .. }
        | ControlRequest::OrganizeUndo { confirmed, .. }
        | ControlRequest::ShareCreate { confirmed, .. } => *confirmed = true,
        _ => {}
    }
}

fn refused(message: &str) -> ControlError {
    ControlError::new(
        ControlErrorCode::ConfirmationRequired,
        message,
        "Add --yes to do it without a question.",
    )
}

/// CLI-R8: asks on a terminal, else refuses without `--yes`.
// reuse-ignore: asks the user on the terminal before a CLI write
fn ask(
    question: &str,
    json: bool,
    input: &mut Input<'_>,
    output: &mut Output<'_>,
) -> Result<(), ControlError> {
    if json || !input.terminal || !output.on_terminal() {
        return Err(refused("This needs a confirmation. Nothing was done."));
    }
    output.message(&format!("{question} [y/N] "));
    let answer = input.line().unwrap_or_default().to_lowercase();
    if answer != "y" && answer != "yes" {
        return Err(refused("Not confirmed. Nothing was done."));
    }
    Ok(())
}

fn confirm(
    call: &mut Call,
    json: bool,
    input: &mut Input<'_>,
    output: &mut Output<'_>,
) -> Result<(), ControlError> {
    let Some(question) = question(&call.request) else {
        return Ok(());
    };
    if !call.yes {
        ask(&question, json, input, output)?;
    }
    set_confirmed(&mut call.request);
    Ok(())
}

fn part_failed(rows: &[ControlRow]) -> bool {
    rows.iter()
        .any(|row| matches!(row, ControlRow::Item(item) if item.code.is_some()))
}

// reuse-ignore: prints a CLI answer and the exit of a partial failure
fn finish(
    output: &mut Output<'_>,
    app_version: &str,
    account: Option<&str>,
    data: &mypikpak_domain::control::ControlData,
    rows: &[ControlRow],
) -> u8 {
    output.result(app_version, account, data, rows);
    output.failed_items(rows);
    if part_failed(rows) {
        ControlErrorCode::PartFailed.exit_code()
    } else {
        DONE
    }
}

// reuse-ignore: sends a parsed CLI request over the pipe; desktop fixed_message holds server error messages
fn send(
    mut call: Call,
    globals: &Globals,
    input: &mut Input<'_>,
    host: &dyn Host,
    output: &mut Output<'_>,
) -> Result<u8, ControlError> {
    // CLI-R2: switched off, nothing is started and nothing is asked.
    if !host.switched_on() {
        return Err(ControlError::new(
            ControlErrorCode::CliDisabled,
            "Command line control is switched off.",
            "Switch it on in MyPikPak: 设置 → 基本 → 允许命令行控制.",
        ));
    }
    if call.links_from_stdin {
        read_links(&mut call.request, input)?;
    }
    fill_from(&mut call, input)?;
    fill_secret(&mut call, input)?;
    confirm(&mut call, globals.json, input, output)?;
    if let Some(write) = exchange::write_of_mut(&mut call.request) {
        write.request_id = host.request_id();
    }
    connect::check_size(&call.request)?;
    let deadline = Deadline::new(globals.timeout);
    let mut answer = exchange::exchange(
        host,
        &call.request,
        !globals.no_launch,
        &deadline,
        &mut |row| output.change(row),
    )?;
    if matches!(
        call.request,
        ControlRequest::LibraryTagRename {
            confirmed: false,
            ..
        }
    ) && matches!(
        answer.as_ref().map(|answer| &answer.reply.outcome),
        Some(ControlOutcome::Error(error))
            if error.code == ControlErrorCode::ConfirmationRequired
    ) {
        if !call.yes {
            ask(
                "Two tags become one. Rename anyway?",
                globals.json,
                input,
                output,
            )?;
        }
        set_confirmed(&mut call.request);
        if let Some(write) = exchange::write_of_mut(&mut call.request) {
            write.request_id = format!("{}-yes", host.request_id());
        }
        connect::check_size(&call.request)?;
        answer = exchange::exchange(
            host,
            &call.request,
            !globals.no_launch,
            &deadline,
            &mut |row| output.change(row),
        )?;
    }
    if matches!(call.request, ControlRequest::OrganizeStatus) {
        output.set_empty_message("No organize work.\n");
    }
    let Some(answer) = answer else {
        return Ok(DONE);
    };
    let account = answer.reply.account.as_deref();
    Ok(match &answer.reply.outcome {
        ControlOutcome::Data(data) => {
            finish(output, &answer.app_version, account, data, &answer.rows)
        }
        ControlOutcome::Error(error) => {
            output.rows_before_error(&answer.rows);
            output.failed_items(&answer.rows);
            output.error_with_rows(account, error, &answer.rows)
        }
    })
}

#[cfg(test)]
mod exchange_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeHost;

    fn outcome(args: &[&str]) -> (u8, String, String) {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let mut input = Input {
            lines: &mut std::io::empty(),
            terminal: false,
        };
        let (mut answer, mut messages) = (Vec::new(), Vec::new());
        let code = run(
            &args,
            &mut input,
            &FakeHost::new(),
            &mut Output::new(&mut answer, &mut messages, false),
        );
        (
            code,
            String::from_utf8(answer).unwrap(),
            String::from_utf8(messages).unwrap(),
        )
    }

    #[test]
    fn cli_r11_no_arguments_print_the_help_and_end_with_2() {
        let (code, answer, messages) = outcome(&[]);
        assert_eq!((code, answer.as_str()), (2, ""));
        assert!(messages.starts_with("Usage: mypikpak <command>"));
    }

    #[test]
    fn cli_r11_an_unknown_argument_is_a_usage_error() {
        assert_eq!(outcome(&["--verison"]).0, 2);
        assert_eq!(outcome(&["--version", "x"]).0, 2);
    }

    #[test]
    fn cli_r10_help_and_version_are_answers_on_stdout() {
        let version = format!("mypikpak {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!(outcome(&["--version"]), (0, version, String::new()));
        let (code, answer, messages) = outcome(&["--help"]);
        assert_eq!((code, messages.as_str()), (0, ""));
        assert!(answer.starts_with("Usage: mypikpak <command>"));
    }
}
