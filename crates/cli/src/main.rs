#![cfg_attr(
    test,
    allow(
        clippy::disallowed_methods,
        clippy::disallowed_macros,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic
    )
)]
//! `mypikpak`: the command line of MyPikPak (`docs/plans/headless-cli.md`).
//! CLI-R1: it parses, sends and prints. It opens no database, no network and no
//! credentials; the app does the work.

mod args;
mod connect;
mod exchange;
mod limits;
mod output;
mod run;
#[cfg(test)]
mod testing;

use std::{io::IsTerminal, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let stdin = std::io::stdin();
    let terminal = stdin.is_terminal();
    let mut input = run::Input {
        lines: &mut stdin.lock(),
        terminal,
    };
    ExitCode::from(output::with_stdio(|output| {
        run::run(&args, &mut input, &connect::System, output)
    }))
}
