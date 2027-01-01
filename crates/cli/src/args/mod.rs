//! The arguments, parsed by hand. `commands` is the one list of commands; the
//! parser, the help and the completion read it.

pub(crate) mod commands;
mod completion;
mod help;
mod nearest;
mod parse;

pub(crate) use completion::powershell;
pub(crate) use help::{help_tree, text_of};
pub(crate) use parse::{Action, Call, FromKind, Globals, check_count, item_of, parse, wants_json};
