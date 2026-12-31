//! CLI-R10: everything that is printed goes through here. The answer goes to
//! stdout, all else to stderr. No other file of this crate names them
//! (`cli_r10_only_the_output_folder_writes_to_the_terminal`).

mod json;
mod table;

use std::io::{self, Write};

pub(crate) struct Output<'a> {
    answer: &'a mut dyn Write,
    messages: &'a mut dyn Write,
}

impl<'a> Output<'a> {
    pub(crate) fn new(answer: &'a mut dyn Write, messages: &'a mut dyn Write) -> Self {
        Self { answer, messages }
    }

    pub(crate) fn answer(&mut self, text: &str) {
        write(self.answer, text);
    }

    pub(crate) fn message(&mut self, text: &str) {
        write(self.messages, text);
    }
}

/// A reader that went away (`mypikpak … | head`) is no error of the command.
fn write(to: &mut dyn Write, text: &str) {
    let _ = to.write_all(text.as_bytes()).and_then(|()| to.flush());
}

pub(crate) fn with_stdio<T>(work: impl FnOnce(&mut Output<'_>) -> T) -> T {
    work(&mut Output::new(
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    ))
}
