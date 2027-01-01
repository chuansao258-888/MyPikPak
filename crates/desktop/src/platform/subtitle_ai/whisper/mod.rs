//! `WhisperEngine`: implements `SpeechEngine` by running
//! `whisper-vad-speech-segments` and `whisper-cli` through `engine_process`
//! (SAI-R3, SAI-R8, SAI-R9, SAI-R10).

pub mod answer;
pub mod args;
pub mod cut;
pub mod language;
pub mod voices;

use crate::{
    limits::{
        SAI_VAD_THRESHOLD, SAI_WHISPER_BASE_TIMEOUT, SAI_WHISPER_MAX_CMD_UTF16,
        SAI_WHISPER_MAX_TIMEOUT, SAI_WHISPER_TIMEOUT_FACTOR,
    },
    platform::{
        clock,
        engine_process::{self, EngineSpec, Output, RunsPrograms},
        subtitle_ai::{find_exe, log_step, store::EnginePaths},
    },
};
use mypikpak_core::playback::{
    PinFuture,
    subtitle_ai::{
        Heard, HeardLine, LanguageCode, PartId, Piece,
        ports::{SoundFile, SpeechEngine},
    },
};
use mypikpak_domain::error::DomainError;
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const CLI_EXE: &str = "whisper-cli.exe";
const VAD_EXE: &str = "whisper-vad-speech-segments.exe";

/// Adapter that calls `whisper-vad-speech-segments` and `whisper-cli`.
/// Paths are asked from `EnginePaths` anew for every call (SAI-R3).
pub struct WhisperEngine {
    paths: Arc<dyn EnginePaths>,
    runner: Arc<dyn RunsPrograms>,
}

impl WhisperEngine {
    pub fn new(paths: Arc<dyn EnginePaths>) -> Self {
        Self {
            paths,
            runner: Arc::new(engine_process::ProcessRunner),
        }
    }

    pub fn with_runner(paths: Arc<dyn EnginePaths>, runner: Arc<dyn RunsPrograms>) -> Self {
        Self { paths, runner }
    }
}

/// Scales the per-run time limit with the length of the sound (SAI-R9).
pub fn listen_timeout(sound_length_ms: u64) -> Duration {
    let scaled = Duration::from_millis(sound_length_ms).saturating_mul(SAI_WHISPER_TIMEOUT_FACTOR);
    SAI_WHISPER_BASE_TIMEOUT
        .saturating_add(scaled)
        .min(SAI_WHISPER_MAX_TIMEOUT)
}

impl SpeechEngine for WhisperEngine {
    // reuse-ignore: Implements the SpeechEngine::find_language port method.
    fn find_language<'a>(
        &'a self,
        sound: &'a SoundFile,
    ) -> PinFuture<'a, Result<Vec<(LanguageCode, f32)>, DomainError>> {
        Box::pin(async move {
            let started = clock::monotonic_now();
            self.detect_language(sound, started).await
        })
    }

    // reuse-ignore: Implements the SpeechEngine::listen port method.
    fn listen<'a>(
        &'a self,
        sound: &'a SoundFile,
        language: Option<&'a LanguageCode>,
        pieces: &'a [Piece],
    ) -> PinFuture<'a, Result<Heard, DomainError>> {
        Box::pin(async move {
            let started = clock::monotonic_now();
            if pieces.is_empty() {
                self.first_pass(sound, language, started).await
            } else {
                self.second_pass(sound, language, pieces, started).await
            }
        })
    }
}

