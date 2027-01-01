//! SAI-R10 c: merge listening passes and discard repeated or invented lines.

use super::{HeardLine, LanguageCode, Piece, TranslatedLine, second_pass};
use crate::limits::{SAI_LOOP_LINES, SAI_LOOP_WORDS};

/// Answers of real talk that consist of the signs of a mere sound.
const SHORT_ANSWERS: &[&str] = &["はい", "いいえ", "いえ", "いい", "おい"];

/// Joins the lines of both passes in film order.
// reuse-ignore: joins two listening passes; the other `merge` functions join jobs and settings
pub fn merge(
    first: impl IntoIterator<Item = HeardLine>,
    second: impl IntoIterator<Item = HeardLine>,
    language: &LanguageCode,
) -> Vec<HeardLine> {
    let mut second = second_pass::confident(second);
    second.retain(|line| useful(line, language));
    let mut lines: Vec<_> = first
        .into_iter()
        .filter(|line| {
            useful(line, language)
                && (second_pass::is_good(line)
                    || !second
                        .iter()
                        .any(|other| other.start_ms < line.end_ms && other.end_ms > line.start_ms))
        })
        .collect();
    lines.extend(second);
    lines.sort_by_key(|line| (line.start_ms, line.end_ms));
    let mut result: Vec<HeardLine> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let mut end = i + 1;
        while end < lines.len() && lines[end].text.trim() == lines[i].text.trim() {
            end += 1;
        }
        if end - i >= SAI_LOOP_LINES {
            result.push(lines[i].clone());
        } else {
            result.extend_from_slice(&lines[i..end]);
        }
        i = end;
    }
    result
}

/// Fits the lines of a round to the lines of the rounds beside it. A line counts
/// for the piece it starts in; one that crosses the edge is heard in both pieces
/// and stays as the earlier round wrote it.
pub fn inside_piece(
    lines: Vec<HeardLine>,
    piece: Piece,
    others: &[TranslatedLine],
) -> Vec<HeardLine> {
    lines
        .into_iter()
        .filter(|line| line.start_ms >= piece.start_ms && line.start_ms < piece.end_ms())
        .filter(|line| {
            !others.iter().any(|other| {
                other.start_ms <= line.end_ms
                    && other.end_ms >= line.start_ms
                    && other.source.trim() == line.text.trim()
            })
        })
        .collect()
}

/// Adds translated lines in film order; no line stands over the next one.
pub fn add_lines(lines: &mut Vec<TranslatedLine>, new: Vec<TranslatedLine>) {
    lines.extend(new);
    lines.sort_by_key(|line| (line.start_ms, line.end_ms));
    for i in 1..lines.len() {
        let next = lines[i].start_ms;
        let line = &mut lines[i - 1];
        if line.start_ms < next {
            line.end_ms = line.end_ms.min(next);
        }
    }
}

fn is_only_a_sound(text: &str) -> bool {
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let says_something = words.iter().any(|word| {
        let word = word.trim_end_matches(['っ', 'ッ', 'ー']);
        !word.is_empty()
            && SHORT_ANSWERS
                .iter()
                .any(|answer| word.replace(answer, "").is_empty())
    });
    !says_something
        && words
            .iter()
            .flat_map(|word| word.chars())
            .all(|c| "あぁいぃうぅえぇおぉんンっッーハふはァアイウエオひへ".contains(c))
}

/// One word again and again, the last time perhaps cut off.
fn is_a_loop(text: &str) -> bool {
    let signs: Vec<char> = text.chars().filter(|c| c.is_alphanumeric()).collect();
    (1..=signs.len() / SAI_LOOP_WORDS).any(|word| {
        signs
            .iter()
            .enumerate()
            .all(|(index, sign)| *sign == signs[index % word])
    })
}

fn useful(line: &HeardLine, language: &LanguageCode) -> bool {
    let text = line.text.trim();
    if is_only_a_sound(text) || is_a_loop(text) {
        return false;
    }
    let normalized = text
        .trim_matches(|c: char| {
            c.is_whitespace() || c.is_ascii_punctuation() || "。！？、".contains(c)
        })
        .to_lowercase();
    let fillers: &[&str] = match language.as_str().split('-').next().unwrap_or("") {
        "ja" => &["ご視聴ありがとうございました", "チャンネル登録", "字幕"],
        "zh" => &["感谢观看", "谢谢观看", "请订阅", "字幕"],
        "en" => &[
            "thanks for watching",
            "thank you for watching",
            "please subscribe",
        ],
        "ko" => &["시청해 주셔서 감사합니다", "구독 부탁드립니다"],
        _ => &[],
    };
    !fillers.iter().any(|filler| normalized == *filler)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn line(text: &str, start_ms: u64) -> HeardLine {
        HeardLine {
            start_ms,
            end_ms: start_ms + 1000,
            text: text.into(),
            confidence: 0.0,
            signs: vec![],
        }
    }
    #[test]
    fn sai_r10_filler_lines_and_loops_are_dropped() {
        let language = LanguageCode::parse("en").unwrap();
        let lines = vec![
            line("Thanks for watching!", 0),
            line("Hello there", 1000),
            line("Hello there", 2000),
            line("Hello there", 3000),
            line("Next", 4000),
        ];
        assert_eq!(
            merge(lines, vec![], &language),
            vec![line("Hello there", 1000), line("Next", 4000)]
        );
    }

    #[test]
    fn sai_r10_an_ordinary_greeting_stays() {
        let language = LanguageCode::parse("ja").unwrap();
        let lines = vec![line("おやすみなさい", 0), line("はい。", 2_000)];
        assert_eq!(merge(lines.clone(), vec![], &language), lines);
    }

    #[test]
    fn sai_r10_sounds_and_a_word_in_a_loop_are_dropped() {
        let language = LanguageCode::parse("ja").unwrap();
        let lines = vec![
            line("あぁ…んっ！", 0),
            line("♪〜", 2_000),
            line(&"だめ".repeat(SAI_LOOP_WORDS), 4_000),
        ];
        assert_eq!(merge(lines, vec![], &language), vec![]);
    }

    #[test]
    fn sai_r5_a_line_at_the_edge_of_a_piece_appears_once() {
        let done = [TranslatedLine {
            start_ms: 58_000,
            end_ms: 61_000,
            source: "そうですね".into(),
            text: "是啊".into(),
        }];
        let heard = vec![
            line("前の部分", 59_000),
            line("そうですね", 60_000),
            line("行きましょう", 61_500),
            line("次の部分", 240_000),
        ];
        let kept = inside_piece(heard, Piece::between(60_000, 240_000), &done);
        assert_eq!(kept, vec![line("行きましょう", 61_500)]);

        let mut lines = done.to_vec();
        add_lines(
            &mut lines,
            vec![TranslatedLine {
                start_ms: 60_500,
                end_ms: 62_000,
                source: "行きましょう".into(),
                text: "走吧".into(),
            }],
        );
        assert_eq!(lines[0].end_ms, 60_500);
    }

    #[test]
    fn second_pass_replaces_only_overlapping_weak_lines() {
        let language = LanguageCode::parse("en").unwrap();
        let mut weak = line("Weak", 0);
        weak.end_ms = 20_000;
        let mut unsure = line("Unsure", 1_000);
        unsure.confidence = -0.8;
        assert_eq!(
            merge(vec![weak.clone()], vec![unsure], &language),
            vec![weak.clone()]
        );
        let replacement = line("Replacement", 1_000);
        assert_eq!(
            merge(vec![weak], vec![replacement.clone()], &language),
            vec![replacement]
        );
    }
}
