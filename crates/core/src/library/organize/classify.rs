use std::collections::{BTreeSet, HashMap};

use mypikpak_domain::library::{
    FamilyNumber, OrganizeDecision, OrganizeEntry, OrganizeEntryKind, OrganizeReason,
};

use crate::library::code::{extract_code, is_range_name, scan_codes, video_stem_and_part};
use crate::library::{CodeKind, ExtractedCode};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameNumbers {
    None,
    One(FamilyNumber),
    Several(Vec<FamilyNumber>),
    Range,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameShape {
    Unit(FamilyNumber),
    Loose {
        key: FamilyNumber,
        kind: OrganizeEntryKind,
    },
    Container,
    Ignored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupDecision {
    pub decision: OrganizeDecision,
    pub reason: Option<OrganizeReason>,
    pub shape: Option<OrganizeDecision>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameFit {
    Fit,
    OneSideHasNoTitle,
    Mismatch,
}

fn digits_only(value: &str) -> String {
    value.chars().filter(char::is_ascii_digit).collect()
}

fn trim_number(digits: &str) -> String {
    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

// reuse-ignore: group key projection of ExtractedCode; code.rs decode is the stored-kind reverse
pub fn family_number(code: &ExtractedCode) -> FamilyNumber {
    let value = code.value.to_ascii_uppercase();
    let letters: String = value
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect();
    let all_digits = digits_only(&value);
    let last_digits = value
        .rsplit(|c: char| !c.is_ascii_digit())
        .find(|part| !part.is_empty())
        .unwrap_or("");
    let (family, number) = match code.kind {
        CodeKind::TokyoHot => {
            let prefix = if letters.is_empty() {
                "TOKYO".to_owned()
            } else {
                letters
            };
            (format!("tokyo_hot:{prefix}"), trim_number(&all_digits))
        }
        CodeKind::Censored => (format!("censored:{letters}"), trim_number(last_digits)),
        CodeKind::Fc2 => ("fc2".to_owned(), trim_number(&all_digits)),
        CodeKind::Heyzo => ("heyzo".to_owned(), trim_number(&all_digits)),
        CodeKind::Carib => ("carib".to_owned(), trim_number(&all_digits)),
        // The three sister sites count their works separately.
        CodeKind::H4610 => {
            let page = value.trim_end_matches(|c: char| c.is_ascii_digit());
            (format!("h4610:{page}"), trim_number(last_digits))
        }
        CodeKind::D2Pass(variant) => (format!("d2pass:{variant:?}"), trim_number(&all_digits)),
        CodeKind::Unknown => ("unknown".to_owned(), trim_number(&all_digits)),
    };
    FamilyNumber { family, number }
}

pub fn scan_numbers(name: &str) -> NameNumbers {
    let mut keys: Vec<FamilyNumber> = Vec::new();
    for code in scan_codes(name) {
        let key = family_number(&code);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    if is_range_name(name) {
        return NameNumbers::Range;
    }
    match keys.len() {
        0 => NameNumbers::None,
        1 => keys
            .into_iter()
            .next()
            .map_or(NameNumbers::None, NameNumbers::One),
        _ => NameNumbers::Several(keys),
    }
}

pub fn classify_folder_name(name: &str, is_library_root: bool) -> NameShape {
    if is_library_root {
        return NameShape::Container;
    }
    match scan_numbers(name) {
        NameNumbers::One(key) => NameShape::Unit(key),
        NameNumbers::None | NameNumbers::Several(_) | NameNumbers::Range => NameShape::Container,
    }
}

fn is_subtitle_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".srt", ".ass", ".ssa", ".vtt"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

pub fn file_kind(name: &str, category: &str) -> Option<OrganizeEntryKind> {
    if category.eq_ignore_ascii_case("video") {
        Some(OrganizeEntryKind::Video)
    } else if category.eq_ignore_ascii_case("image") {
        Some(OrganizeEntryKind::Picture)
    } else if is_subtitle_name(name) {
        Some(OrganizeEntryKind::Subtitle)
    } else {
        None
    }
}

pub fn classify_file_name(name: &str, category: &str) -> NameShape {
    let Some(kind) = file_kind(name, category) else {
        return NameShape::Ignored;
    };
    match scan_numbers(name) {
        NameNumbers::One(key) => NameShape::Loose { key, kind },
        NameNumbers::None | NameNumbers::Several(_) | NameNumbers::Range => NameShape::Ignored,
    }
}

pub fn same_work_parts(names: &[String]) -> bool {
    if names.len() <= 1 {
        return true;
    }
    let mut stem: Option<String> = None;
    let mut parts = BTreeSet::new();
    for name in names {
        let (base, Some(part)) = video_stem_and_part(name) else {
            return false;
        };
        let key = base.to_lowercase();
        if let Some(expected) = &stem {
            if expected != &key {
                return false;
            }
        } else {
            stem = Some(key);
        }
        if !parts.insert(part) {
            return false;
        }
    }
    true
}

pub fn own_folder_name(largest_video: &str) -> String {
    let (stem, _) = video_stem_and_part(largest_video);
    let trimmed = stem.trim().trim_end_matches(['.', ' ', '\t']);
    if trimmed.is_empty() {
        largest_video.trim().to_owned()
    } else {
        trimmed.to_owned()
    }
}

// reuse-ignore: decision table for classify; OrganizeReason is the shared result vocabulary
pub fn decide_shape(
    units: usize,
    videos: usize,
    loose_non_videos: usize,
    parts_of_one_work: bool,
    all_together: bool,
) -> GroupDecision {
    let left = |reason| GroupDecision {
        decision: OrganizeDecision::LeftOut,
        reason: Some(reason),
        shape: None,
    };
    if units >= 2 {
        return left(OrganizeReason::SeveralUnits);
    }
    if units == 1 && videos >= 1 {
        if videos > 1 && !parts_of_one_work {
            return left(OrganizeReason::SeveralVideosNotParts);
        }
        return GroupDecision {
            decision: OrganizeDecision::Pair,
            reason: None,
            shape: Some(OrganizeDecision::Pair),
        };
    }
    if units == 0 && videos >= 1 {
        if videos > 1 && !parts_of_one_work {
            return left(OrganizeReason::SeveralVideosNotParts);
        }
        return GroupDecision {
            decision: OrganizeDecision::OwnFolder,
            reason: None,
            shape: Some(OrganizeDecision::OwnFolder),
        };
    }
    if units == 1 && loose_non_videos == 0 {
        if all_together {
            return GroupDecision {
                decision: OrganizeDecision::MoveOnly,
                reason: None,
                shape: Some(OrganizeDecision::MoveOnly),
            };
        }
        return left(OrganizeReason::NotAllTogether);
    }
    left(OrganizeReason::LooseWithoutVideo)
}

pub fn decide_group(
    units: &[OrganizeEntry],
    loose: &[OrganizeEntry],
    all_together: bool,
) -> GroupDecision {
    let videos: Vec<&OrganizeEntry> = loose
        .iter()
        .filter(|entry| entry.kind == OrganizeEntryKind::Video)
        .collect();
    let others = loose.len().saturating_sub(videos.len());
    let video_names: Vec<String> = videos.iter().map(|entry| entry.name.clone()).collect();
    decide_shape(
        units.len(),
        videos.len(),
        others,
        same_work_parts(&video_names),
        all_together,
    )
}

fn strip_extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot)
            if dot > 0
                && name[dot + 1..].chars().all(|c| c.is_ascii_alphanumeric())
                && name[dot + 1..].len() <= 5 =>
        {
            &name[..dot]
        }
        _ => name,
    }
}

const STUDIO_WORDS: &[&str] = &[
    "TOKYO",
    "TOKYOHOT",
    "HOT",
    "PPV",
    "FC2",
    "HEYZO",
    "CARIB",
    "CARIBBEAN",
    "CARIBBEANCOM",
    "PACOPACOMAMA",
    "PACO",
    "ONEPONDO",
    "PONDO",
    "TENMUSUME",
    "MUSUME",
    "D2PASS",
    "UNCENSORED",
    "JAV",
    "JAVDB",
    "JAVBUS",
    "JAVLIBRARY",
    "HD",
    "FHD",
    "UHD",
    "X264",
    "X265",
    "H264",
    "H265",
    "HEVC",
    "AVC",
    "AAC",
    "MP4",
    "MKV",
    "WMV",
    "AVI",
    "WEB",
    "DL",
];

/// Letters and words of a name that can identify the work: codes, numbers,
/// studio words, release marks and punctuation are left out (LIB-B42).
// reuse-ignore: display letters for LIB-B42 name fit; code.rs owns identifier extraction
pub fn title_text(name: &str, is_video: bool) -> String {
    let stem = if is_video {
        strip_extension(name)
    } else {
        name
    };
    let mut out = String::new();
    let mut ascii_token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        if token.is_empty() {
            return;
        }
        let upper = token.to_ascii_uppercase();
        let trimmed = upper.trim_matches(|c| c == '-' || c == '_');
        let has_digit = trimmed.chars().any(|c| c.is_ascii_digit());
        let is_code = has_digit && extract_code(trimmed, &[]).is_some();
        let letters: String = upper.chars().filter(char::is_ascii_alphabetic).collect();
        let is_studio = STUDIO_WORDS.contains(&letters.as_str())
            || (letters.starts_with("TOKYO") && letters.contains("HOT"));
        if !is_code && !is_studio && !has_digit {
            for ch in token.chars() {
                if ch.is_ascii_alphabetic() {
                    out.extend(ch.to_lowercase());
                }
            }
        }
        token.clear();
    };
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            ascii_token.push(ch);
        } else {
            flush(&mut ascii_token, &mut out);
            if ch.is_alphabetic() {
                out.extend(ch.to_lowercase());
            }
        }
    }
    flush(&mut ascii_token, &mut out);
    out
}

