//! Arguments and output parser for `whisper-vad-speech-segments.exe`
//! (SAI-R10 a). Output timestamps are in centiseconds (1/100 s = 10 ms).

use mypikpak_core::playback::subtitle_ai::Piece;
use mypikpak_domain::error::DomainError;
use std::{ffi::OsString, path::Path};

/// Builds the command-line arguments from the tool's `--help` contract.
/// `-np` suppresses everything except the speech segment lines.
pub fn args(wav: &Path, vad_model: &Path, threshold: f32) -> Vec<OsString> {
    vec![
        OsString::from("-f"),
        wav.as_os_str().to_os_string(),
        OsString::from("-vm"),
        vad_model.as_os_str().to_os_string(),
        OsString::from("-vt"),
        OsString::from(format!("{threshold:.2}")),
        OsString::from("-np"),
    ]
}

/// Parses stdout from `whisper-vad-speech-segments -np` into absolute film-time
/// pieces. Empty output means no voice; any unreadable line is an error.
// reuse-ignore: Parses whisper-vad-speech-segments centisecond lines; unrelated to NFO XML parsing.
pub fn parse(stdout: &str, piece_start_ms: u64) -> Result<Vec<Piece>, DomainError> {
    let mut voices = Vec::new();
    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let rest = line
            .strip_prefix("Speech segment ")
            .ok_or(DomainError::InvalidInput)?;
        let (_index, body) = rest.split_once(':').ok_or(DomainError::InvalidInput)?;
        let body = body.trim();
        let (start_part, end_part) = body.split_once(',').ok_or(DomainError::InvalidInput)?;
        let start_cs = parse_labeled_cs(start_part.trim(), "start = ")?;
        let end_cs = parse_labeled_cs(end_part.trim(), "end = ")?;
        if end_cs < start_cs {
            return Err(DomainError::InvalidInput);
        }
        let start_ms = piece_start_ms.saturating_add(start_cs);
        let end_ms = piece_start_ms.saturating_add(end_cs);
        voices.push(Piece::between(start_ms, end_ms));
    }
    Ok(voices)
}

/// Parses `start = 123.4` or `end = 567` (centiseconds) into milliseconds.
fn parse_labeled_cs(part: &str, label: &str) -> Result<u64, DomainError> {
    let number = part.strip_prefix(label).ok_or(DomainError::InvalidInput)?;
    let centiseconds: f64 = number
        .trim()
        .parse()
        .map_err(|_| DomainError::InvalidInput)?;
    if !centiseconds.is_finite() || centiseconds < 0.0 {
        return Err(DomainError::InvalidInput);
    }
    Ok((centiseconds * 10.0).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_centisecond_segments_in_film_time() {
        let out = "\
Speech segment 0: start = 12.00, end = 145.50
Speech segment 1: start = 200, end = 310
";
        assert_eq!(
            parse(out, 10_000).unwrap(),
            vec![
                Piece::between(10_120, 11_455),
                Piece::between(12_000, 13_100),
            ]
        );
    }

    #[test]
    fn empty_output_means_no_voice_and_unreadable_output_is_an_error() {
        assert_eq!(parse("", 0).unwrap(), vec![]);
        assert_eq!(parse("  \n\t\n", 0).unwrap(), vec![]);
        assert_eq!(
            parse("warning: failed to load model", 0),
            Err(DomainError::InvalidInput)
        );
        assert_eq!(
            parse("Speech segment 0: start = 50, end = 10", 0),
            Err(DomainError::InvalidInput)
        );
        assert_eq!(
            parse("Speech segment 0: start = -1, end = 10", 0),
            Err(DomainError::InvalidInput)
        );
    }

    #[test]
    fn builds_expected_vad_arguments() {
        let cmd = args(
            Path::new("work/a.wav"),
            Path::new("models/silero.bin"),
            0.35,
        );
        let strings: Vec<&str> = cmd.iter().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(
            strings,
            [
                "-f",
                "work/a.wav",
                "-vm",
                "models/silero.bin",
                "-vt",
                "0.35",
                "-np",
            ]
        );
    }
}
