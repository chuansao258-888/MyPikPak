//! Command-line arguments for `whisper-cli` (SAI-R10 g). No prompt is ever
//! passed, and `-mc 0` prevents previous text from leaking into later lines.

use mypikpak_core::playback::subtitle_ai::LanguageCode;
use std::{
    ffi::{OsStr, OsString},
    path::Path,
};

/// Returns the `-of` base path without a trailing `.json` extension.
pub fn output_stem(path: &Path) -> OsString {
    match path.extension() {
        Some(ext) if ext.eq_ignore_ascii_case("json") => path.with_extension("").into_os_string(),
        _ => path.as_os_str().to_os_string(),
    }
}

/// First pass: listens to one WAV file with Silero VAD enabled, no context, and
/// no prompt (SAI-R10 a, g).
pub fn first_pass(
    model: &Path,
    wav: &Path,
    language: Option<&LanguageCode>,
    out_without_ext: &Path,
    vad_model: &Path,
) -> Vec<OsString> {
    vec![
        OsString::from("-m"),
        model.as_os_str().to_os_string(),
        OsString::from("-f"),
        wav.as_os_str().to_os_string(),
        OsString::from("-l"),
        language_arg(language),
        OsString::from("-ojf"),
        OsString::from("-of"),
        output_stem(out_without_ext),
        OsString::from("-np"),
        OsString::from("-mc"),
        OsString::from("0"),
        OsString::from("--vad"),
        OsString::from("--vad-model"),
        vad_model.as_os_str().to_os_string(),
    ]
}

/// Second pass: listens to all cut pieces in a single run without `--vad` so
/// the model is loaded once (SAI-R10 b, g).
pub fn second_pass(
    model: &Path,
    language: Option<&LanguageCode>,
    pieces: &[(&Path, &Path)],
) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("-m"),
        model.as_os_str().to_os_string(),
        OsString::from("-l"),
        language_arg(language),
        OsString::from("-ojf"),
        OsString::from("-np"),
        OsString::from("-mc"),
        OsString::from("0"),
    ];
    for (wav, out_without_ext) in pieces {
        args.push(OsString::from("-f"));
        args.push(wav.as_os_str().to_os_string());
        args.push(OsString::from("-of"));
        args.push(output_stem(out_without_ext));
    }
    args
}

