//! SCRX-S3 pure matching rules shared by the web subtitle sources. Kept apart
//! from IO so the strictness (never a fuzzy mis-match) is unit-testable.

/// One web-search hit reduced to the fields the strict picker needs.
pub struct Candidate<'a> {
    pub name: &'a str,
    pub duration_ms: Option<u64>,
    pub lang: &'a str,
    pub score: Option<f64>,
}

/// Upper-case and drop every separator so `SSIS-001`, `ssis_001` and
/// `SSIS 001` compare equal.
pub fn normalize_code(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// The normalized name must contain the normalized code and the code must not
/// be a prefix of a longer code (`SSIS0011` is a different title than
/// `SSIS001`). A short alphabetic suffix such as `CHS`/`T` is allowed on the
/// right; the left must be a boundary (`MSSIS001` is a different title).
pub fn name_contains_code(name: &str, code: &str) -> bool {
    // SCRX-CR-4: remember which normalized chars started a token in the
    // original name, so `hhd800.com@SSIS-001` keeps its boundary.
    let mut boundary = Vec::new();
    let mut sep = true;
    let name: String = name
        .chars()
        .filter_map(|c| {
            let keep = c.is_ascii_alphanumeric();
            if keep {
                boundary.push(sep);
            }
            sep = !keep;
            keep.then(|| c.to_ascii_uppercase())
        })
        .collect();
    let code = normalize_code(code);
    if code.is_empty() || name.len() < code.len() {
        return false;
    }
    let mut from = 0;
    while let Some(pos) = name[from..].find(&code) {
        let start = from + pos;
        let end = start + code.len();
        let next_ok = name[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_digit());
        let prev_ok = boundary[start];
        if next_ok && prev_ok {
            return true;
        }
        from = start + 1;
        if from >= name.len() {
            break;
        }
    }
    false
}

/// Within 3% of the video's own runtime; an unknown runtime accepts the hit
/// (SCRX-S3 "有时长时").
pub fn duration_within(candidate_ms: Option<u64>, video_ms: Option<u64>) -> bool {
    match (candidate_ms, video_ms) {
        (Some(candidate), Some(video)) if video > 0 => {
            let diff = candidate.abs_diff(video);
            diff.saturating_mul(100) <= video.saturating_mul(3)
        }
        _ => true,
    }
}

/// 简体 > 繁体 > other (SCRX-S3).
pub fn lang_rank(lang: &str) -> u8 {
    match lang {
        "zh-Hans" | "简体" => 0,
        "zh-Hant" | "繁体" => 1,
        _ => 2,
    }
}

/// The strict pick: filename contains the code, runtime within 3%, then the
/// language priority and finally the highest score. Earliest index wins ties.
pub fn best(candidates: &[Candidate<'_>], code: &str, video_ms: Option<u64>) -> Option<usize> {
    let mut best: Option<(usize, u8, f64)> = None;
    for (index, candidate) in candidates.iter().enumerate() {
        if !name_contains_code(candidate.name, code)
            || !duration_within(candidate.duration_ms, video_ms)
        {
            continue;
        }
        let rank = lang_rank(candidate.lang);
        let score = candidate.score.unwrap_or(0.0);
        let better = best.is_none_or(|(_, best_rank, best_score)| {
            rank < best_rank || (rank == best_rank && score > best_score)
        });
        if better {
            best = Some((index, rank, score));
        }
    }
    best.map(|(index, _, _)| index)
}

/// SubtitleCat selects by slug: normalized equality, allowing a short postfix
/// (`-zhTW`, ` T`, `chs`) but never a longer code (`SSIS-0011`).
pub fn slug_matches(slug: &str, code: &str) -> bool {
    let slug = normalize_code(slug);
    let code = normalize_code(code);
    if code.is_empty() {
        return false;
    }
    if slug == code {
        return true;
    }
    match slug.strip_prefix(&code) {
        Some(rest) => {
            !rest.is_empty()
                && rest.len() <= 4
                && rest.chars().next().is_some_and(|c| !c.is_ascii_digit())
        }
        None => false,
    }
}

/// SCRX-S3 ①: a server subtitle carries no language; decide from the content.
/// Any kana means Japanese (SCRX-CR-3); Han-only text defaults to Simplified
/// Chinese once the body is clearly CJK.
pub fn detect_language(bytes: &[u8]) -> &'static str {
    let text = String::from_utf8_lossy(bytes);
    let mut total = 0_u32;
    let mut cjk = 0_u32;
    let mut kana = 0_u32;
    for ch in text.chars().filter(|c| !c.is_whitespace()) {
        total += 1;
        match ch as u32 {
            0x3040..=0x30FF => {
                cjk += 1;
                kana += 1;
            }
            0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => cjk += 1,
            _ => {}
        }
    }
    if total == 0 || cjk.saturating_mul(100) < total.saturating_mul(20) {
        "und"
    } else if kana > 0 {
        "ja"
    } else {
        "zh-Hans"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate<'a>(
        name: &'a str,
        duration_ms: Option<u64>,
        lang: &'a str,
        score: Option<f64>,
    ) -> Candidate<'a> {
        Candidate {
            name,
            duration_ms,
            lang,
            score,
        }
    }

    #[test]
    fn subtitle_pick_rejects_left_adjacent_letter() {
        // SCRX-CR-4: the code must start on a non-alphanumeric boundary, so a
        // letter runs straight into it once separators are dropped.
        assert!(!name_contains_code("MSSIS-001.srt", "SSIS-001"));
        assert!(!name_contains_code("x.ABCSSIS-001.srt", "SSIS-001"));
        assert!(!name_contains_code("MSSIS001", "SSIS-001"));
        // The code at the start of the name is a boundary.
        assert!(name_contains_code("SSIS-001.srt", "SSIS-001"));
        // A separated prefix (site tag) is still a boundary.
        assert!(name_contains_code("hhd800.com@SSIS-001-C.ass", "SSIS-001"));
    }

    #[test]
    fn detect_language_kana_is_ja() {
        // SCRX-CR-3: any kana outweighs the Han default.
        assert_eq!(
            detect_language(
                "1\n00:00:01,000 --> 00:00:03,000\nこんにちはこれはテストですとても良い天気ですね\n"
                    .as_bytes()
            ),
            "ja"
        );
        assert_eq!(
            detect_language("1\n00:00:01,000 --> 00:00:02,000\nこれはテストです\n".as_bytes()),
            "ja"
        );
        // Han-only text stays Simplified Chinese.
        assert_eq!(
            detect_language("1\n00:00:01,000 --> 00:00:02,000\n示例字幕第一行\n".as_bytes()),
            "zh-Hans"
        );
    }

    #[test]
    fn subtitle_pick_strict() {
        // The code is matched after separators are dropped, but a longer code
        // that merely contains it (SSIS-0011) is not a match.
        assert!(name_contains_code("SSIS-001.chs.srt", "SSIS-001"));
        assert!(name_contains_code("ssis001.cht.ass", "SSIS-001"));
        assert!(name_contains_code("SSIS-001 T.srt", "SSIS-001"));
        assert!(!name_contains_code("SSIS-0011.srt", "SSIS-001"));
        assert!(!name_contains_code("SS-25-1.ass", "SSIS-001"));
        assert!(!name_contains_code("ssni271.srt", "SSIS-001"));

        // Runtime guard: 4 h against a 2 h video is out of tolerance.
        assert!(duration_within(Some(7_200_000), Some(7_200_000)));
        assert!(duration_within(Some(7_300_000), Some(7_200_000)));
        assert!(!duration_within(Some(14_400_000), Some(7_200_000)));
        assert!(duration_within(None, Some(7_200_000)));

        // Language then score: simplified beats traditional at equal score,
        // and a higher score wins within one language.
        let items = [
            candidate("SSIS-001.ja.srt", Some(7_200_000), "ja", Some(9.0)),
            candidate("SSIS-001-cht.ass", Some(7_200_000), "zh-Hant", Some(5.0)),
            candidate("SSIS-001-chs.srt", Some(7_200_000), "zh-Hans", Some(2.0)),
            candidate("SSIS-0011.srt", Some(7_200_000), "zh-Hans", Some(9.9)),
        ];
        assert_eq!(lang_rank("zh-Hans"), 0);
        assert_eq!(lang_rank("zh-Hant"), 1);
        assert_eq!(lang_rank("und"), 2);
        assert_eq!(best(&items, "SSIS-001", Some(7_200_000)), Some(2));

        let same_lang = [
            candidate("SSIS-001-a.srt", Some(7_000_000), "zh-Hans", Some(1.0)),
            candidate("SSIS-001-b.srt", Some(7_000_000), "zh-Hans", Some(4.0)),
        ];
        assert_eq!(best(&same_lang, "SSIS-001", Some(7_000_000)), Some(1));

        // A runtime mismatch removes the only otherwise-matching hit.
        let too_long = [candidate(
            "SSIS-001.srt",
            Some(14_400_000),
            "zh-Hans",
            Some(9.0),
        )];
        assert_eq!(best(&too_long, "SSIS-001", Some(7_200_000)), None);

        // Slug matching (SubtitleCat).
        assert!(slug_matches("ssis-001-zhTW", "SSIS-001"));
        assert!(slug_matches("SSIS-001 T", "SSIS-001"));
        assert!(slug_matches("SSIS-001", "SSIS-001"));
        assert!(!slug_matches("SSIS-0011", "SSIS-001"));

        // Content detection: a CJK body is a Chinese default, ASCII is unknown.
        assert_eq!(
            detect_language("1\n00:00:01,000 --> 00:00:03,000\n示例字幕第一行\n".as_bytes()),
            "zh-Hans"
        );
        assert_eq!(
            detect_language(b"1\n00:00:01,000 --> 00:00:03,000\nhello there\n"),
            "und"
        );
    }
}
