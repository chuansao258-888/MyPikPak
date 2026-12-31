//! What a run is: its key, its state and what is kept of it. SAI-R5: another
//! sound track or source language starts it anew. SAI-R6: a stopped run keeps
//! its lines and goes on from there.

use super::{Piece, TranslatedLine};
use crate::limits::SAI_LANGUAGE_CODE_MAX_CHARS;
use mypikpak_domain::{error::DomainError, playback::EntryId};
use std::fmt;

/// `ja`, `zh`, `zh-Hant` … It becomes a tag of the file name and an argument of
/// a program, so only letters, digits and `-` pass, and a letter comes first.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LanguageCode(String);

impl LanguageCode {
    pub fn parse(code: &str) -> Result<Self, DomainError> {
        let valid = (2..=SAI_LANGUAGE_CODE_MAX_CHARS).contains(&code.len())
            && code.starts_with(|first: char| first.is_ascii_alphabetic())
            && code
                .chars()
                .all(|sign| sign.is_ascii_alphanumeric() || sign == '-');
        valid
            .then(|| Self(code.to_owned()))
            .ok_or(DomainError::InvalidInput)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct RunKey {
    pub account: String,
    pub entry: EntryId,
    pub target: LanguageCode,
}

impl fmt::Debug for RunKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunKey")
            .field("account", &"[REDACTED]")
            .field("entry", &self.entry)
            .field("target", &self.target)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    /// Another run comes first (SAI-R12), or the player is buffering (SAI-R9).
    Waiting,
    Listening,
    Translating,
    /// By the user, or because the app ended. The lines are kept.
    Stopped,
    /// Every line is there; the file is on its way to the drive.
    Uploading,
    /// SAI-R6: the lines are complete, 「重试」 sends the file again.
    UploadFailed,
    Done,
    Failed(DomainError),
}

/// How far a run or a download is, in the unit of its owner (ms or bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

/// What the panel, a notice and the command line see of a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunSnapshot {
    /// Made with the run. It names the run outside of the core, and every try of
    /// its upload carries it, so that one run never makes two files.
    pub request_id: String,
    pub key: RunKey,
    /// `None` until the language is known.
    pub source: Option<LanguageCode>,
    pub state: RunState,
    /// Finished time of the film.
    pub progress: Progress,
    pub line_count: usize,
}

/// One row of `subtitle_ai_runs`, written after every round.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredRun {
    pub request_id: String,
    pub key: RunKey,
    pub source: Option<LanguageCode>,
    pub audio_track: Option<String>,
    pub video_name: String,
    /// `None`: the video lies in the root folder.
    pub parent: Option<EntryId>,
    pub done_pieces: Vec<Piece>,
    pub lines: Vec<TranslatedLine>,
    pub state: RunState,
    pub uploaded: Option<EntryId>,
    pub updated_at_ms: i64,
}

impl fmt::Debug for StoredRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredRun")
            .field("request_id", &self.request_id)
            .field("key", &self.key)
            .field("done_pieces", &self.done_pieces)
            .field("lines_len", &self.lines.len())
            .field("state", &self.state)
            .field("updated_at_ms", &self.updated_at_ms)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_code_is_safe_in_a_file_name_and_as_an_argument() {
        for good in ["ja", "zh", "zh-Hant", "yue"] {
            assert_eq!(LanguageCode::parse(good).unwrap().as_str(), good);
        }
        for bad in [
            "",
            "z",
            "-l",
            "zh.srt",
            "../zh",
            "zh Hant",
            "中文",
            "zh-Hant-Hant-Hant",
        ] {
            assert_eq!(LanguageCode::parse(bad), Err(DomainError::InvalidInput));
        }
    }

    #[test]
    fn sai_r8_debug_output_holds_no_line_and_no_name() {
        let line = TranslatedLine {
            start_ms: 0,
            end_ms: 1,
            source: "SENTINEL-SOURCE".into(),
            text: "SENTINEL-TEXT".into(),
        };
        let run = StoredRun {
            request_id: "r-1".into(),
            key: RunKey {
                account: "SENTINEL-ACCOUNT".into(),
                entry: EntryId("e".into()),
                target: LanguageCode::parse("zh").unwrap(),
            },
            source: None,
            audio_track: None,
            video_name: "SENTINEL-NAME".into(),
            parent: None,
            done_pieces: vec![],
            lines: vec![line.clone()],
            state: RunState::Stopped,
            uploaded: None,
            updated_at_ms: 0,
        };
        let heard = super::super::HeardLine {
            start_ms: 0,
            end_ms: 1,
            text: "SENTINEL-HEARD".into(),
            confidence: -0.1,
        };
        let block = super::super::TranslateBlock {
            target: LanguageCode::parse("zh").unwrap(),
            background: vec!["SENTINEL-BACKGROUND".into()],
            lines: vec!["SENTINEL-LINE".into()],
        };
        let text = format!("{line:?} {run:?} {heard:?} {block:?}");
        assert!(!text.contains("SENTINEL"), "{text}");
    }
}
