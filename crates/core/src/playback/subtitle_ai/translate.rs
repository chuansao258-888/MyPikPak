//! SAI-R10 e: makes the blocks, writes the prompt with numbered lines, and
//! checks that the numbers come back one to one. A block that lost them is asked
//! again line by line, a line still in the source script once more alone.

use super::{HeardLine, LanguageCode, ports::TranslateEngine};
use crate::limits::{SAI_BACKGROUND_LINES, SAI_BLOCK_LINES, SAI_FIRST_BLOCK_LINES};
use mypikpak_domain::error::DomainError;
use std::{fmt, iter};

/// One question to the translator.
#[derive(Clone, PartialEq, Eq)]
pub struct TranslateBlock {
    pub target: LanguageCode,
    /// The lines before, so that the block makes sense. They are not translated.
    pub background: Vec<String>,
    pub lines: Vec<String>,
}

impl fmt::Debug for TranslateBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranslateBlock")
            .field("target", &self.target)
            .field("background_len", &self.background.len())
            .field("lines_len", &self.lines.len())
            .finish()
    }
}

/// One finished line. Times are times of the film.
#[derive(Clone, PartialEq, Eq)]
pub struct TranslatedLine {
    pub start_ms: u64,
    pub end_ms: u64,
    pub source: String,
    pub text: String,
}

impl fmt::Debug for TranslatedLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranslatedLine")
            .field("start_ms", &self.start_ms)
            .field("end_ms", &self.end_ms)
            .field("source_len", &self.source.len())
            .field("text_len", &self.text.len())
            .finish()
    }
}

/// The name of a language in the prompt; `None`: nothing is translated into it.
fn target_name(target: &LanguageCode) -> Option<&'static str> {
    Some(match target.as_str() {
        "zh" => "简体中文",
        "zh-Hant" => "繁體中文",
        "yue" => "粵語",
        "en" => "English",
        "ja" => "日本語",
        "ko" => "한국어",
        _ => return None,
    })
}

pub fn can_translate_into(target: &LanguageCode) -> bool {
    target_name(target).is_some()
}

/// The user prompt sent by the desktop adapter, without a system prompt.
pub fn prompt(block: &TranslateBlock) -> String {
    let target = target_name(&block.target).unwrap_or_else(|| block.target.as_str());
    let lines = block
        .lines
        .iter()
        .enumerate()
        .map(|(i, line)| format!("[{}] {}", i + 1, in_one_row(line)))
        .collect::<Vec<_>>()
        .join("\n");
    if block.background.is_empty() {
        format!(
            "将以下文本翻译为{target}，注意只需要输出翻译后的结果，保留每行编号，不要额外解释：\n\n{lines}"
        )
    } else {
        format!(
            "【背景信息】\n{}\n\n请结合背景信息将以下文本翻译为{target}，保留每行编号，只输出翻译结果。\n\n【待翻译文本】\n{lines}",
            block.background.join("\n")
        )
    }
}

fn numbered(line: &str) -> Option<(usize, &str)> {
    let line = line.trim();
    let rest = line.strip_prefix('[')?;
    let (number, text) = rest.split_once(']')?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((number.parse().ok()?, text.trim()))
}

fn parse(answer: &str, count: usize) -> Option<Vec<String>> {
    let mut result = vec![None; count];
    for line in answer.lines() {
        let Some((number, text)) = numbered(line) else {
            continue;
        };
        let slot = result.get_mut(number.checked_sub(1)?)?;
        if slot.is_some() || text.is_empty() {
            return None;
        }
        *slot = Some(text.to_owned());
    }
    result.into_iter().collect()
}

