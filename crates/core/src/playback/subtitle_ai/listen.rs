//! SAI-R10 a: one round of listening, from the sound to heard lines.

use super::{LanguageCode, Piece};
use std::fmt;

/// Timing of one sign in film time.
#[derive(Clone, PartialEq, Eq)]
pub struct SignTime {
    pub sign: char,
    pub start_ms: u64,
    pub end_ms: u64,
}

impl fmt::Debug for SignTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignTime")
            .field("sign", &"[REDACTED]")
            .field("start_ms", &self.start_ms)
            .field("end_ms", &self.end_ms)
            .finish()
    }
}

/// One line as the speech engine wrote it. Times are times of the film.
#[derive(Clone, PartialEq)]
pub struct HeardLine {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// Mean logarithm of the probability of its signs: 0 is certain, lower is
    /// less certain.
    pub confidence: f32,
    pub signs: Vec<SignTime>,
}

impl fmt::Debug for HeardLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HeardLine")
            .field("start_ms", &self.start_ms)
            .field("end_ms", &self.end_ms)
            .field("text_len", &self.text.len())
            .field("confidence", &self.confidence)
            .finish()
    }
}

/// What came out of one sound file.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// The language asked for, or the one the engine found.
    pub language: LanguageCode,
    pub lines: Vec<HeardLine>,
    /// Where the voice detector found a voice. The second pass and the end of a
    /// line need it.
    pub voices: Vec<Piece>,
    /// Sum of detection probabilities per language; empty when the language was
    /// given or no search ran.
    pub votes: Vec<(LanguageCode, f32)>,
}
