//! From the arguments to the exit code (CLI-R11).

use std::io::BufRead;

use mypikpak_domain::control::{
    ControlError, ControlErrorCode, ControlOutcome, ControlRequest, TransferSelection,
};
use serde_json::json;

use crate::{
    args::{self, Action, Call, Globals},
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

/// What CLI-R8 asks about, when the command needs a yes.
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
        _ => None,
    }
}

/// CLI-R8: asks on a terminal, else refuses without `--yes`.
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
        let refused = |message: &str| {
            ControlError::new(
                ControlErrorCode::ConfirmationRequired,
                message,
                "Add --yes to do it without a question.",
            )
        };
        if json || !input.terminal || !output.on_terminal() {
            return Err(refused("This needs a confirmation. Nothing was done."));
        }
        output.message(&format!("{question} [y/N] "));
        let answer = input.line().unwrap_or_default().to_lowercase();
        if answer != "y" && answer != "yes" {
            return Err(refused("Not confirmed. Nothing was done."));
        }
    }
    if let ControlRequest::Rm { confirmed, .. }
    | ControlRequest::TransfersCancel { confirmed, .. } = &mut call.request
    {
        *confirmed = true;
    }
    Ok(())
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
    confirm(&mut call, globals.json, input, output)?;
    if let Some(write) = exchange::write_of_mut(&mut call.request) {
        write.request_id = host.request_id();
    }
    connect::check_size(&call.request)?;
    let deadline = Deadline::new(globals.timeout);
    let answer = exchange::exchange(
        host,
        &call.request,
        !globals.no_launch,
        &deadline,
        &mut |row| output.change(row),
    )?;
    let Some(answer) = answer else {
        return Ok(DONE);
    };
    let account = answer.reply.account.as_deref();
    Ok(match &answer.reply.outcome {
        ControlOutcome::Data(data) => {
            output.result(&answer.app_version, account, data, &answer.rows);
            DONE
        }
        ControlOutcome::Error(error) => {
            output.rows_before_error(&answer.rows);
            output.error(account, error)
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