impl WhisperEngine {
    // reuse-ignore: Runs VAD then whisper-cli for the first pass; args::first_pass only builds CLI flags.
    async fn first_pass(
        &self,
        sound: &SoundFile,
        language: Option<&LanguageCode>,
        started: Instant,
    ) -> Result<Heard, DomainError> {
        let Some((engine_dir, is_cuda)) = resolve_engine(self.paths.as_ref()) else {
            return fail_log(started, "missing_part", None);
        };
        let Some(model) = resolve_model(self.paths.as_ref()) else {
            return fail_log(started, "missing_part", None);
        };
        let Some(vad_model) = self.paths.ready_path(PartId::SileroVad) else {
            return fail_log(started, "missing_part", None);
        };
        let Some(vad_exe) = find_exe(&engine_dir, VAD_EXE) else {
            return fail_log(started, "missing_part", None);
        };
        let Some(cli_exe) = find_exe(&engine_dir, CLI_EXE) else {
            return fail_log(started, "missing_part", None);
        };

        let timeout = listen_timeout(sound.piece.length_ms);
        let vad_spec = EngineSpec {
            program: vad_exe,
            inside: engine_dir.clone(),
            args: voices::args(&sound.path, &vad_model, SAI_VAD_THRESHOLD),
            env: Vec::new(),
        };
        let vad_out = match self.runner.run(&vad_spec, timeout).await {
            Ok(out) => out,
            Err(_) => return fail_log(started, "engine_error", None),
        };
        check_exit(&vad_out, is_cuda, started)?;
        let vad_stdout = String::from_utf8_lossy(&vad_out.stdout);
        let Ok(voices) = voices::parse(&vad_stdout, sound.piece.start_ms) else {
            return fail_log(started, "bad_output", Some(0));
        };

        let out_stem = output_stem_for(&sound.path);
        let json_path = json_path_for(&out_stem);
        let mut cleanup = RemoveOnDrop::default();
        cleanup.push(json_path.clone());

        let cli_spec = EngineSpec {
            program: cli_exe,
            inside: engine_dir,
            args: args::first_pass(&model, &sound.path, language, &out_stem, &vad_model),
            env: Vec::new(),
        };
        let cli_out = match self.runner.run(&cli_spec, timeout).await {
            Ok(out) => out,
            Err(_) => return fail_log(started, "engine_error", None),
        };
        check_exit(&cli_out, is_cuda, started)?;

        let bytes = match std::fs::read(&json_path) {
            Ok(bytes) => bytes,
            Err(_) => return fail_log(started, "bad_output", Some(0)),
        };
        let parsed = match answer::parse(&bytes, sound.piece.start_ms) {
            Ok(parsed) => parsed,
            Err(_) => return fail_log(started, "bad_output", Some(0)),
        };
        drop(cleanup);
        log_step(
            "whisper_listen",
            "ok",
            Some(elapsed_ms(started)),
            Some(parsed.lines.len() as u64),
            Some(0),
        );
        Ok(Heard {
            language: parsed.language,
            lines: parsed.lines,
            voices,
        })
    }

    // reuse-ignore: Runs VAD and whisper-cli -l auto -dl across cut voice places; returns raw per-place entries.
    async fn detect_language(
        &self,
        sound: &SoundFile,
        started: Instant,
    ) -> Result<Vec<(LanguageCode, f32)>, DomainError> {
        let Some((engine_dir, is_cuda)) = resolve_engine(self.paths.as_ref()) else {
            return fail_log(started, "missing_part", None);
        };
        let Some(model) = resolve_model(self.paths.as_ref()) else {
            return fail_log(started, "missing_part", None);
        };
        let Some(vad_model) = self.paths.ready_path(PartId::SileroVad) else {
            return fail_log(started, "missing_part", None);
        };
        let Some(vad_exe) = find_exe(&engine_dir, VAD_EXE) else {
            return fail_log(started, "missing_part", None);
        };
        let Some(cli_exe) = find_exe(&engine_dir, CLI_EXE) else {
            return fail_log(started, "missing_part", None);
        };

        let timeout = listen_timeout(sound.piece.length_ms);
        let vad_spec = EngineSpec {
            program: vad_exe,
            inside: engine_dir.clone(),
            args: voices::args(&sound.path, &vad_model, SAI_VAD_THRESHOLD),
            env: Vec::new(),
        };
        let vad_out = match self.runner.run(&vad_spec, timeout).await {
            Ok(out) => out,
            Err(_) => return fail_log(started, "engine_error", None),
        };
        check_exit(&vad_out, is_cuda, started)?;
        let vad_stdout = String::from_utf8_lossy(&vad_out.stdout);
        let Ok(voices) = voices::parse(&vad_stdout, sound.piece.start_ms) else {
            return fail_log(started, "bad_output", Some(0));
        };

        let rel_places = language::places(&voices, sound.piece);
        if rel_places.is_empty() {
            return Ok(Vec::new());
        }
        let lang_started = clock::monotonic_now();
        let cut_pieces = match cut::cut_pieces(&sound.path, &rel_places) {
            Ok(cut) => cut,
            Err(_) => return fail_log(started, "bad_output", None),
        };
        let mut cleanup = RemoveOnDrop::default();
        for piece in &cut_pieces {
            cleanup.push(piece.path.clone());
        }
        let wav_refs: Vec<&Path> = cut_pieces
            .iter()
            .map(|piece| piece.path.as_path())
            .collect();
        let places_ms = rel_places
            .iter()
            .map(|piece| piece.length_ms)
            .fold(0u64, u64::saturating_add);
        let spec = EngineSpec {
            program: cli_exe,
            inside: engine_dir,
            args: language::args(&model, &wav_refs),
            env: Vec::new(),
        };
        let out = match self.runner.run(&spec, listen_timeout(places_ms)).await {
            Ok(out) => out,
            Err(_) => return fail_log(started, "engine_error", None),
        };
        check_exit(&out, is_cuda, started)?;
        drop(cleanup);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let found = language::parse(&stderr);
        log_step(
            "whisper_language",
            "ok",
            Some(elapsed_ms(lang_started)),
            Some(rel_places.len() as u64),
            Some(0),
        );
        Ok(found)
    }