fn bigrams(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < 2 {
        return chars.into_iter().map(|c| c.to_string()).collect();
    }
    chars
        .windows(2)
        .map(|pair| pair.iter().copied().collect::<String>())
        .collect()
}

fn pair_similarity(first: &str, second: &str) -> f32 {
    if first.is_empty() || second.is_empty() {
        return 0.0;
    }
    let left = bigrams(first);
    let right = bigrams(second);
    let total = left.len() + right.len();
    let mut counts: HashMap<String, (u32, u32)> = HashMap::new();
    for pair in left {
        counts.entry(pair).or_default().0 += 1;
    }
    for pair in right {
        counts.entry(pair).or_default().1 += 1;
    }
    let shared: u32 = counts.values().map(|(a, b)| (*a).min(*b)).sum();
    (2.0 * shared as f32) / total as f32
}

pub fn title_similarity(unit_name: &str, video_name: &str) -> f32 {
    pair_similarity(&title_text(unit_name, false), &title_text(video_name, true))
}

pub fn compare_pair_names(unit_name: &str, video_name: &str) -> NameFit {
    let unit_title = title_text(unit_name, false);
    let video_title = title_text(video_name, true);
    if unit_title.is_empty() || video_title.is_empty() {
        return NameFit::OneSideHasNoTitle;
    }
    if pair_similarity(&unit_title, &video_title) >= crate::limits::LIBRARY_ORGANIZE_NAME_FIT_SCORE
    {
        NameFit::Fit
    } else {
        NameFit::Mismatch
    }
}

