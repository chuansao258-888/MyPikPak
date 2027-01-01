//! SAI-R10 a: one round of listening, from the sound to heard lines.

use super::{LanguageCode, Piece};
use std::fmt;

/// The languages whisper.cpp knows. With any other code it ends without a result.
const SPOKEN: [&str; 100] = [
    "en", "zh", "de", "es", "ru", "ko", "fr", "ja", "pt", "tr", "pl", "ca", "nl", "ar", "sv", "it",
    "id", "hi", "fi", "vi", "he", "uk", "el", "ms", "cs", "ro", "da", "hu", "ta", "no", "th", "ur",
    "hr", "bg", "lt", "la", "mi", "ml", "cy", "sk", "te", "fa", "lv", "bn", "sr", "az", "sl", "kn",
    "et", "mk", "br", "eu", "is", "hy", "ne", "mn", "bs", "kk", "sq", "sw", "gl", "mr", "pa", "si",
    "km", "sn", "yo", "so", "af", "oc", "ka", "be", "tg", "sd", "gu", "am", "yi", "lo", "uz", "fo",
    "ht", "ps", "tk", "nn", "mt", "sa", "lb", "my", "bo", "tl", "mg", "as", "tt", "haw", "ln",
    "ha", "ba", "jw", "su", "yue",
];

pub fn can_listen_to(language: &str) -> bool {
    SPOKEN.contains(&language)
}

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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sai_r5_every_spoken_language_of_the_panel_is_known() {
        let list = include_str!("../../../../../ui/src/features/player/subtitleAi/languages.ts");
        let list = list.split("SOURCE_LANGUAGES").nth(1).unwrap();
        let codes: Vec<&str> = list
            .split("];")
            .next()
            .unwrap()
            .split('"')
            .skip(1)
            .step_by(2)
            .collect();
        assert!(codes.len() > 90, "{codes:?}");
        for code in codes {
            assert!(can_listen_to(code), "{code}");
        }
        assert!(!can_listen_to("zz9") && !can_listen_to("auto"));
    }
}
