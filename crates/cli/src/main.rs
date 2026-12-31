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
mod output;
mod run;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(output::with_stdio(|output| run::run(&args, output)))
}
