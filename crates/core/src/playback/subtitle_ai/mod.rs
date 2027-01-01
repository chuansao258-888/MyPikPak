//! SAI: subtitles that this computer hears and translates
//! (`docs/plans/subtitle-translate.md`). A run belongs to a video, not to the
//! player window. SAI-R8: no line, name or path of a film goes into a log; the
//! guard `sai_r8_logs_only_through_the_named_function` holds this folder.

pub mod detect;
pub mod language;
mod lines;
mod listen;
mod merge;
mod parts;
pub mod ports;
mod rounds;
mod run;
mod second_pass;
mod service;
mod srt;
mod translate;

pub use crate::limits::{
    SAI_BACKGROUND_LINES, SAI_BLOCK_LINES, SAI_ENGINE_IDLE_MS, SAI_FIRST_ROUND_MS,
    SAI_GOOD_LINE_MAX_MS, SAI_GOOD_LINE_SIGNS_PER_SECOND, SAI_LANGUAGE_CODE_MAX_CHARS,
    SAI_LATER_ROUND_MS, SAI_LINE_BASE_MS, SAI_LINE_MIN_MS, SAI_LINE_PER_SIGN_MS,
    SAI_MIN_BATTERY_PERCENT, SAI_QUEUE_MAX, SAI_RELOAD_INTERVAL_MS, SAI_RUN_KEEP_MS,
    SAI_SECOND_PASS_MIN_CONFIDENCE, SAI_SECOND_PASS_PIECE_MS, SAI_SECOND_ROUND_MS,
    SAI_SEEK_MOVES_START_MS,
};
pub use listen::{Heard, HeardLine, SignTime, can_listen_to};
pub use parts::{
    Card, PARTS, Part, PartId, PartKind, PartPlace, PartState, PartStatus, parts_are_ready,
};
pub use ports::AiSubtitleSource;
pub use rounds::Piece;
pub use run::{
    LanguageCode, Progress, RunKey, RunSnapshot, RunState, StoredRun, lines_from_json,
    lines_to_json, pieces_from_json, pieces_to_json,
};
pub use service::{
    StartOutcome, StartRequest, SubtitleAiDeps, SubtitleAiService, choose_run_of_entry,
};
pub use translate::{
    TranslateBlock, TranslatedLine, can_translate_into, prompt as translate_prompt,
};