    // reuse-ignore: Orchestrates second-pass whisper-cli across cut pieces; calls cut::cut_pieces.
    async fn second_pass(
        &self,
        sound: &SoundFile,
        language: Option<&LanguageCode>,
        pieces: &[Piece],
        started: Instant,
    ) -> Result<Heard, DomainError> {
        let Some((engine_dir, is_cuda)) = resolve_engine(self.paths.as_ref()) else {
            return fail_log(started, "missing_part", None);
        };
        let Some(model) = resolve_model(self.paths.as_ref()) else {
            return fail_log(started, "missing_part", None);
        };
        let Some(cli_exe) = find_exe(&engine_dir, CLI_EXE) else {
            return fail_log(started, "missing_part", None);
        };

        let rel_pieces: Vec<Piece> = pieces
            .iter()
            .map(|piece| Piece {
                start_ms: piece.start_ms.saturating_sub(sound.piece.start_ms),
                length_ms: piece.length_ms,
            })
            .collect();
        let cut_pieces = match cut::cut_pieces(&sound.path, &rel_pieces) {
            Ok(cut) => cut,
            Err(_) => return fail_log(started, "bad_output", None),
        };

        let mut cleanup = RemoveOnDrop::default();
        let mut work_items: Vec<(PathBuf, PathBuf, PathBuf, u64, u64)> =
            Vec::with_capacity(cut_pieces.len());
        for (cut_piece, orig_piece) in cut_pieces.into_iter().zip(pieces.iter()) {
            let out_stem = output_stem_for(&cut_piece.path);
            let json_path = json_path_for(&out_stem);
            cleanup.push(cut_piece.path.clone());
            cleanup.push(json_path.clone());
            work_items.push((
                cut_piece.path,
                out_stem,
                json_path,
                orig_piece.start_ms,
                orig_piece.length_ms,
            ));
        }

        let arg_pairs: Vec<(&Path, &Path)> = work_items
            .iter()
            .map(|(wav, stem, _, _, _)| (wav.as_path(), stem.as_path()))
            .collect();
        let batches = args::second_pass_batches(
            &cli_exe,
            &model,
            language,
            &arg_pairs,
            SAI_WHISPER_MAX_CMD_UTF16,
        );

        let mut lines: Vec<HeardLine> = Vec::new();
        let mut heard_lang: Option<LanguageCode> = None;
        let mut offset = 0usize;
        for batch in batches {
            let batch_items = &work_items[offset..offset + batch.len()];
            offset += batch.len();
            let batch_ms = batch_items
                .iter()
                .map(|(_, _, _, _, length_ms)| *length_ms)
                .fold(0u64, u64::saturating_add);
            let cli_spec = EngineSpec {
                program: cli_exe.clone(),
                inside: engine_dir.clone(),
                args: args::second_pass(&model, language, &batch),
                env: Vec::new(),
            };
            let cli_out = match self.runner.run(&cli_spec, listen_timeout(batch_ms)).await {
                Ok(out) => out,
                Err(_) => return fail_log(started, "engine_error", None),
            };
            check_exit(&cli_out, is_cuda, started)?;

            for (_, _, json_path, start_ms, _) in batch_items {
                let bytes = match std::fs::read(json_path) {
                    Ok(bytes) => bytes,
                    Err(_) => return fail_log(started, "bad_output", Some(0)),
                };
                let parsed = match answer::parse(&bytes, *start_ms) {
                    Ok(parsed) => parsed,
                    Err(_) => return fail_log(started, "bad_output", Some(0)),
                };
                if heard_lang.is_none() {
                    heard_lang = Some(parsed.language);
                }
                lines.extend(parsed.lines);
            }
        }
        drop(cleanup);
        let Some(language) = heard_lang.or_else(|| language.cloned()) else {
            return fail_log(started, "bad_output", Some(0));
        };
        log_step(
            "whisper_listen",
            "ok",
            Some(elapsed_ms(started)),
            Some(lines.len() as u64),
            Some(0),
        );
        Ok(Heard {
            language,
            lines,
            voices: Vec::new(),
        })
    }
}