fn clean_single(answer: &str) -> String {
    answer
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let mut text = line;
            while let Some((_, rest)) = numbered(text) {
                text = rest;
            }
            let text = text.trim();
            (!text.is_empty()).then_some(text)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A sign of a script that the target language does not use. `・` and `ー` stand
/// in foreign names of other languages too.
fn source_script(text: &str, target: &LanguageCode) -> bool {
    let language = target.as_str();
    text.chars().any(|c| match c as u32 {
        0x30fb | 0x30fc => false,
        0x3040..=0x30ff | 0x31f0..=0x31ff | 0xff66..=0xff9f => language != "ja",
        0x1100..=0x11ff | 0x3130..=0x318f | 0xa960..=0xa97f | 0xac00..=0xd7ff => language != "ko",
        0x3400..=0x9fff => language == "en",
        _ => false,
    })
}

/// The blocks of a round. The first one of `is_first_round` is short, so that a
/// line shows soon.
pub fn blocks(lines: &[HeardLine], is_first_round: bool) -> Vec<&[HeardLine]> {
    let first = if is_first_round {
        SAI_FIRST_BLOCK_LINES
    } else {
        SAI_BLOCK_LINES
    };
    let (first, later) = lines.split_at(first.min(lines.len()));
    iter::once(first)
        .filter(|block| !block.is_empty())
        .chain(later.chunks(SAI_BLOCK_LINES))
        .collect()
}

/// Translates one block. `before`: the lines of the film before it. A line that
/// the model leaves in the source script is missing in the result.
// reuse-ignore: checks and repairs the answer of the port function with this name
pub async fn translate(
    engine: &dyn TranslateEngine,
    lines: &[HeardLine],
    target: &LanguageCode,
    before: &[TranslatedLine],
) -> Result<Vec<TranslatedLine>, DomainError> {
    let background: Vec<String> = before[before.len().saturating_sub(SAI_BACKGROUND_LINES)..]
        .iter()
        .map(|line| format!("{} → {}", in_one_row(&line.source), in_one_row(&line.text)))
        .collect();
    let question = |lines: Vec<String>| TranslateBlock {
        target: target.clone(),
        background: background.clone(),
        lines,
    };
    let block = question(lines.iter().map(|line| line.text.clone()).collect());
    let answer = engine.translate(&block).await?;
    let mut answers = match parse(&answer, lines.len()) {
        Some(answers) => answers,
        None if lines.len() == 1 => vec![answer],
        None => Vec::new(),
    }
    .into_iter();
    let mut result = Vec::with_capacity(lines.len());
    for line in lines {
        let alone = question(vec![line.text.clone()]);
        let mut text = match answers.next() {
            Some(answer) => clean_single(&answer),
            None => clean_single(&engine.translate(&alone).await?),
        };
        if source_script(&text, target) {
            text = clean_single(&engine.translate(&alone).await?);
        }
        if !text.is_empty() && !source_script(&text, target) {
            result.push(TranslatedLine {
                start_ms: line.start_ms,
                end_ms: line.end_ms,
                source: line.text.clone(),
                text,
            });
        }
    }
    Ok(result)
}

fn in_one_row(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::PinFuture;
    use std::{collections::VecDeque, sync::Mutex};

    struct Fake {
        answers: Mutex<VecDeque<String>>,
        calls: Mutex<Vec<TranslateBlock>>,
    }
    impl Fake {
        fn new(answers: &[&str]) -> Self {
            Self {
                answers: Mutex::new(answers.iter().map(|s| (*s).to_owned()).collect()),
                calls: Mutex::new(Vec::new()),
            }
        }
    }
    impl TranslateEngine for Fake {
        fn translate<'a>(
            &'a self,
            block: &'a TranslateBlock,
        ) -> PinFuture<'a, Result<String, DomainError>> {
            self.calls.lock().unwrap().push(block.clone());
            let answer = self.answers.lock().unwrap().pop_front().unwrap();
            Box::pin(async move { Ok(answer) })
        }
        fn release(&self) -> PinFuture<'_, ()> {
            Box::pin(async {})
        }
    }
    fn line(text: &str) -> HeardLine {
        HeardLine {
            start_ms: 0,
            end_ms: 1000,
            text: text.into(),
            confidence: 0.0,
            signs: vec![],
        }
    }
    #[tokio::test]
    async fn sai_r10_numbers_that_do_not_come_back_are_asked_line_by_line() {
        let engine = Fake::new(&["[1] one\n[1] duplicate", "[1] one", "two"]);
        let result = translate(
            &engine,
            &[line("a"), line("b")],
            &LanguageCode::parse("en").unwrap(),
            &[],
        )
        .await
        .unwrap();
        assert_eq!(
            result.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
            ["one", "two"]
        );
        assert_eq!(
            engine
                .calls
                .lock()
                .unwrap()
                .iter()
                .map(|b| b.lines.len())
                .collect::<Vec<_>>(),
            [2, 1, 1]
        );
    }
    #[tokio::test]
    async fn sai_r10_a_line_left_in_the_source_script_is_asked_once_more_then_left_out() {
        let engine = Fake::new(&["[1] かな", "[1] 한국어"]);
        let result = translate(
            &engine,
            &[line("a")],
            &LanguageCode::parse("zh").unwrap(),
            &[],
        )
        .await
        .unwrap();
        assert!(result.is_empty());
        assert_eq!(engine.calls.lock().unwrap().len(), 2);
    }
    #[test]
    fn sai_r10_the_first_block_has_four_lines() {
        let lines = vec![line("x"); 20];
        let sizes = |is_first_round| -> Vec<usize> {
            blocks(&lines, is_first_round)
                .iter()
                .map(|block| block.len())
                .collect()
        };
        assert_eq!(sizes(true), [4, 12, 4]);
        assert_eq!(sizes(false), [12, 8]);
        assert!(blocks(&[], true).is_empty());
    }

    #[tokio::test]
    async fn sai_r10_a_block_gets_four_lines_of_background() {
        let engine = Fake::new(&["Here it is:\n\n[1] e"]);
        let before: Vec<TranslatedLine> = (0..6)
            .map(|index| TranslatedLine {
                start_ms: index,
                end_ms: index + 1,
                source: format!("s{index}"),
                text: format!("t{index}"),
            })
            .collect();
        let target = LanguageCode::parse("en").unwrap();
        let result = translate(&engine, &[line("x")], &target, &before)
            .await
            .unwrap();
        assert_eq!(result[0].text, "e");
        let calls = engine.calls.lock().unwrap();
        assert_eq!(
            calls.len(),
            1,
            "text around the numbers is no reason to ask"
        );
        assert_eq!(
            calls[0].background,
            ["s2 → t2", "s3 → t3", "s4 → t4", "s5 → t5"]
        );
    }
}
