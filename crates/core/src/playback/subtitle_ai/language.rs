//! SAI-R5: voting across rounds to find the spoken language of a film.

use super::{LanguageCode, StoredRun};
use crate::limits::{
    SAI_LANGUAGE_HINT_VOTE, SAI_LANGUAGE_LINES_PER_MINUTE, SAI_LANGUAGE_MS_PER_VOTE,
    SAI_LANGUAGE_SURE_SUM,
};

/// The votes a run begins with. A film name hint adds `SAI_LANGUAGE_HINT_VOTE`,
/// and a run that goes on adds one vote per ten finished minutes for its last
/// language (at most `SAI_LANGUAGE_SURE_SUM`). Both add up.
// reuse-ignore: adds up the votes a run begins with; SAI_LANGUAGE_HINT_VOTE is one of its weights
pub(super) fn first_votes(stored: &StoredRun) -> Vec<(LanguageCode, f32)> {
    let mut votes = Vec::new();
    if let Some(hinted) = hint(&stored.video_name) {
        add_votes(&mut votes, &[(hinted, SAI_LANGUAGE_HINT_VOTE)]);
    }
    let done_ms: u64 = stored.done_pieces.iter().map(|piece| piece.length_ms).sum();
    if let Some(source) = &stored.source {
        let weight = (done_ms as f32 / SAI_LANGUAGE_MS_PER_VOTE).min(SAI_LANGUAGE_SURE_SUM);
        add_votes(&mut votes, &[(source.clone(), weight)]);
    }
    votes
}

/// Hints at the spoken language from the film name: kana means Japanese, Hangul
/// means Korean (checked before film numbers), and a film number means Japanese.
pub fn hint(video_name: &str) -> Option<LanguageCode> {
    if video_name.chars().any(is_kana) {
        return LanguageCode::parse("ja").ok();
    }
    if video_name.chars().any(is_hangul) {
        return LanguageCode::parse("ko").ok();
    }
    if !crate::library::code::scan_codes(video_name).is_empty() {
        return LanguageCode::parse("ja").ok();
    }
    None
}

fn is_kana(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{309F}'
            | '\u{30A0}'..='\u{30FF}'
            | '\u{31F0}'..='\u{31FF}'
            | '\u{FF66}'..='\u{FF9F}'
    )
}

fn is_hangul(ch: char) -> bool {
    matches!(
        ch,
        '\u{1100}'..='\u{11FF}'
            | '\u{3130}'..='\u{318F}'
            | '\u{A960}'..='\u{A97F}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{D7B0}'..='\u{D7FF}'
    )
}

/// Votes from one round: each place counts `p * p` times
/// `min(1, lines_per_minute / SAI_LANGUAGE_LINES_PER_MINUTE)`. A round without
/// kept lines has no vote.
// reuse-ignore: uses SAI_LANGUAGE_LINES_PER_MINUTE to weight per-place votes by line rate
pub fn votes_of(
    found: &[(LanguageCode, f32)],
    kept_lines: usize,
    piece_ms: u64,
) -> Vec<(LanguageCode, f32)> {
    if kept_lines == 0 || piece_ms == 0 {
        return Vec::new();
    }
    let lines_per_minute = kept_lines as f32 / (piece_ms as f32 / 60_000.0);
    let factor = (lines_per_minute / SAI_LANGUAGE_LINES_PER_MINUTE).min(1.0);
    weighted_votes(found, factor)
}

/// Squared votes without the line-rate factor, used to pick the language for a
/// round before its lines are known.
// reuse-ignore: pure helper returning squared per-place votes; old record_votes was removed
pub(super) fn squared_votes(found: &[(LanguageCode, f32)]) -> Vec<(LanguageCode, f32)> {
    weighted_votes(found, 1.0)
}

fn weighted_votes(found: &[(LanguageCode, f32)], factor: f32) -> Vec<(LanguageCode, f32)> {
    let mut votes = Vec::new();
    for (lang, prob) in found {
        if !prob.is_finite() || *prob <= 0.0 {
            continue;
        }
        add_votes(&mut votes, &[(lang.clone(), prob * prob * factor)]);
    }
    votes
}

/// Adds `more` votes into `total`, keeping one entry per language.
pub fn add_votes(total: &mut Vec<(LanguageCode, f32)>, more: &[(LanguageCode, f32)]) {
    for (lang, weight) in more {
        if !weight.is_finite() || *weight <= 0.0 {
            continue;
        }
        if let Some((_, sum)) = total.iter_mut().find(|(code, _)| code == lang) {
            *sum += *weight;
        } else {
            total.push((lang.clone(), *weight));
        }
    }
}

