//! What the core of the AI subtitles needs from outside. Dropping a future ends
//! its work: a program is killed, a download keeps its `.part` for the next try.

use super::{
    Card, Heard, LanguageCode, PartId, PartStatus, Piece, RunKey, StoredRun, TranslateBlock,
};
use crate::playback::PinFuture;
use mypikpak_domain::{error::DomainError, playback::EntryId};
use std::{fmt, path::PathBuf};
use tokio::sync::watch;

/// The sound of one piece as a WAV file (16 kHz, mono) in the app data folder.
#[derive(Clone, PartialEq, Eq)]
pub struct SoundFile {
    pub piece: Piece,
    pub path: PathBuf,
}

impl fmt::Debug for SoundFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SoundFile")
            .field("piece", &self.piece)
            .finish_non_exhaustive()
    }
}

pub trait SoundSource: Send + Sync {
    /// Length of the film in milliseconds, as the decoder reads it.
    fn length_ms<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        audio_track: Option<&'a str>,
    ) -> PinFuture<'a, Result<u64, DomainError>>;
    /// `audio_track`: the track the player uses, `None` for the first one.
    fn piece<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        audio_track: Option<&'a str>,
        piece: Piece,
    ) -> PinFuture<'a, Result<SoundFile, DomainError>>;
    /// Deletes every sound file and what was written from it: after a round, on
    /// sign-out and at the start of the app.
    fn clear(&self) -> PinFuture<'_, ()>;
}

pub trait SpeechEngine: Send + Sync {
    /// Finds the spoken language at several voice places, returning one raw
    /// `(code, p)` entry per place (not summed). Empty when nobody speaks or
    /// nothing was readable.
    fn find_language<'a>(
        &'a self,
        sound: &'a SoundFile,
    ) -> PinFuture<'a, Result<Vec<(LanguageCode, f32)>, DomainError>>;
    /// First pass: `pieces` is empty and the whole file is heard with the voice
    /// detector. Second pass: only `pieces`, each written down alone.
    /// `language`: `None` lets the engine listen with auto detection.
    // reuse-ignore: port function; `Heard` is what it returns
    fn listen<'a>(
        &'a self,
        sound: &'a SoundFile,
        language: Option<&'a LanguageCode>,
        pieces: &'a [Piece],
    ) -> PinFuture<'a, Result<Heard, DomainError>>;
}

pub trait TranslateEngine: Send + Sync {
    /// Sends the prompt that `translate.rs` writes for the block and gives the
    /// answer of the model as it is; the numbers are checked there.
    fn translate<'a>(
        &'a self,
        block: &'a TranslateBlock,
    ) -> PinFuture<'a, Result<String, DomainError>>;
    /// Ends the program and gives its video memory back: before listening when
    /// both do not fit, after the idle time, and on sign-out.
    fn release(&self) -> PinFuture<'_, ()>;
}

/// The programs and models on this computer.
pub trait PartStore: Send + Sync {
    /// The parts this computer needs. The value comes from memory and never from
    /// the disk; it changes with every step of a search or a download.
    fn watch(&self) -> watch::Receiver<Vec<PartStatus>>;
    /// SAI-R3: looks for the files again, in the background of the caller.
    fn detect(&self) -> PinFuture<'_, Result<(), DomainError>>;
    /// SAI-R4: free and needed bytes at the place of the parts, `folder` being a
    /// grant of the system dialog and `None` the folder in use.
    fn space<'a>(
        &'a self,
        folder: Option<&'a str>,
    ) -> PinFuture<'a, Result<PartSpace, DomainError>>;
    /// SAI-R4: loads every missing part, one file at a time, and returns when all
    /// are there.
    fn download<'a>(&'a self, folder: Option<&'a str>) -> PinFuture<'a, Result<(), DomainError>>;
    /// SAI-R3: uses the file behind a grant of the system dialog for this part.
    fn use_picked<'a>(
        &'a self,
        part: PartId,
        file: &'a str,
    ) -> PinFuture<'a, Result<(), DomainError>>;
    /// SAI-R13: deletes only what the app has downloaded.
    fn delete_downloaded(&self) -> PinFuture<'_, Result<(), DomainError>>;
    /// The own folder of the parts, `MyPikPak-AI`.
    fn folder_path(&self) -> String {
        String::new()
    }
    /// The card this computer uses for the parts.
    // reuse-ignore: PartStore port method; Card is the graphics kind of the parts table
    fn card(&self) -> Card {
        Card::Others
    }
    /// SAI-R13: bytes of the files the app itself wrote.
    fn installed_bytes(&self) -> u64 {
        0
    }
    /// SAI-R3: which part the file behind a grant is. `None`: it fits neither.
    fn identify_picked<'a>(
        &'a self,
        _file: &'a str,
    ) -> PinFuture<'a, Result<Option<PartId>, DomainError>> {
        Box::pin(async { Ok(None) })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartSpace {
    pub free_bytes: u64,
    pub needed_bytes: u64,
}

