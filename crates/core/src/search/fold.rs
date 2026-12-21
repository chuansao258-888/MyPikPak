use mypikpak_domain::search::TextRange;

use crate::library::normalize_bare_code;

/// Unicode case fold used for both indexed names and keywords (M7-D01).
pub fn fold_name(value: &str) -> String {
    value.chars().flat_map(char::to_lowercase).collect()
}

/// Folded file-search keyword variants for code separators (SC-C1). The typed
/// keyword is always first; a code keyword also yields its separator and padded
/// forms, de-duplicated and at most five.
// reuse-ignore: calls normalize_bare_code and expands its result into search spellings; not a second normaliser
pub fn keyword_variants(folded: &str) -> Vec<String> {
    let mut variants = vec![folded.to_owned()];
    let trimmed = folded.trim();
    if !trimmed.chars().last().is_some_and(|ch| ch.is_ascii_digit()) {
        return variants;
    }
    let mut removed = false;
    let stripped: String = trimmed
        .chars()
        .filter(|ch| {
            if !removed && matches!(ch, '-' | '_') {
                removed = true;
                false
            } else {
                true
            }
        })
        .collect();
    let Some(code) = normalize_bare_code(&stripped) else {
        return variants;
    };
    let Some((label, number)) = code.split_once('-') else {
        return variants;
    };
    let label = label.to_ascii_lowercase();
    let mut candidates = vec![
        format!("{label}{number}"),
        format!("{label}-{number}"),
        format!("{label}_{number}"),
    ];
    if number.len() == 3 {
        candidates.push(format!("{label}00{number}"));
    }
    for candidate in candidates {
        if !variants.contains(&candidate) {
            variants.push(candidate);
        }
    }
    variants
}

/// Strict `LIKE ... ESCAPE '\'` escaping of an already-folded pattern.
pub fn escape_like_pattern(folded: &str) -> String {
    let mut out = String::with_capacity(folded.len());
    for ch in folded.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '%' => out.push_str("\\%"),
            '_' => out.push_str("\\_"),
            other => out.push(other),
        }
    }
    out
}

/// Character offsets of every `folded_keywords` variant inside the display name,
/// in UTF-16 code units for the web UI. Ranges are ascending and merged where
/// they overlap. A fold that changed the character count returns no ranges
/// instead of a misaligned highlight (M7-D01).
pub(super) fn matched_ranges(
    display: &str,
    folded_display: &str,
    folded_keywords: &[String],
) -> Vec<TextRange> {
    let haystack: Vec<char> = folded_display.chars().collect();
    if haystack.len() != display.chars().count() {
        return Vec::new();
    }
    let mut utf16_starts = Vec::with_capacity(haystack.len() + 1);
    let mut acc = 0u32;
    utf16_starts.push(acc);
    for ch in display.chars() {
        // UTF-16 units: 2 for supplementary-plane characters, 1 otherwise.
        acc += if u32::from(ch) > 0xFFFF { 2 } else { 1 };
        utf16_starts.push(acc);
    }
    let mut ranges = Vec::new();
    for folded_keyword in folded_keywords {
        let needle: Vec<char> = folded_keyword.chars().collect();
        if needle.is_empty() {
            continue;
        }
        let mut index = 0;
        while index + needle.len() <= haystack.len() {
            if haystack[index..index + needle.len()] == needle[..] {
                ranges.push(TextRange {
                    start: utf16_starts[index],
                    end: utf16_starts[index + needle.len()],
                });
                index += needle.len();
            } else {
                index += 1;
            }
        }
    }
    ranges.sort_by_key(|range| (range.start, range.end));
    let mut merged: Vec<TextRange> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => {
                if range.end > last.end {
                    last.end = range.end;
                }
            }
            _ => merged.push(range),
        }
    }
    merged
}