/// The language with the highest sum of votes.
pub fn leader(votes: &[(LanguageCode, f32)]) -> Option<LanguageCode> {
    votes
        .iter()
        .max_by(|(a_code, a_sum), (b_code, b_sum)| {
            a_sum
                .total_cmp(b_sum)
                .then_with(|| b_code.as_str().cmp(a_code.as_str()))
        })
        .map(|(code, _)| code.clone())
}

/// The leader when it reaches `SAI_LANGUAGE_SURE_SUM` and has at least twice
/// the sum of every other language.
// reuse-ignore: Checks whether language votes meet the sure threshold; SAI_LANGUAGE_SURE_SUM is the threshold constant.
pub fn sure(votes: &[(LanguageCode, f32)]) -> Option<LanguageCode> {
    let top = leader(votes)?;
    let top_sum = votes
        .iter()
        .find(|(code, _)| *code == top)
        .map(|(_, sum)| *sum)?;
    if top_sum < SAI_LANGUAGE_SURE_SUM {
        return None;
    }
    let clearly_ahead = votes
        .iter()
        .filter(|(code, _)| *code != top)
        .all(|(_, sum)| top_sum >= sum * 2.0);
    clearly_ahead.then_some(top)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lang(code: &str) -> LanguageCode {
        LanguageCode::parse(code).unwrap()
    }

    #[test]
    fn sai_r5_unsure_places_and_places_without_words_hardly_count() {
        // Music places with low p: each counts p * p, scaled by min(1, lines/min / 5).
        let music = vec![
            (lang("ko"), 0.39),
            (lang("es"), 0.34),
            (lang("pl"), 0.30),
            (lang("ko"), 0.28),
        ];
        // 10 lines in 60 s -> lines/min = 10 -> factor = 1.0.
        let full = votes_of(&music, 10, 60_000);
        let ko = full.iter().find(|(c, _)| c.as_str() == "ko").unwrap().1;
        let es = full.iter().find(|(c, _)| c.as_str() == "es").unwrap().1;
        let pl = full.iter().find(|(c, _)| c.as_str() == "pl").unwrap().1;
        assert!((ko - (0.39 * 0.39 + 0.28 * 0.28)).abs() < 1e-5);
        assert!((es - 0.34 * 0.34).abs() < 1e-5);
        assert!((pl - 0.30 * 0.30).abs() < 1e-5);

        // 5 lines in 120 s -> 2.5 lines/min -> factor = 0.5.
        let sparse = votes_of(&[(lang("en"), 0.8)], 5, 120_000);
        assert_eq!(sparse.len(), 1);
        assert!((sparse[0].1 - 0.8 * 0.8 * 0.5).abs() < 1e-5);

        // Zero lines or zero length -> no vote.
        assert!(votes_of(&[(lang("en"), 0.8)], 0, 600_000).is_empty());
        assert!(votes_of(&[(lang("en"), 0.8)], 10, 0).is_empty());
    }

    #[test]
    fn sai_r5_the_name_of_a_film_hints_at_its_language() {
        assert_eq!(
            hint("FC2-PPV-1234567.mp4")
                .as_ref()
                .map(LanguageCode::as_str),
            Some("ja")
        );
        assert_eq!(
            hint("ABC-123.mp4").as_ref().map(LanguageCode::as_str),
            Some("ja")
        );
        assert_eq!(
            hint("映画のタイトル.mp4")
                .as_ref()
                .map(LanguageCode::as_str),
            Some("ja")
        );
        assert_eq!(
            hint("テスト.mp4").as_ref().map(LanguageCode::as_str),
            Some("ja")
        );
        assert_eq!(
            hint("한국어 영화.mp4").as_ref().map(LanguageCode::as_str),
            Some("ko")
        );
        // Kana and Hangul win over film numbers.
        assert_eq!(
            hint("ABC-123 한국어.mp4")
                .as_ref()
                .map(LanguageCode::as_str),
            Some("ko")
        );
        assert_eq!(hint("Movie.2019.1080p.mkv"), None);
        for name in [
            "The.Show.S01E02.1080p.WEB-DL.x264-GRP.mkv",
            "Show.Name.2024.2160p.BluRay.HEVC.DTS-HD.MA.7.1.mkv",
            "IMG_20260101_120000.mp4",
            "VID-20260101-WA0003.mp4",
        ] {
            assert_eq!(hint(name), None, "{name}");
        }
    }
}
