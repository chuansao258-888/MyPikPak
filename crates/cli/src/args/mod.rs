//! The arguments, parsed by hand.

mod help;
mod parse;

pub(crate) use help::HELP;
pub(crate) use parse::{Command, parse};
