//! From the arguments to the exit code (CLI-R11).

use mypikpak_domain::control::ControlErrorCode;

use crate::{
    args::{self, Command},
    output::Output,
};

const DONE: u8 = 0;

pub(crate) fn run(args: &[String], output: &mut Output<'_>) -> u8 {
    match args::parse(args) {
        Some(Command::Help) => {
            output.answer(args::HELP);
            DONE
        }
        Some(Command::Version) => {
            output.answer(concat!("mypikpak ", env!("CARGO_PKG_VERSION"), "\n"));
            DONE
        }
        None => {
            output.message(args::HELP);
            ControlErrorCode::Usage.exit_code()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(args: &[&str]) -> (u8, String, String) {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let (mut answer, mut messages) = (Vec::new(), Vec::new());
        let code = run(&args, &mut Output::new(&mut answer, &mut messages));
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