/// The table `subtitle_ai_runs`. Blocking, as every store port.
pub trait RunStore: Send + Sync {
    fn load_run(&self, key: &RunKey) -> Result<Option<StoredRun>, DomainError>;
    /// Every stored run of this video, any target language.
    fn load_runs_of_entry(
        &self,
        account: &str,
        entry: &EntryId,
    ) -> Result<Vec<StoredRun>, DomainError>;
    fn save_run(&self, run: &StoredRun) -> Result<(), DomainError>;
    /// Runs of this account whose upload may be under way since an earlier start
    /// of the app.
    fn list_open_uploads(&self, account: &str) -> Result<Vec<StoredRun>, DomainError>;
    fn delete_runs_before(&self, updated_at_ms: i64) -> Result<(), DomainError>;
}

/// Shows the lines in the player. SAI-R7: it does so only while the user still
/// has this subtitle chosen; an error never ends the run.
pub trait SubtitleView: Send + Sync {
    fn show<'a>(
        &'a self,
        key: &'a RunKey,
        srt_text: &'a str,
    ) -> PinFuture<'a, Result<(), DomainError>>;
    /// SAI-R6: the finished file is on the drive. The default does nothing.
    // reuse-ignore: view callback after the drive has the file; ActiveRun::uploaded is the stored id
    fn note_upload<'a>(
        &'a self,
        _key: &'a RunKey,
        _file: &'a EntryId,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

/// The state of this computer, from memory.
pub trait Computer: Send + Sync {
    /// The video memory holds listening and translating at the same time.
    fn engines_fit_together(&self) -> bool;
    /// `None`: on mains, or a computer without a battery.
    fn battery_percent(&self) -> Option<u8>;
}

/// SAI-R12: what the main window tells about a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunNotice {
    /// The player was closed, the run was not.
    GoesOn,
    Done,
    /// Also a start that had waited for its download and could not run.
    Failed,
}

pub trait RunListener: Send + Sync {
    /// Returns at once. `run_id` is the `request_id` of the run.
    fn notice(&self, notice: RunNotice, run_id: &str, video_name: &str);
}

/// SAI-R7: the newest lines of a video, from a live run or a stored one.
/// Reading a stored run is a store call; the player never waits for it on the
/// way to the first frame.
pub trait AiSubtitleSource: Send + Sync {
    fn newest_lines<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<Option<String>, DomainError>>;
}

/// Puts the finished file beside the video. `parent` is `None` in the root.
pub trait SubtitleUpload: Send + Sync {
    /// Those of `names` that the folder has already, read live.
    fn taken_names<'a>(
        &'a self,
        account: &'a str,
        parent: Option<&'a EntryId>,
        names: &'a [String],
    ) -> PinFuture<'a, Result<Vec<String>, DomainError>>;
    fn put<'a>(
        &'a self,
        account: &'a str,
        parent: Option<&'a EntryId>,
        name: &'a str,
        bytes: Vec<u8>,
        request_id: &'a str,
    ) -> PinFuture<'a, Result<EntryId, DomainError>>;
    /// What became of an earlier `put` with this id; waits for one that is still
    /// under way. `None`: no file came of it, or the queue does not know it. An
    /// error: nobody can tell, so nothing is sent again.
    fn outcome<'a>(
        &'a self,
        account: &'a str,
        request_id: &'a str,
    ) -> PinFuture<'a, Result<Option<EntryId>, DomainError>>;
}
