use mypikpak_domain::search::TextRange;

/// Unicode case fold used for both indexed names and keywords (M7-D01).
pub fn fold_name(value: &str) -> String {
    value.chars().flat_map(char::to_lowercase).collect()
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

/// Character offsets of `folded_keyword` inside the display name, in UTF-16
/// code units for the web UI. A fold that changed the character count returns
/// no ranges instead of a misaligned highlight (M7-D01).
pub(super) fn matched_ranges(
    display: &str,
    folded_display: &str,
    folded_keyword: &str,
) -> Vec<TextRange> {
    let needle: Vec<char> = folded_keyword.chars().collect();
    if needle.is_empty() {
        return Vec::new();
    }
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
    ranges
}
