//! What a run is: its key, its state and what is kept of it. SAI-R5: another
//! sound track or source language starts it anew. SAI-R6: a stopped run keeps
//! its lines and goes on from there.

use super::{Piece, TranslatedLine, rounds::done_ms};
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
    /// Name of the uploaded file. `None` until the upload has ended.
    pub file_name: Option<String>,
}

/// One row of `subtitle_ai_runs`, written after every block.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredRun {
    pub request_id: String,
    pub key: RunKey,
    /// What the user chose as 原声, `None`: 自动识别. SAI-R5: another choice
    /// starts the run anew.
    pub asked_source: Option<LanguageCode>,
    /// The language that is heard, as soon as it is known.
    pub source: Option<LanguageCode>,
    pub audio_track: Option<String>,
    pub video_name: String,
    /// `None`: the video lies in the root folder.
    pub parent: Option<EntryId>,
    /// Length of the film.
    pub duration_ms: u64,
    pub done_pieces: Vec<Piece>,
    pub lines: Vec<TranslatedLine>,
    pub state: RunState,
    pub uploaded: Option<EntryId>,
    /// SAI-R6: the name the finished file was given on the drive.
    pub uploaded_name: Option<String>,
    pub updated_at_ms: i64,
}

impl StoredRun {
    pub fn snapshot(&self) -> RunSnapshot {
        let is_complete = matches!(
            self.state,
            RunState::Uploading | RunState::UploadFailed | RunState::Done
        );
        RunSnapshot {
            request_id: self.request_id.clone(),
            key: self.key.clone(),
            source: self.source.clone(),
            state: self.state,
            progress: Progress {
                done: if is_complete {
                    self.duration_ms
                } else {
                    done_ms(&self.done_pieces).min(self.duration_ms)
                },
                total: self.duration_ms,
            },
            line_count: self.lines.len(),
            file_name: if self.state == RunState::Done {
                self.uploaded_name.clone()
            } else {
                None
            },
        }
    }
}

/// The text of the column `done_ranges`: `[[start_ms,length_ms],…]`.
pub fn pieces_to_json(pieces: &[Piece]) -> Result<String, DomainError> {
    let rows: Vec<_> = pieces
        .iter()
        .map(|piece| (piece.start_ms, piece.length_ms))
        .collect();
    serde_json::to_string(&rows).map_err(|_| DomainError::StorageFailed)
}

/// `None`: the value is broken, and its run counts as missing.
pub fn pieces_from_json(text: &str) -> Option<Vec<Piece>> {
    let rows: Vec<(u64, u64)> = serde_json::from_str(text).ok()?;
    let pieces = rows.into_iter().map(|(start_ms, length_ms)| Piece {
        start_ms,
        length_ms,
    });
    Some(pieces.collect())
}

/// The text of the column `lines`: `[[start_ms,end_ms,source,text],…]`.
pub fn lines_to_json(lines: &[TranslatedLine]) -> Result<String, DomainError> {
    let rows: Vec<_> = lines
        .iter()
        .map(|line| (line.start_ms, line.end_ms, &line.source, &line.text))
        .collect();
    serde_json::to_string(&rows).map_err(|_| DomainError::StorageFailed)
}

/// `None`: the value is broken, and its run counts as missing.
pub fn lines_from_json(text: &str) -> Option<Vec<TranslatedLine>> {
    let rows: Vec<(u64, u64, String, String)> = serde_json::from_str(text).ok()?;
    let lines = rows
        .into_iter()
        .map(|(start_ms, end_ms, source, text)| TranslatedLine {
            start_ms,
            end_ms,
            source,
            text,
        });
    Some(lines.collect())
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
    fn sai_r6_the_columns_keep_their_format_and_a_broken_one_is_none() {
        let pieces = vec![Piece::between(10, 30)];
        let text = pieces_to_json(&pieces).unwrap();
        assert_eq!(text, "[[10,20]]");
        assert_eq!(pieces_from_json(&text), Some(pieces));
        let lines = vec![TranslatedLine {
            start_ms: 1,
            end_ms: 2,
            source: "a".into(),
            text: "b".into(),
        }];
        let text = lines_to_json(&lines).unwrap();
        assert_eq!(text, r#"[[1,2,"a","b"]]"#);
        assert_eq!(lines_from_json(&text), Some(lines));
        assert_eq!(pieces_from_json("broken"), None);
        assert_eq!(lines_from_json("[[1,2]]"), None);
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
            asked_source: None,
            source: None,
            audio_track: None,
            video_name: "SENTINEL-NAME".into(),
            parent: None,
            duration_ms: 1,
            done_pieces: vec![],
            lines: vec![line.clone()],
            state: RunState::Stopped,
            uploaded: None,
            uploaded_name: None,
            updated_at_ms: 0,
        };
        let heard = super::super::HeardLine {
            start_ms: 0,
            end_ms: 1,
            text: "SENTINEL-HEARD".into(),
            confidence: -0.1,
            signs: vec![],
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
