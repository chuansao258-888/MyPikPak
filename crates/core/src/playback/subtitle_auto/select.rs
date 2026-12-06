use unicode_normalization::UnicodeNormalization;

use super::candidates::{SubtitleCandidate, SubtitleCandidateKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtitleChoice {
    pub candidate: SubtitleCandidate,
    pub rank: u8,
}

/// VWR-B19 step-2 order. `remembered_key`/`switched_key` are candidate keys
/// (embedded track id or cloud entry id); a remembered server choice is
/// matched by the caller once the server list arrives.
pub fn choose_subtitle(
    candidates: &[SubtitleCandidate],
    video_name: &str,
    remembered_key: Option<&str>,
    switched_key: Option<&str>,
) -> Option<SubtitleChoice> {
    let chosen = candidates.iter().min_by_key(|candidate| {
        selection_rank(candidate, video_name, remembered_key, switched_key)
    })?;
    Some(SubtitleChoice {
        candidate: chosen.clone(),
        rank: selection_rank(chosen, video_name, remembered_key, switched_key),
    })
}

pub fn selection_rank(
    candidate: &SubtitleCandidate,
    video_name: &str,
    remembered_key: Option<&str>,
    switched_key: Option<&str>,
) -> u8 {
    if remembered_key == Some(candidate.key.as_str()) {
        return 0;
    }
    if switched_key == Some(candidate.key.as_str()) {
        return 1;
    }
    let rank = base_rank(candidate, video_name);
    if matches!(rank, 4 | 5) {
        // Both sources are in step 5. Forced status sorts before source order.
        8 + u8::from(candidate.forced) * 2 + (rank - 4)
    } else {
        rank * 2 + u8::from(candidate.forced)
    }
}

pub(super) fn strictly_earlier_step(new: u8, current: u8) -> bool {
    let step = |rank| match rank {
        0..=3 => rank,
        8..=11 => 8,
        _ => rank & !1,
    };
    step(new) < step(current)
}

/// Steps 3–7 of the official order; forced subtitles rank last inside a step.
fn base_rank(candidate: &SubtitleCandidate, video_name: &str) -> u8 {
    let locale_embedded = candidate.kind == SubtitleCandidateKind::Embedded
        && (title_has_locale(&candidate.label) || lang_is_chinese(candidate.language.as_deref()));
    let exact_cloud =
        candidate.kind == SubtitleCandidateKind::Cloud && stems_equal(&candidate.label, video_name);
    let tagged = has_locale_tag(&candidate.label) && contains_stem(&candidate.label, video_name);
    if locale_embedded || exact_cloud {
        2
    } else if candidate.kind == SubtitleCandidateKind::Embedded {
        3
    } else if candidate.kind == SubtitleCandidateKind::Server && tagged {
        4
    } else if candidate.kind == SubtitleCandidateKind::Cloud && tagged {
        5
    } else if candidate.kind == SubtitleCandidateKind::Cloud {
        6
    } else {
        7
    }
}

fn title_has_locale(title: &str) -> bool {
    let lower = title.to_lowercase();
    ["中文", "简体", "简中", "简体中文", "chinese", "chs", "chi"]
        .iter()
        .any(|needle| lower.contains(needle))
}

fn lang_is_chinese(language: Option<&str>) -> bool {
    language.is_some_and(|lang| {
        matches!(
            lang.trim().to_ascii_lowercase().as_str(),
            "zh" | "chi" | "zho"
        )
    })
}

fn has_locale_tag(name: &str) -> bool {
    const TAGS: [&str; 11] = [
        "中",
        "简体",
        "简中",
        "简体中文",
        "chs",
        "sc",
        "zn",
        "chi",
        "zh",
        "zh-cn",
        "zh-hans",
    ];
    name.to_lowercase()
        .split('.')
        .any(|part| TAGS.contains(&part))
}

fn contains_stem(name: &str, video_name: &str) -> bool {
    let video_stem = stem(video_name).unwrap_or(video_name);
    !video_stem.is_empty() && normalise(name).contains(&normalise(video_stem))
}

/// Exact-stem comparison: case-insensitive after NFKC (SUB-R5).
pub fn stems_equal(a: &str, b: &str) -> bool {
    stem(a).is_some_and(|left| !left.is_empty() && folded_equal(left, stem(b).unwrap_or(b)))
}

pub(super) fn folded_equal(left: &str, right: &str) -> bool {
    if left.is_ascii() && right.is_ascii() {
        return left.eq_ignore_ascii_case(right);
    }
    normalise(left) == normalise(right)
}

pub(super) fn normalise(text: &str) -> String {
    text.nfkc().flat_map(char::to_lowercase).collect()
}

fn stem(name: &str) -> Option<&str> {
    name.rsplit_once('.').map(|(stem, _)| stem)
}

#[cfg(test)]
#[path = "select/tests.rs"]
mod tests;