fn resolve_engine(paths: &dyn EnginePaths) -> Option<(PathBuf, bool)> {
    if let Some(dir) = paths.ready_path(PartId::WhisperCuda) {
        Some((dir, true))
    } else {
        paths.ready_path(PartId::WhisperCpu).map(|dir| (dir, false))
    }
}

fn resolve_model(paths: &dyn EnginePaths) -> Option<PathBuf> {
    paths
        .ready_path(PartId::WhisperLargeV3Turbo)
        .or_else(|| paths.ready_path(PartId::WhisperLargeV3))
}

fn output_stem_for(wav: &Path) -> PathBuf {
    let parent = wav.parent().unwrap_or_else(|| Path::new("."));
    let stem = wav.file_stem().unwrap_or_else(|| OsStr::new("sound"));
    parent.join(stem)
}

fn json_path_for(stem: &Path) -> PathBuf {
    let mut name = stem.as_os_str().to_os_string();
    name.push(".json");
    PathBuf::from(name)
}

fn check_exit(output: &Output, is_cuda: bool, started: Instant) -> Result<(), DomainError> {
    if output.code == Some(0) {
        return Ok(());
    }
    let code = if is_cuda && is_cuda_driver_error(&output.stderr, &output.stdout) {
        "cuda_driver"
    } else {
        "exit_failed"
    };
    fail_log(started, code, output.code)
}

/// Checks stderr/stdout in memory only; nothing from program output is logged (SAI-R8).
fn is_cuda_driver_error(stderr: &[u8], stdout: &[u8]) -> bool {
    let matches_cuda = |bytes: &[u8]| {
        let lower = String::from_utf8_lossy(bytes).to_ascii_lowercase();
        lower.contains("cuda driver")
            || lower.contains("no cuda-capable device")
            || lower.contains("cudagetdevicecount")
            || lower.contains("cudart")
            || lower.contains("nvcuda")
            || lower.contains("cuda error")
            || lower.contains("cublas")
    };
    matches_cuda(stderr) || matches_cuda(stdout)
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis().min(u64::MAX as u128) as u64
}

fn fail_log<T>(
    started: Instant,
    code: &'static str,
    exit_code: Option<i32>,
) -> Result<T, DomainError> {
    log_step(
        "whisper_listen",
        code,
        Some(elapsed_ms(started)),
        None,
        exit_code,
    );
    Err(DomainError::FileFailed)
}

/// Removes temporary listening files on read completion, error, or future drop (SAI-R8).
#[derive(Default)]
struct RemoveOnDrop(Vec<PathBuf>);

impl RemoveOnDrop {
    fn push(&mut self, path: PathBuf) {
        self.0.push(path);
    }
}

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests;