pub fn pair_ticked(fit: NameFit) -> bool {
    !matches!(fit, NameFit::Mismatch)
}

/// LIB-B42: another group whose name fits the loose side clearly better than the
/// shared number's unit does.
pub fn better_match(
    unit_name: &str,
    video_name: &str,
    candidates: &[(FamilyNumber, String, bool)],
) -> Option<FamilyNumber> {
    let unit_title = title_text(unit_name, false);
    let video_title = title_text(video_name, true);
    if unit_title.is_empty() || video_title.is_empty() {
        return None;
    }
    let current = pair_similarity(&unit_title, &video_title);
    let threshold = crate::limits::LIBRARY_ORGANIZE_NAME_FIT_SCORE;
    let margin = crate::limits::LIBRARY_ORGANIZE_NAME_BETTER_MARGIN;
    let mut best: Option<(f32, FamilyNumber)> = None;
    for (key, name, is_video) in candidates {
        let candidate_title = title_text(name, *is_video);
        if candidate_title.is_empty() {
            continue;
        }
        let score = pair_similarity(&video_title, &candidate_title);
        if score >= threshold
            && score > current + margin
            && best.as_ref().is_none_or(|(existing, _)| score > *existing)
        {
            best = Some((score, key.clone()));
        }
    }
    best.map(|(_, key)| key)
}