/// Splits second-pass `(wav, out_without_ext)` pieces into ordered batches
/// so each `whisper-cli` command line stays below `max_utf16_units` (SAI-R10).
/// Every piece is kept in order; a single piece that cannot fit still gets
/// its own batch so no piece is dropped.
// reuse-ignore: Pure batch-splitting helper for WhisperEngine::second_pass; WhisperEngine::second_pass calls it.
pub fn second_pass_batches<'a>(
    program: &Path,
    model: &Path,
    language: Option<&LanguageCode>,
    pieces: &[(&'a Path, &'a Path)],
    max_utf16_units: usize,
) -> Vec<Vec<(&'a Path, &'a Path)>> {
    if pieces.is_empty() {
        return Vec::new();
    }
    let header_args = second_pass(model, language, &[]);
    let base_len = command_line_utf16_len(program.as_os_str(), &header_args);
    let f_len = 1 + windows_arg_utf16_len(OsStr::new("-f"), false);
    let of_len = 1 + windows_arg_utf16_len(OsStr::new("-of"), false);

    let mut batches: Vec<Vec<(&'a Path, &'a Path)>> = Vec::new();
    let mut current: Vec<(&'a Path, &'a Path)> = Vec::new();
    let mut current_len = base_len;

    for &(wav, out_without_ext) in pieces {
        let stem = output_stem(out_without_ext);
        let piece_len = f_len
            + 1
            + windows_arg_utf16_len(wav.as_os_str(), false)
            + of_len
            + 1
            + windows_arg_utf16_len(stem.as_os_str(), false);

        if !current.is_empty() && current_len.saturating_add(piece_len) >= max_utf16_units {
            batches.push(current);
            current = Vec::new();
            current_len = base_len;
        }
        current.push((wav, out_without_ext));
        current_len = current_len.saturating_add(piece_len);
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

/// Length in UTF-16 code units of `program` followed by `args`, quoted and
/// space-separated as Windows `CreateProcessW` receives them.
pub fn command_line_utf16_len(program: &OsStr, args: &[OsString]) -> usize {
    let mut len = windows_arg_utf16_len(program, true);
    for arg in args {
        len = len
            .saturating_add(1)
            .saturating_add(windows_arg_utf16_len(arg.as_os_str(), false));
    }
    len
}

fn windows_arg_utf16_len(arg: &OsStr, force_quotes: bool) -> usize {
    let units = utf16_units(arg);
    let space = u16::from(b' ');
    let tab = u16::from(b'\t');
    let quote = u16::from(b'"');
    let backslash = u16::from(b'\\');
    let needs_quotes =
        force_quotes || units.is_empty() || units.iter().any(|&u| u == space || u == tab);

    let mut len = usize::from(needs_quotes) * 2;
    let mut backslashes = 0usize;
    for &u in &units {
        if u == backslash {
            backslashes += 1;
        } else if u == quote {
            len = len.saturating_add(backslashes * 2 + 2);
            backslashes = 0;
        } else {
            len = len.saturating_add(backslashes + 1);
            backslashes = 0;
        }
    }
    len.saturating_add(if needs_quotes {
        backslashes * 2
    } else {
        backslashes
    })
}

#[cfg(windows)]
fn utf16_units(arg: &OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    arg.encode_wide().collect()
}

#[cfg(not(windows))]
fn utf16_units(arg: &OsStr) -> Vec<u16> {
    arg.to_string_lossy().encode_utf16().collect()
}

fn language_arg(language: Option<&LanguageCode>) -> OsString {
    OsString::from(language.map_or("auto", LanguageCode::as_str))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_strings(args: &[OsString]) -> Vec<&str> {
        args.iter().map(|arg| arg.to_str().unwrap()).collect()
    }

    fn flag_value<'a>(args: &'a [&'a str], flag: &str) -> Option<&'a str> {
        args.iter()
            .position(|arg| *arg == flag)
            .and_then(|index| args.get(index + 1).copied())
    }

    #[test]
    fn sai_r10_listening_keeps_no_context_and_gets_no_prompt() {
        let ja = LanguageCode::parse("ja").unwrap();
        let first = first_pass(
            Path::new("models/whisper.bin"),
            Path::new("work/chunk.wav"),
            Some(&ja),
            Path::new("work/chunk.json"),
            Path::new("models/silero.bin"),
        );
        let first = to_strings(&first);
        assert_eq!(
            first,
            [
                "-m",
                "models/whisper.bin",
                "-f",
                "work/chunk.wav",
                "-l",
                "ja",
                "-ojf",
                "-of",
                "work/chunk",
                "-np",
                "-mc",
                "0",
                "--vad",
                "--vad-model",
                "models/silero.bin",
            ]
        );

        let auto = first_pass(
            Path::new("models/whisper.bin"),
            Path::new("work/chunk.wav"),
            None,
            Path::new("work/chunk"),
            Path::new("models/silero.bin"),
        );
        let auto = to_strings(&auto);
        assert_eq!(flag_value(&auto, "-l"), Some("auto"));
        assert_eq!(flag_value(&auto, "-mc"), Some("0"));
        assert!(!auto.contains(&"--prompt"));
        assert!(!auto.contains(&"--carry-initial-prompt"));
    }

    #[test]
    fn sai_r10_a_second_pass_loads_the_model_once() {
        let args = second_pass(
            Path::new("models/whisper.bin"),
            None,
            &[
                (Path::new("work/p0.wav"), Path::new("work/p0")),
                (Path::new("work/p1.wav"), Path::new("work/p1.json")),
                (Path::new("work/p2.wav"), Path::new("work/p2")),
            ],
        );
        let args = to_strings(&args);
        assert_eq!(args.iter().filter(|arg| **arg == "-m").count(), 1);
        assert_eq!(args.iter().filter(|arg| **arg == "-f").count(), 3);
        assert_eq!(args.iter().filter(|arg| **arg == "-of").count(), 3);
        assert_eq!(flag_value(&args, "-l"), Some("auto"));
        assert_eq!(flag_value(&args, "-mc"), Some("0"));
        assert!(!args.contains(&"--vad"));
        assert!(!args.contains(&"--vad-model"));
        assert!(!args.contains(&"--prompt"));
        assert!(!args.contains(&"--carry-initial-prompt"));
        assert!(args.windows(2).any(|w| w == ["-of", "work/p1"]));
    }

    #[test]
    fn sai_r10_second_pass_batches_respect_utf16_limit_and_order() {
        let program = Path::new(r"C:\My Programs\whisper-cli.exe");
        let model = Path::new(r"C:\My Models\whisper.bin");
        let pieces: Vec<(&Path, &Path)> = vec![
            (
                Path::new(r"C:\User Data\sound.part-0.wav"),
                Path::new(r"C:\User Data\sound.part-0"),
            ),
            (
                Path::new(r"C:\User Data\sound.part-1.wav"),
                Path::new(r"C:\User Data\sound.part-1"),
            ),
            (
                Path::new(r"C:\User Data\sound.part-2.wav"),
                Path::new(r"C:\User Data\sound.part-2"),
            ),
        ];

        // Normal case: fits in one batch.
        let single = second_pass_batches(program, model, None, &pieces, 30_000);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0], pieces);

        // Tight limit: splits while staying strictly below the limit and keeping order.
        let one_len =
            command_line_utf16_len(program.as_os_str(), &second_pass(model, None, &pieces[..1]));
        let split = second_pass_batches(program, model, None, &pieces, one_len + 10);
        assert_eq!(split.len(), 3);
        for batch in &split {
            let len = command_line_utf16_len(program.as_os_str(), &second_pass(model, None, batch));
            assert!(len < one_len + 10, "len={len}");
        }
        let flattened: Vec<(&Path, &Path)> = split.into_iter().flatten().collect();
        assert_eq!(flattened, pieces);

        // Oversized single piece is never dropped.
        let oversized = second_pass_batches(program, model, None, &pieces[..1], 10);
        assert_eq!(oversized, vec![vec![pieces[0]]]);

        // Spaces and trailing backslash match Windows quoting rules.
        let quoted = windows_arg_utf16_len(OsStr::new(r"C:\My Folder\"), false);
        assert_eq!(quoted, r#""C:\My Folder\\""#.encode_utf16().count());
    }
}
