/// Extract a normalized JAV identifier from a folder or video filename.
/// Folder names take precedence; within each candidate, the longest token wins.
pub fn extract_code(folder_name: &str, video_names: &[String]) -> Option<String> {
    extract_from(folder_name).or_else(|| {
        video_names
            .iter()
            .filter_map(|name| extract_from(name))
            .max_by_key(String::len)
    })
}

fn extract_from(input: &str) -> Option<String> {
    let upper = input.to_ascii_uppercase();
    let chars = upper.char_indices().collect::<Vec<_>>();
    let mut candidates = Vec::new();
    for (offset, _) in chars.iter().enumerate() {
        let start = chars[offset].0;
        if offset > 0 && chars[offset - 1].1.is_ascii_alphanumeric() {
            continue;
        }
        let tail = &upper[start..];
        let mut end = start;
        for (rel, ch) in tail.char_indices() {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                end = start + rel + ch.len_utf8();
            } else {
                break;
            }
        }
        let token = &upper[start..end];
        for raw in token.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
            if raw.is_empty() {
                continue;
            }
            let mut core = raw.to_owned();
            for suffix in ["-PART1", "-PART2", "-CD1", "-CD2", "-UC", "-CH", "-C"] {
                core = core.trim_end_matches(suffix).to_owned();
            }
            if core.ends_with("CH")
                && core
                    .as_bytes()
                    .get(core.len().saturating_sub(3))
                    .is_some_and(u8::is_ascii_digit)
            {
                core.truncate(core.len() - 2);
            }
            let compact = core
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>();
            let jav = raw.contains('-') || raw.contains('_');
            let terminal = core.rsplit(['-', '_']).next().unwrap_or_default();
            let has_terminal_number =
                terminal.len() >= 3 && terminal.chars().all(|c| c.is_ascii_digit());
            if (((5..=16).contains(&compact.len())
                && compact.chars().any(|c| c.is_ascii_alphabetic())
                && compact.chars().any(|c| c.is_ascii_digit()))
                || (compact.len() == 9 && compact.chars().all(|c| c.is_ascii_digit())))
                && has_terminal_number
                && jav
            {
                candidates.push(core);
            }
        }
    }
    candidates.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for found in candidates {
        let mut value = found.to_ascii_uppercase().replace(['_', ' '], "-");
        value = value
            .split('-')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        for suffix in ["-PART1", "-PART2", "-CD1", "-CD2", "-UC", "-CH", "-C"] {
            value = value.trim_end_matches(suffix).to_owned();
        }
        if value.len() >= 4 && !is_noise(&value) {
            return Some(value);
        }
    }
    None
}

fn is_noise(value: &str) -> bool {
    [
        "4K", "8K", "1080P", "720P", "H264", "H265", "HEVC", "X264", "X265",
    ]
    .contains(&value)
}
