//! SAI-R10 d and f: cuts long speech and sets the end of every line.

use super::{HeardLine, Piece, SignTime};
use crate::limits::{
    SAI_CUT_LINE_MS, SAI_CUT_LINE_SIGNS, SAI_CUT_SIDE_MIN_SIGNS, SAI_LINE_BASE_MS, SAI_LINE_MIN_MS,
    SAI_LINE_PER_SIGN_MS,
};

/// Marks that end a part of a sentence. An ASCII mark counts only before a
/// space, so that `3.5` stays whole.
const WIDE_MARKS: &str = "。！？、";
const SPACED_MARKS: &str = ".!?,";

/// Cuts long lines, then ends each one with its speech, after the time it takes
/// to read it, or at the next line. `voices` is where the detector heard speech.
// reuse-ignore: SAI-R10 d and f, the only place that cuts heard lines and sets their ends
pub fn prepare(lines: Vec<HeardLine>, voices: &[Piece]) -> Vec<HeardLine> {
    let mut result: Vec<HeardLine> = lines.into_iter().flat_map(cut).collect();
    result.sort_by_key(|line| line.start_ms);
    for i in 0..result.len() {
        let next = result
            .get(i + 1)
            .map(|line| line.start_ms)
            .unwrap_or(u64::MAX);
        let line = &mut result[i];
        let reading = SAI_LINE_BASE_MS
            .saturating_add(SAI_LINE_PER_SIGN_MS.saturating_mul(line.text.chars().count() as u64))
            .max(SAI_LINE_MIN_MS);
        line.end_ms = speech_end(line, voices)
            .min(line.start_ms.saturating_add(reading))
            .min(next);
    }
    result
}

/// The engine lets a line stand through silence, the voice detector does not.
// reuse-ignore: ends a heard line with its voice; `second_pass::places` looks for voices without a line
fn speech_end(line: &HeardLine, voices: &[Piece]) -> u64 {
    voices
        .iter()
        .filter(|voice| voice.start_ms < line.end_ms && voice.end_ms() > line.start_ms)
        .map(Piece::end_ms)
        .max()
        .map_or(line.end_ms, |end| end.min(line.end_ms))
}

/// What holds for a whole line while its parts are cut.
#[derive(Clone, Copy)]
struct Script {
    /// The engine gave the time of every sign.
    timed: bool,
    /// Its words stand between spaces.
    spaced: bool,
}

fn cut(line: HeardLine) -> Vec<HeardLine> {
    let chars: Vec<char> = line.text.chars().collect();
    if fits(chars.len(), line.end_ms.saturating_sub(line.start_ms)) {
        return vec![line];
    }
    let script = Script {
        timed: line.signs.len() == chars.len(),
        spaced: line.text.trim().contains(char::is_whitespace),
    };
    let signs = if script.timed {
        line.signs
    } else {
        evenly_timed(&chars, line.start_ms, line.end_ms)
    };
    let mut parts = Vec::new();
    split(&signs, script, &mut parts);
    parts
        .into_iter()
        .filter_map(|part| {
            let (first, last) = (part.first()?, part.last()?);
            Some(HeardLine {
                start_ms: first.start_ms,
                end_ms: last.end_ms.max(first.start_ms),
                text: part.iter().map(|sign| sign.sign).collect(),
                confidence: line.confidence,
                signs: part.to_vec(),
            })
        })
        .collect()
}

fn fits(signs: usize, length_ms: u64) -> bool {
    length_ms <= SAI_CUT_LINE_MS && signs <= SAI_CUT_LINE_SIGNS
}

fn evenly_timed(chars: &[char], start_ms: u64, end_ms: u64) -> Vec<SignTime> {
    let length = end_ms.saturating_sub(start_ms);
    let at = |index: usize| {
        start_ms.saturating_add(length.saturating_mul(index as u64) / chars.len().max(1) as u64)
    };
    chars
        .iter()
        .enumerate()
        .map(|(index, &sign)| SignTime {
            sign,
            start_ms: at(index),
            end_ms: at(index + 1),
        })
        .collect()
}

fn split<'a>(signs: &'a [SignTime], script: Script, parts: &mut Vec<&'a [SignTime]>) {
    let signs = without_outer_spaces(signs);
    let (Some(first), Some(last)) = (signs.first(), signs.last()) else {
        return;
    };
    if fits(signs.len(), last.end_ms.saturating_sub(first.start_ms)) {
        parts.push(signs);
        return;
    }
    match cut_place(signs, script) {
        Some(place) => {
            let (left, right) = signs.split_at(place);
            split(left, script, parts);
            split(right, script, parts);
        }
        None => parts.push(signs),
    }
}

fn without_outer_spaces(signs: &[SignTime]) -> &[SignTime] {
    let is_text = |sign: &SignTime| !sign.sign.is_whitespace();
    match (
        signs.iter().position(is_text),
        signs.iter().rposition(is_text),
    ) {
        (Some(from), Some(to)) => &signs[from..=to],
        _ => &[],
    }
}

