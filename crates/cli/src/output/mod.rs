//! CLI-R10: everything that is printed goes through here. The answer goes to
//! stdout, all else to stderr. No other file of this crate names them
//! (`cli_r10_only_the_output_folder_writes_to_the_terminal`). The text is
//! UTF-8; on a console the standard library hands it over as Unicode. There is
//! no colour.

mod json;
mod table;

use std::io::{self, IsTerminal, Write};

use mypikpak_domain::control::{ControlData, ControlError, ControlRow};
use serde_json::Value;

pub(crate) struct Output<'a> {
    answer: &'a mut dyn Write,
    messages: &'a mut dyn Write,
    /// The messages reach a person.
    terminal: bool,
    json: bool,
    /// The reader of the answer went away.
    closed: bool,
    empty_message: &'static str,
}

impl<'a> Output<'a> {
    pub(crate) fn new(
        answer: &'a mut dyn Write,
        messages: &'a mut dyn Write,
        terminal: bool,
    ) -> Self {
        Self {
            answer,
            messages,
            terminal,
            json: false,
            closed: false,
            empty_message: "Nothing found.\n",
        }
    }

    pub(crate) fn set_empty_message(&mut self, message: &'static str) {
        self.empty_message = message;
    }

    pub(crate) fn set_json(&mut self, json: bool) {
        self.json = json;
    }

    pub(crate) fn on_terminal(&self) -> bool {
        self.terminal
    }

    fn answer(&mut self, text: &str) {
        // A reader that went away (`mypikpak … | head`) is no error.
        self.closed = self.closed || write(self.answer, text).is_err();
    }

    pub(crate) fn message(&mut self, text: &str) {
        let _ = write(self.messages, text);
    }

    /// An answer the client gives by itself.
    pub(crate) fn local(&mut self, data: Value, text: &str) {
        if self.json {
            self.answer(&json::data_document(None, data));
        } else {
            self.answer(text);
        }
    }

    pub(crate) fn result(
        &mut self,
        app_version: &str,
        account: Option<&str>,
        data: &ControlData,
        rows: &[ControlRow],
    ) {
        if self.json {
            let data = json::result_data(app_version, data, rows);
            self.answer(&json::data_document(account, data));
            return;
        }
        if matches!(data, ControlData::Listed { .. }) && rows.is_empty() {
            self.answer(self.empty_message);
            return;
        }
        self.answer(&table::result_text(app_version, account, data, rows));
        if let Some(note) = table::note(data) {
            self.message(note);
        }
    }

    /// `--follow`. `false`: nobody reads any more.
    pub(crate) fn change(&mut self, row: &ControlRow) -> bool {
        if self.json {
            self.answer(&json::change_line(row));
        } else if self.terminal {
            self.message(&table::change_line(row));
        }
        !self.closed
    }

    /// What was done before a part failed; `--json` has the error alone.
    pub(crate) fn rows_before_error(&mut self, rows: &[ControlRow]) {
        if !self.json {
            self.answer(&table::rows_text(rows));
        }
    }

    /// CLI-R11: what failed stands on stderr in the table mode.
    pub(crate) fn failed_items(&mut self, rows: &[ControlRow]) {
        if !self.json {
            self.message(&table::failed_text(rows));
        }
    }

    /// Prints the error and gives its exit code.
    pub(crate) fn error(&mut self, account: Option<&str>, error: &ControlError) -> u8 {
        if self.json {
            self.answer(&json::error_document(account, error));
        } else {
            self.message(&table::error_text(error));
        }
        if self.closed {
            0
        } else {
            error.code.exit_code()
        }
    }

    pub(crate) fn error_with_rows(
        &mut self,
        account: Option<&str>,
        error: &ControlError,
        rows: &[ControlRow],
    ) -> u8 {
        if self.json && !rows.is_empty() {
            self.answer(&json::partial_error_document(account, error, rows));
            if self.closed {
                0
            } else {
                error.code.exit_code()
            }
        } else {
            self.error(account, error)
        }
    }
}

fn write(to: &mut dyn Write, text: &str) -> io::Result<()> {
    to.write_all(text.as_bytes()).and_then(|()| to.flush())
}

pub(crate) fn with_stdio<T>(work: impl FnOnce(&mut Output<'_>) -> T) -> T {
    let messages = io::stderr();
    let terminal = messages.is_terminal();
    work(&mut Output::new(
        &mut io::stdout().lock(),
        &mut messages.lock(),
        terminal,
    ))
}
