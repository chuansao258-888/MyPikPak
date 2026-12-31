//! SAI-R10 e: makes the blocks, writes the prompt with numbered lines, and
//! checks that the numbers come back one to one. A block that lost them is asked
//! again line by line, a line still in the source script once more alone.

use super::LanguageCode;
use std::fmt;

/// One question to the translator.
#[derive(Clone, PartialEq, Eq)]
pub struct TranslateBlock {
    pub target: LanguageCode,
    /// The lines before, so that the block makes sense. They are not translated.
    pub background: Vec<String>,
    pub lines: Vec<String>,
}

impl fmt::Debug for TranslateBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranslateBlock")
            .field("target", &self.target)
            .field("background_len", &self.background.len())
            .field("lines_len", &self.lines.len())
            .finish()
    }
}

/// One finished line. Times are times of the film.
#[derive(Clone, PartialEq, Eq)]
pub struct TranslatedLine {
    pub start_ms: u64,
    pub end_ms: u64,
    pub source: String,
    pub text: String,
}

impl fmt::Debug for TranslatedLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranslatedLine")
            .field("start_ms", &self.start_ms)
            .field("end_ms", &self.end_ms)
            .field("source_len", &self.source.len())
            .field("text_len", &self.text.len())
            .finish()
    }
}
