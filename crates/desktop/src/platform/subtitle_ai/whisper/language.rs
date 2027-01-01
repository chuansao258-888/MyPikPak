//! Language detection across several voice places with `whisper-cli -l auto -dl`.

use crate::limits::{SAI_LANGUAGE_PLACE_MS, SAI_LANGUAGE_PLACES};
use mypikpak_core::playback::subtitle_ai::{LanguageCode, Piece};
use std::{ffi::OsString, path::Path};

const DETECT_PREFIX: &str = "whisper_full_with_state: auto-detected language: ";

/// Chooses up to `SAI_LANGUAGE_PLACES` non-overlapping places of up to
/// `SAI_LANGUAGE_PLACE_MS`, each starting at a voice (times relative to `sound`).
// reuse-ignore: Samples evenly spaced voice places for language detection; second_pass::places finds low-confidence lines.
pub fn places(voices: &[Piece], sound: Piece) -> Vec<Piece> {
    let mut rel_voices: Vec<Piece> = voices
        .iter()
        .filter_map(|v| {
            let start = v.start_ms.saturating_sub(sound.start_ms);
            if start >= sound.length_ms {
                return None;
            }
            let end = v
                .end_ms()
                .saturating_sub(sound.start_ms)
                .min(sound.length_ms);
            (end > start).then_some(Piece::between(start, end))
        })
        .collect();
    if rel_voices.is_empty() || sound.length_ms == 0 {
        return Vec::new();
    }
    rel_voices.sort_by_key(|v| v.start_ms);

    let total_speech: u64 = rel_voices
        .iter()
        .map(|v| v.length_ms)
        .fold(0u64, u64::saturating_add);
    let mut chosen: Vec<Piece> = Vec::with_capacity(SAI_LANGUAGE_PLACES);
    let mut last_end = 0u64;

    for i in 0..SAI_LANGUAGE_PLACES {
        let target = total_speech.saturating_mul(i as u64) / SAI_LANGUAGE_PLACES as u64;
        let mut seen = 0u64;
        let mut candidate: Option<Piece> = None;
        for &voice in &rel_voices {
            seen = seen.saturating_add(voice.length_ms);
            if (seen > target || i == 0) && voice.start_ms >= last_end {
                candidate = Some(voice);
                break;
            }
        }
        let Some(voice) = candidate else {
            break;
        };
        let length = SAI_LANGUAGE_PLACE_MS.min(sound.length_ms.saturating_sub(voice.start_ms));
        if length == 0 {
            break;
        }
        let piece = Piece {
            start_ms: voice.start_ms,
            length_ms: length,
        };
        last_end = piece.end_ms();
        chosen.push(piece);
        if last_end >= sound.length_ms {
            break;
        }
    }

    chosen
}

/// Command-line arguments for `whisper-cli -l auto -dl` WITHOUT `-np`
/// (with `-np`, the detected language lines are not printed).
pub fn args(model: &Path, wavs: &[&Path]) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("-m"),
        model.as_os_str().to_os_string(),
        OsString::from("-l"),
        OsString::from("auto"),
        OsString::from("-dl"),
    ];
    for wav in wavs {
        args.push(OsString::from("-f"));
        args.push(wav.as_os_str().to_os_string());
    }
    args
}

/// Reads every `whisper_full_with_state: auto-detected language: <code> (p = <p>)`
/// line from stderr. Unreadable lines are ignored.
pub fn parse(stderr: &str) -> Vec<(LanguageCode, f32)> {
    let mut found = Vec::new();
    for raw_line in stderr.lines() {
        let line = raw_line.trim();
        let Some(rest) = line.strip_prefix(DETECT_PREFIX) else {
            continue;
        };
        let Some((code_str, prob_part)) = rest.split_once(" (p = ") else {
            continue;
        };
        let Some(prob_str) = prob_part.strip_suffix(')') else {
            continue;
        };
        let Ok(code) = LanguageCode::parse(code_str.trim()) else {
            continue;
        };
        let Ok(prob) = prob_str.trim().parse::<f32>() else {
            continue;
        };
        if prob.is_finite() && prob >= 0.0 {
            found.push((code, prob));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice_at(start_s: u64, end_s: u64) -> Piece {
        Piece::between(start_s * 1_000, end_s * 1_000)
    }

    #[test]
    fn sai_r5_places_for_the_language_lie_on_voices() {
        // 600 s sound with voices every 10 s (6 s each).
        let voices_600: Vec<Piece> = (0..60).map(|i| voice_at(i * 10, i * 10 + 6)).collect();
        let places_600 = places(&voices_600, Piece::between(0, 600_000));
        assert_eq!(places_600.len(), SAI_LANGUAGE_PLACES);
        for pair in places_600.windows(2) {
            assert!(
                pair[1].start_ms >= pair[0].end_ms(),
                "places must not overlap"
            );
        }
        for place in &places_600 {
            assert!(
                voices_600.iter().any(|v| v.start_ms == place.start_ms),
                "each place must begin at a voice"
            );
            assert!(place.length_ms <= SAI_LANGUAGE_PLACE_MS);
        }

        // 20 s sound with two voices: returns one clamped place.
        let voices_20 = vec![voice_at(2, 5), voice_at(10, 15)];
        let places_20 = places(&voices_20, Piece::between(0, 20_000));
        assert_eq!(places_20.len(), 1);
        assert_eq!(places_20[0], Piece::between(2_000, 20_000));

        // No voice: returns no place.
        assert!(places(&[], Piece::between(0, 600_000)).is_empty());
    }

    #[test]
    fn sai_r5_the_answer_of_the_language_search_is_read() {
        let stderr = "whisper_init_from_file_with_params_no_state: loading model\r\n\
            whisper_full_with_state: auto-detected language: ja (p = 0.957908)\r\n\
            noise line\r\n\
            whisper_full_with_state: auto-detected language: ja (p = 0.610000)\r\n\
            whisper_full_with_state: auto-detected language: ja (p = 0.580000)\r\n\
            whisper_full_with_state: auto-detected language: ja (p = 0.700000)\r\n\
            whisper_full_with_state: auto-detected language: ja (p = 0.980000)\r\n";
        let detections = parse(stderr);
        assert_eq!(detections.len(), 5);
        assert!(detections.iter().all(|(code, _)| code.as_str() == "ja"));
        let sum: f32 = detections.iter().map(|(_, p)| p).sum();
        assert!((sum - 3.827_908).abs() < 1e-4);

        assert!(parse("no language line here\r\n").is_empty());
    }
}