/// Where the second part begins. `signs` starts and ends with text.
fn cut_place(signs: &[SignTime], script: Script) -> Option<usize> {
    let off_the_middle = |place: &usize| place.abs_diff(signs.len() / 2);
    let mark = (1..signs.len())
        .filter(|&place| {
            let (before, after) = (signs[place - 1].sign, signs[place].sign);
            !WIDE_MARKS.contains(after)
                && (WIDE_MARKS.contains(before)
                    || SPACED_MARKS.contains(before) && after.is_whitespace())
        })
        .min_by_key(off_the_middle);
    if mark.is_some() {
        return mark;
    }
    let pause = |place: usize| {
        if script.timed {
            pause_ms(signs, place)
        } else {
            0
        }
    };
    (SAI_CUT_SIDE_MIN_SIGNS..=signs.len().saturating_sub(SAI_CUT_SIDE_MIN_SIGNS))
        .filter(|&place| {
            let after = signs[place].sign;
            after.is_whitespace() || !script.spaced || has_no_words(after)
        })
        .max_by_key(|place| (pause(*place), usize::MAX - off_the_middle(place)))
}

/// Kana and Chinese signs: a space between them is a pause, not the end of a word.
fn has_no_words(sign: char) -> bool {
    matches!(sign, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

/// The silence between the last sign before `place` and the next one that is
/// no space.
fn pause_ms(signs: &[SignTime], place: usize) -> u64 {
    let next = signs[place..]
        .iter()
        .find(|sign| !sign.sign.is_whitespace());
    next.map_or(0, |next| {
        next.start_ms.saturating_sub(signs[place - 1].end_ms)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start_ms: u64, end_ms: u64, text: &str) -> HeardLine {
        HeardLine {
            start_ms,
            end_ms,
            text: text.into(),
            confidence: 0.0,
            signs: vec![],
        }
    }

    fn texts(lines: &[HeardLine]) -> Vec<&str> {
        lines.iter().map(|line| line.text.as_str()).collect()
    }

    /// One sign every 100 ms, with a silence of 8 s before the sign at `pause`.
    fn timed(text: &str, pause: usize) -> HeardLine {
        let signs: Vec<SignTime> = text
            .chars()
            .enumerate()
            .map(|(index, sign)| {
                let start_ms = index as u64 * 100 + if index >= pause { 8_000 } else { 0 };
                SignTime {
                    sign,
                    start_ms,
                    end_ms: start_ms + 100,
                }
            })
            .collect();
        HeardLine {
            signs: signs.clone(),
            ..line(0, signs.last().unwrap().end_ms, text)
        }
    }

    #[test]
    fn sai_r10_a_long_line_is_cut_at_a_sentence_end() {
        let lines = prepare(vec![line(0, 8_000, "こんにちは。元気ですか")], &[]);
        assert_eq!(texts(&lines), ["こんにちは。", "元気ですか"]);
    }

    #[test]
    fn sai_r10_a_line_ends_before_the_next_one() {
        let lines = prepare(vec![line(0, 5000, "Hello"), line(1000, 2000, "World")], &[]);
        assert_eq!(lines[0].end_ms, 1000);
    }

    #[test]
    fn sai_r10_a_line_ends_with_its_voice_and_after_the_time_to_read_it() {
        let voices = [Piece::between(0, 900), Piece::between(20_000, 24_000)];
        let lines = prepare(
            vec![line(0, 6_000, "ねえ"), line(20_000, 50_000, "はい")],
            &voices,
        );
        assert_eq!(lines[0].end_ms, 900);
        assert_eq!(lines[1].end_ms, 22_000);
    }

    #[test]
    fn sai_r10_a_line_without_a_mark_is_cut_at_the_longest_pause() {
        let lines = prepare(vec![timed("きのうそこへいったんだ", 5)], &[]);
        assert_eq!(texts(&lines), ["きのうそこ", "へいったんだ"]);
        assert_eq!((lines[0].end_ms, lines[1].start_ms), (500, 8_500));
    }

    #[test]
    fn sai_r10_a_line_is_never_cut_inside_a_word() {
        let sentence = "we looked everywhere for the keys but nobody had seen them since yesterday";
        let lines = prepare(vec![line(0, 6_000, sentence)], &[]);
        assert!(lines.len() > 1);
        assert_eq!(texts(&lines).join(" "), sentence);

        // The pause inside of `yesterday` is no place, the one at a space is.
        let inside = prepare(vec![timed("come back yesterday", 14)], &[]);
        assert!(texts(&inside).iter().all(|text| *text != "yest"));
        let at_space = prepare(vec![timed("please come back now", 12)], &[]);
        assert_eq!(texts(&at_space), ["please come", "back now"]);

        let number = prepare(vec![line(0, 9_000, "it costs 3.5 dollars. take it")], &[]);
        assert_eq!(texts(&number), ["it costs 3.5 dollars.", "take it"]);

        let word = "a".repeat(20);
        assert_eq!(texts(&prepare(vec![line(0, 4_000, &word)], &[])), [word]);
    }

    #[test]
    fn a_short_word_that_stands_long_is_not_cut() {
        assert_eq!(
            texts(&prepare(vec![line(0, 20_000, "ねえねえ")], &[])),
            ["ねえねえ"]
        );
    }
}
