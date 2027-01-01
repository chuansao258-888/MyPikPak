//! SAI-R10 b: find voice without a good line and filter the second pass.

use super::{HeardLine, Piece};
use crate::limits::{
    SAI_GOOD_LINE_MAX_MS, SAI_GOOD_LINE_SIGNS_PER_SECOND, SAI_SECOND_PASS_JOIN_GAP_MS,
    SAI_SECOND_PASS_JOIN_MAX_MS, SAI_SECOND_PASS_MAX_SIGNS_PER_SECOND,
    SAI_SECOND_PASS_MIN_CONFIDENCE, SAI_SECOND_PASS_MIN_MS, SAI_SECOND_PASS_PIECE_MS,
    SAI_SECOND_PASS_SLACK_MS,
};

/// Voice intervals not covered by a good first-pass line, in pieces for listening.
// reuse-ignore: SAI-R10 b, finds voice without a good line; used by the round only
pub fn places(voices: &[Piece], lines: &[HeardLine]) -> Vec<Piece> {
    let mut good: Vec<_> = lines.iter().filter(|line| is_good(line)).collect();
    good.sort_by_key(|line| line.start_ms);
    let mut voices = voices.to_vec();
    voices.sort_by_key(|voice| voice.start_ms);
    let mut result = Vec::new();
    for voice in voices {
        let mut at = voice.start_ms;
        let end = voice.end_ms();
        for line in &good {
            if line.end_ms <= at || line.start_ms >= end {
                continue;
            }
            push_pieces(&mut result, at, line.start_ms.min(end));
            at = at.max(line.end_ms).min(end);
        }
        push_pieces(&mut result, at, end);
    }
    joined(result)
}

/// Places with hardly a pause between them are heard as one.
// reuse-ignore: joins near places up to a length; `rounds::add_done` joins only pieces that touch
fn joined(places: Vec<Piece>) -> Vec<Piece> {
    let mut result: Vec<Piece> = Vec::with_capacity(places.len());
    for place in places {
        match result.last_mut() {
            Some(last)
                if place.start_ms.saturating_sub(last.end_ms()) < SAI_SECOND_PASS_JOIN_GAP_MS
                    && place.end_ms().saturating_sub(last.start_ms)
                        < SAI_SECOND_PASS_JOIN_MAX_MS =>
            {
                *last = Piece::between(last.start_ms, place.end_ms().max(last.end_ms()));
            }
            _ => result.push(place),
        }
    }
    result
}

pub fn is_good(line: &HeardLine) -> bool {
    let duration = line.end_ms.saturating_sub(line.start_ms);
    duration <= SAI_GOOD_LINE_MAX_MS
        || signs_per_second(line, duration) >= f64::from(SAI_GOOD_LINE_SIGNS_PER_SECOND)
}

fn signs_per_second(line: &HeardLine, duration_ms: u64) -> f64 {
    line.text.chars().count() as f64 * 1_000.0 / duration_ms.max(1) as f64
}

fn push_pieces(result: &mut Vec<Piece>, mut start: u64, end: u64) {
    while end.saturating_sub(start) >= SAI_SECOND_PASS_MIN_MS {
        let next = start.saturating_add(SAI_SECOND_PASS_PIECE_MS).min(end);
        result.push(Piece::between(start, next));
        start = next;
    }
}

/// Keeps the lines of the second pass that are certain enough and not faster
/// than anybody speaks.
// reuse-ignore: filter by confidence and speed of speech, only for the second pass
pub fn confident(lines: impl IntoIterator<Item = HeardLine>) -> Vec<HeardLine> {
    lines
        .into_iter()
        .filter(|line| {
            let duration = line.end_ms.saturating_sub(line.start_ms) + SAI_SECOND_PASS_SLACK_MS;
            line.confidence > SAI_SECOND_PASS_MIN_CONFIDENCE
                && signs_per_second(line, duration)
                    < f64::from(SAI_SECOND_PASS_MAX_SIGNS_PER_SECOND)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start_ms: u64, end_ms: u64, text: &str, confidence: f32) -> HeardLine {
        HeardLine {
            start_ms,
            end_ms,
            text: text.into(),
            confidence,
            signs: vec![],
        }
    }

    #[test]
    fn sai_r10_a_place_with_a_voice_and_no_good_line_is_heard_again() {
        let voices = [Piece::between(0, 25_000)];
        let lines = [
            line(2_000, 5_000, "good", -0.1),
            line(6_000, 24_000, "weak", -0.1),
        ];
        assert_eq!(
            places(&voices, &lines),
            [
                Piece::between(0, 2_000),
                Piece::between(5_000, 15_000),
                Piece::between(15_000, 25_000)
            ]
        );
    }

    #[test]
    fn short_voices_are_left_alone_and_near_places_are_one() {
        let voices = [
            Piece::between(0, 400),
            Piece::between(5_000, 7_000),
            Piece::between(7_300, 9_000),
            Piece::between(9_500, 11_000),
        ];
        assert_eq!(
            places(&voices, &[]),
            [Piece::between(5_000, 9_000), Piece::between(9_500, 11_000)]
        );
    }

    #[test]
    fn sai_r10_an_unsure_line_of_the_second_pass_is_dropped() {
        let lines = vec![line(0, 1, "a", -0.8), line(1, 2, "b", -0.79)];
        assert_eq!(confident(lines), vec![line(1, 2, "b", -0.79)]);
        let rattled = "x".repeat(40);
        assert_eq!(confident([line(0, 1_000, &rattled, -0.1)]), vec![]);
    }
}
