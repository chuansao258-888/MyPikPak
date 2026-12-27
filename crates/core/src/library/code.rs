/// Which family a normalized identifier belongs to (SCRX-U1 / R6). The
/// censored branch keeps LIB-B03 normalization; D2Pass and Carib codes keep
/// their original separator so official-site URLs stay valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CodeKind {
    Censored,
    Heyzo,
    Fc2,
    TokyoHot,
    D2Pass(D2PassVariant),
    Carib,
    H4610,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum D2PassVariant {
    OnePondo,
    TenMusume,
    Pacopacomama,
    CaribPr,
    Ambiguous,
}

impl CodeKind {
    /// Stable encoding for `library_works.code_kind` (R6).
    pub fn as_str(self) -> &'static str {
        match self {
            CodeKind::Censored => "censored",
            CodeKind::Heyzo => "heyzo",
            CodeKind::Fc2 => "fc2",
            CodeKind::TokyoHot => "tokyo_hot",
            CodeKind::D2Pass(D2PassVariant::OnePondo) => "d2pass_one_pondo",
            CodeKind::D2Pass(D2PassVariant::TenMusume) => "d2pass_ten_musume",
            CodeKind::D2Pass(D2PassVariant::Pacopacomama) => "d2pass_pacopacomama",
            CodeKind::D2Pass(D2PassVariant::CaribPr) => "d2pass_carib_pr",
            CodeKind::D2Pass(D2PassVariant::Ambiguous) => "d2pass_ambiguous",
            CodeKind::Carib => "carib",
            CodeKind::H4610 => "h4610",
            CodeKind::Unknown => "unknown",
        }
    }

    /// Reverse of `as_str` for the stored `library_works.code_kind` column; a
    /// NULL or unrecognised value means the caller falls back to `classify`.
    pub fn decode(value: &str) -> Option<Self> {
        Some(match value {
            "censored" => CodeKind::Censored,
            "heyzo" => CodeKind::Heyzo,
            "fc2" => CodeKind::Fc2,
            "tokyo_hot" => CodeKind::TokyoHot,
            "d2pass_one_pondo" => CodeKind::D2Pass(D2PassVariant::OnePondo),
            "d2pass_ten_musume" => CodeKind::D2Pass(D2PassVariant::TenMusume),
            "d2pass_pacopacomama" => CodeKind::D2Pass(D2PassVariant::Pacopacomama),
            "d2pass_carib_pr" => CodeKind::D2Pass(D2PassVariant::CaribPr),
            "d2pass_ambiguous" => CodeKind::D2Pass(D2PassVariant::Ambiguous),
            "carib" => CodeKind::Carib,
            "h4610" => CodeKind::H4610,
            "unknown" => CodeKind::Unknown,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractedCode {
    pub value: String,
    pub kind: CodeKind,
}

/// One direct video of a work folder, with its size when the index knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkVideo {
    pub name: String,
    pub size: Option<i64>,
}

/// The separated code carried by a folder name; it wins before video names.
pub fn folder_code(folder_name: &str) -> Option<ExtractedCode> {
    extract_from(folder_name)
}

/// LIB-B69 outcome of the code rule for one work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkCode {
    None,
    One(ExtractedCode),
    Several,
}

/// The number of `work_code` for callers that only want the number.
pub fn extract_work_code(folder_name: &str, videos: &[WorkVideo]) -> Option<ExtractedCode> {
    match work_code(folder_name, videos) {
        WorkCode::One(code) => Some(code),
        WorkCode::None | WorkCode::Several => None,
    }
}

/// LIB-B69: choose a work's code. A code in the folder name wins, as before;
/// otherwise only videos with at least 10 % of the largest video's size (all
/// when sizes are missing) are considered. Exactly one distinct number wins,
/// several yield no number, none falls back to the bare rules as before.
/// One separated number beside a different bare number counts as several.
/// `videos` is supplied largest first (size descending, id ascending).
pub fn work_code(folder_name: &str, videos: &[WorkVideo]) -> WorkCode {
    if let Some(code) = folder_code(folder_name) {
        return WorkCode::One(code);
    }
    let largest = videos
        .iter()
        .filter_map(|video| video.size)
        .filter(|size| *size > 0)
        .max();
    let eligible = videos
        .iter()
        .filter(|video| match (video.size, largest) {
            (None, _) | (_, None) => true,
            (Some(size), Some(max)) => {
                size.saturating_mul(crate::limits::LIBRARY_VIDEO_SHARE_PERCENT) >= max
            }
        })
        .collect::<Vec<_>>();
    let multiple = videos.len() >= 2;
    match distinct_video_codes(&eligible, |name| video_strong_code(name, multiple)) {
        WorkCode::One(code) => {
            let other_bare = eligible
                .iter()
                .filter(|video| video_strong_code(&video.name, multiple).is_none())
                .filter_map(|video| extract_bare(&video.name))
                .any(|bare| bare.value != code.value);
            return if other_bare {
                WorkCode::Several
            } else {
                WorkCode::One(code)
            };
        }
        WorkCode::Several => return WorkCode::Several,
        WorkCode::None => {}
    }
    if let Some(code) = extract_bare(folder_name) {
        return WorkCode::One(code);
    }
    distinct_video_codes(&eligible, extract_bare)
}

fn distinct_video_codes(
    videos: &[&WorkVideo],
    pick: impl Fn(&str) -> Option<ExtractedCode>,
) -> WorkCode {
    let mut found: Option<ExtractedCode> = None;
    for video in videos {
        let Some(code) = pick(&video.name) else {
            continue;
        };
        match found.take() {
            Some(existing) if existing.value != code.value => return WorkCode::Several,
            Some(existing) => found = Some(existing),
            None => found = Some(code),
        }
    }
    match found {
        Some(code) => WorkCode::One(code),
        None => WorkCode::None,
    }
}

// reuse-ignore: LIB-B69 part-suffix code rule; title_text is display-name filtering
fn video_strong_code(name: &str, allow_part: bool) -> Option<ExtractedCode> {
    if let Some(code) = extract_from(name) {
        return Some(code);
    }
    if !allow_part {
        return None;
    }
    let stem = match name.rsplit_once('.') {
        Some((stem, extension))
            if !extension.is_empty() && extension.chars().all(|ch| ch.is_ascii_alphanumeric()) =>
        {
            stem
        }
        _ => name,
    };
    let (prefix, part) = stem.rsplit_once(['-', '_'])?;
    (part.len() == 1 && part.bytes().all(|byte| byte.is_ascii_alphabetic()))
        .then(|| extract_from(prefix))
        .flatten()
}

/// Extract a normalized identifier from a folder or video filename together
/// with its factory family. Video names are supplied largest-first; without
/// sizes every supplied name is considered (LIB-B69).
pub fn extract_code(folder_name: &str, video_names: &[String]) -> Option<ExtractedCode> {
    let videos = video_names
        .iter()
        .map(|name| WorkVideo {
            name: name.clone(),
            size: None,
        })
        .collect::<Vec<_>>();
    extract_work_code(folder_name, &videos)
}

/// Every distinct identifier in a name, in order of appearance (LIB-B35). The
/// extraction rules are the ones of `extract_code`; no second parser exists.
// reuse-ignore: code scanner over extract_code rules; title_text is display-name normalization
pub fn scan_codes(input: &str) -> Vec<ExtractedCode> {
    fn record(found: &mut Vec<(usize, ExtractedCode)>, pos: usize, code: ExtractedCode) {
        if !found
            .iter()
            .any(|(_, existing)| existing.value == code.value && existing.kind == code.kind)
        {
            found.push((pos, code));
        }
    }
    let upper = input.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    let mut found: Vec<(usize, ExtractedCode)> = Vec::new();
    let mut offset = 0usize;
    while offset < upper.len() {
        let Some(ch) = upper[offset..].chars().next() else {
            break;
        };
        let len = ch.len_utf8();
        if (offset > 0 && bytes[offset - 1].is_ascii_alphanumeric()) || !ch.is_ascii_alphanumeric()
        {
            offset += len;
            continue;
        }
        if let Some((end, code)) = match_at(&upper, offset) {
            record(&mut found, offset, code);
            offset = end;
        } else {
            offset += len;
        }
    }
    let mut tokens: Vec<(usize, &str)> = Vec::new();
    let mut index = 0usize;
    while index < upper.len() {
        let byte = bytes[index];
        if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
            let start = index;
            while index < upper.len() {
                let current = bytes[index];
                if current.is_ascii_alphanumeric() || current == b'-' || current == b'_' {
                    index += 1;
                } else {
                    break;
                }
            }
            let token = upper[start..index].trim_matches(|c| c == '-' || c == '_');
            if !token.is_empty() {
                tokens.push((start, token));
                if let Some(code) = extract_from(token) {
                    record(&mut found, start, code);
                }
            }
        } else {
            index += 1;
        }
    }
    // ORG-3/LIB-B35: the bare fallback only applies when no rule found a
    // number in the whole name, so a site prefix never adds a second number.
    if found.is_empty() {
        for (start, token) in tokens {
            if let Some(code) = extract_bare(token) {
                record(&mut found, start, code);
            }
        }
    }
    found.sort_by_key(|(pos, code)| (*pos, code.value.len()));
    let mut codes: Vec<ExtractedCode> = Vec::new();
    for (_, code) in found {
        if !codes
            .iter()
            .any(|existing| existing.value == code.value && existing.kind == code.kind)
        {
            codes.push(code);
        }
    }
    codes
}

/// True when a name spells a range of identifiers (LIB-B35): two numbers around
/// a range mark, or the same family twice around a separator.
// reuse-ignore: range shape detector for the organize classifier; title_text strips words for matching
pub fn is_range_name(input: &str) -> bool {
    let upper = input.to_ascii_uppercase();
    for marker in ["~", "～", "〜", "–", "—", "..", " TO ", "到", "至"] {
        if let Some(pos) = upper.find(marker)
            && range_end_ok(&upper[..pos])
            && range_end_ok(&upper[pos + marker.len()..])
        {
            return true;
        }
    }
    let cut = |c: char| {
        c.is_whitespace() || matches!(c, '.' | ',' | '(' | ')' | '[' | ']' | '~' | '～' | '〜')
    };
    for (idx, ch) in upper.char_indices() {
        if ch != '-' && ch != '_' {
            continue;
        }
        let left =
            upper[..idx].trim_end_matches(|c: char| c.is_whitespace() || c == '-' || c == '_');
        let right = upper[idx + ch.len_utf8()..]
            .trim_start_matches(|c: char| c.is_whitespace() || c == '-' || c == '_');
        if left.is_empty() || right.is_empty() {
            continue;
        }
        let Some(left_tail) = left.rsplit(cut).next() else {
            continue;
        };
        let Some(right_head) = right.split(cut).next() else {
            continue;
        };
        let Some(first) = extract_from(left_tail) else {
            continue;
        };
        if let Some(second) = extract_from(right_head) {
            if family_tag(&first) == family_tag(&second) {
                return true;
            }
            continue;
        }
        // ORG-1: a digits-only right end is a range end only after a Tokyo-Hot
        // code and only with at least three digits (n0001-0010; not HEYZO-1234-567).
        if first.kind == CodeKind::TokyoHot
            && right_head.len() >= 3
            && right_head.bytes().all(|byte| byte.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

/// ORG-8: a range end is a code or a run of at least three digits.
fn range_end_ok(part: &str) -> bool {
    if extract_from(part).is_some() {
        return true;
    }
    part.as_bytes()
        .windows(3)
        .any(|window| window.iter().all(|byte| byte.is_ascii_digit()))
}

// reuse-ignore: internal comparator tag for is_range_name; family_number produces store/group keys
fn family_tag(code: &ExtractedCode) -> String {
    let letters: String = code
        .value
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect();
    format!("{:?}:{letters}", code.kind)
}

/// Splits a video name into its work stem and optional part number, using the
/// release marks of `extract_censored` (`cd1`, `part2`, ...). The extension is
/// left out for both values.
// reuse-ignore: release-mark split for organizer grouping; title_text strips display noise
pub fn video_stem_and_part(name: &str) -> (String, Option<u32>) {
    let trimmed = name.trim();
    let stem = match trimmed.rfind('.') {
        Some(dot) if dot > 0 => &trimmed[..dot],
        _ => trimmed,
    };
    let stem = stem.trim();
    let strip_separators = |value: &str| {
        value
            .trim_end_matches([' ', '.', '-', '_', '\t'])
            .to_owned()
    };
    let bytes = stem.as_bytes();
    let mut index = stem.len();
    while index > 0 && bytes[index - 1].is_ascii_digit() {
        index -= 1;
    }
    if index == stem.len() {
        return (strip_separators(stem), None);
    }
    let digits = &stem[index..];
    let mut before = index;
    while before > 0 && matches!(bytes[before - 1], b' ' | b'.' | b'-' | b'_' | b'\t') {
        before -= 1;
    }
    let word_end = before;
    while before > 0 && bytes[before - 1].is_ascii_alphabetic() {
        before -= 1;
    }
    let word = stem[before..word_end].to_ascii_uppercase();
    if !matches!(word.as_str(), "CD" | "PART" | "DISC" | "EP" | "VOL")
        || digits.is_empty()
        || digits.len() > 3
    {
        return (strip_separators(stem), None);
    }
    let Ok(number) = digits.parse::<u32>() else {
        return (strip_separators(stem), None);
    };
    (strip_separators(&stem[..before]), Some(number))
}

/// Canonical `LABEL-NNN` form for a manual code typed without a separator
/// (SC-B4); `None` means the input must be stored exactly as typed.
pub fn normalize_bare_code(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.contains('-') || trimmed.contains('_') {
        return None;
    }
    match_bare_token(&trimmed.to_ascii_uppercase())
}

/// Classify an already-extracted identifier value (R6: pure, no storage read).
pub fn classify(code: &str) -> CodeKind {
    let upper = code.to_ascii_uppercase();
    best_uncensored(&upper)
        .map(|(_, _, found)| found.kind)
        .or_else(|| crate::library::cover::cid::parts(code).map(|_| CodeKind::Censored))
        .unwrap_or(CodeKind::Unknown)
}

/// The one factory-family derivation for an effective stored code (CRX-1/2):
/// extraction first so explicit factory prefixes decide, then `classify`.
pub fn code_kind_for(code: &str) -> CodeKind {
    extract_code(code, &[])
        .map(|extracted| extracted.kind)
        .unwrap_or_else(|| classify(code))
}

fn extract_from(input: &str) -> Option<ExtractedCode> {
    let upper = input.to_ascii_uppercase();
    if let Some((_, _, found)) = best_uncensored(&upper) {
        return Some(found);
    }
    extract_censored(&upper)
}

/// SC-B1 last-resort matcher: standalone tokens of 2-6 letters + 3-5 digits.
fn extract_bare(input: &str) -> Option<ExtractedCode> {
    let upper = input.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_alphanumeric() {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_alphanumeric() {
            index += 1;
        }
        let end = index;
        if separator_attaches(bytes, start, end) {
            continue;
        }
        if let Some(value) = match_bare_token(&upper[start..end]) {
            return Some(ExtractedCode {
                value,
                kind: CodeKind::Censored,
            });
        }
    }
    None
}

/// A token touching `-`/`_` that continues into another alphanumeric run is
/// part of a separated form already decided by `extract_from`; a release mark
/// such as `-C` or `_4K` after the token is not (SC-B1).
fn separator_attaches(bytes: &[u8], start: usize, end: usize) -> bool {
    let tail = bytes.get(end + 1..).unwrap_or_default();
    let run = tail
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric())
        .count();
    let left = start >= 2
        && matches!(bytes[start - 1], b'-' | b'_')
        && bytes[start - 2].is_ascii_alphanumeric();
    let right =
        run > 0 && matches!(bytes[end], b'-' | b'_') && !RELEASE_MARKS.contains(&&tail[..run]);
    left || right
}

fn match_bare_token(token: &str) -> Option<String> {
    let bytes = token.as_bytes();
    let letters_len = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_uppercase())
        .count();
    if !(2..=6).contains(&letters_len) {
        return None;
    }
    let rest = &token[letters_len..];
    let digit_len = digits(rest);
    if !(3..=5).contains(&digit_len) {
        return None;
    }
    let tail = &rest[digit_len..];
    if !matches!(tail, "" | "C" | "UC" | "CH") {
        return None;
    }
    let letters = &token[..letters_len];
    if TECHNICAL_WORDS.contains(&letters) {
        return None;
    }
    let mut number = &rest[..digit_len];
    if number.len() == 5 && number.starts_with("00") {
        number = &number[2..];
    }
    Some(format!("{letters}-{number}"))
}

/// Pick the strongest uncensored match across every word start, preferring
/// explicit factory prefixes over date-shaped identifiers.
fn best_uncensored(upper: &str) -> Option<(u8, usize, ExtractedCode)> {
    let bytes = upper.as_bytes();
    let mut best: Option<(u8, usize, ExtractedCode)> = None;
    for (offset, ch) in upper.char_indices() {
        if offset > 0 && bytes[offset - 1].is_ascii_alphanumeric() {
            continue;
        }
        if !ch.is_ascii_alphanumeric() {
            continue;
        }
        let Some((end, found)) = match_at(upper, offset) else {
            continue;
        };
        let priority = priority(&found.kind);
        let length = end - offset;
        let stronger = best
            .as_ref()
            .is_none_or(|(p, l, _)| priority < *p || (priority == *p && length > *l));
        if stronger {
            best = Some((priority, length, found));
        }
    }
    best
}

fn priority(kind: &CodeKind) -> u8 {
    match kind {
        CodeKind::Heyzo | CodeKind::Fc2 | CodeKind::H4610 => 0,
        CodeKind::TokyoHot => 1,
        CodeKind::Carib | CodeKind::D2Pass(_) => 2,
        CodeKind::Censored | CodeKind::Unknown => 3,
    }
}

fn digits(s: &str) -> usize {
    s.bytes().take_while(u8::is_ascii_digit).count()
}

fn is_sep(byte: Option<&u8>) -> bool {
    byte.is_some_and(|c| *c == b'-' || *c == b'_')
}

fn next_boundary(s: &str, i: usize) -> bool {
    let b = s.as_bytes();
    match b.get(i) {
        None => true,
        Some(c) if !c.is_ascii_alphanumeric() => {
            // Never cut a token whose separator introduces another number
            // (`N1234-567` is a censored-style label, not a Tokyo-Hot id).
            (*c != b'-' && *c != b'_') || !b.get(i + 1).is_some_and(u8::is_ascii_digit)
        }
        Some(_) => false,
    }
}

/// Best match anchored at `start` (a word start), returning its absolute end.
fn match_at(upper: &str, start: usize) -> Option<(usize, ExtractedCode)> {
    let s = &upper[start..];
    if let Some((end, found)) = match_heyzo(s) {
        return Some((start + end, found));
    }
    if let Some((end, found)) = match_fc2(s) {
        return Some((start + end, found));
    }
    if let Some((end, found)) = match_h4610(s) {
        return Some((start + end, found));
    }
    if let Some((end, found)) = match_tokyo_hot(s) {
        return Some((start + end, found));
    }
    if let Some((end, found)) = match_date_code(s, prefix_kind(upper, start)) {
        return Some((start + end, found));
    }
    None
}

fn match_heyzo(s: &str) -> Option<(usize, ExtractedCode)> {
    if !s.starts_with("HEYZO") || !is_sep(s.as_bytes().get(5)) {
        return None;
    }
    let b = s.as_bytes();
    let mut i = 6;
    let first = digits(&s[i..]);
    if first < 3 {
        return None;
    }
    i += first;
    if is_sep(b.get(i)) {
        let second = digits(&s[i + 1..]);
        if second >= 3 {
            i += 1 + second;
        }
    }
    if !next_boundary(s, i) {
        return None;
    }
    Some((
        i,
        ExtractedCode {
            value: s[..i].replace('_', "-"),
            kind: CodeKind::Heyzo,
        },
    ))
}

fn match_fc2(s: &str) -> Option<(usize, ExtractedCode)> {
    let b = s.as_bytes();
    let mut i = if s.starts_with("FC2PPV") {
        6
    } else if s.starts_with("FC2") && is_sep(b.get(3)) && s[4..].starts_with("PPV") {
        7
    } else {
        return None;
    };
    if !is_sep(b.get(i)) {
        return None;
    }
    i += 1;
    let count = digits(&s[i..]);
    if !(5..=9).contains(&count) {
        return None;
    }
    i += count;
    if !next_boundary(s, i) {
        return None;
    }
    Some((
        i,
        ExtractedCode {
            value: format!("FC2-PPV-{}", &s[i - count..i]),
            kind: CodeKind::Fc2,
        },
    ))
}

// reuse-ignore: finds the number in a name; family_number groups numbers already found.
fn match_h4610(s: &str) -> Option<(usize, ExtractedCode)> {
    let site = ["H4610", "C0930", "H0930"]
        .into_iter()
        .find(|site| s.starts_with(*site))?;
    let bytes = s.as_bytes();
    let mut i = site.len();
    match bytes.get(i) {
        Some(b'-' | b'_' | b' ') => i += 1,
        Some(byte) if byte.is_ascii_uppercase() => {}
        _ => return None,
    }
    let name_start = i;
    let letters = bytes[i..]
        .iter()
        .take_while(|byte| byte.is_ascii_alphabetic())
        .count();
    if !(2..=4).contains(&letters) {
        return None;
    }
    i += letters;
    let count = digits(&s[i..]);
    if !(3..=6).contains(&count) {
        return None;
    }
    i += count;
    next_boundary(s, i).then(|| {
        (
            i,
            ExtractedCode {
                value: format!("{site}-{}", &s[name_start..i]),
                kind: CodeKind::H4610,
            },
        )
    })
}

fn match_tokyo_hot(s: &str) -> Option<(usize, ExtractedCode)> {
    let b = s.as_bytes();
    if let Some(rest) = s.strip_prefix("RED-") {
        let count = digits(rest);
        if (3..=4).contains(&count) && next_boundary(s, 4 + count) {
            let end = 4 + count;
            return Some((
                end,
                ExtractedCode {
                    value: s[..end].to_owned(),
                    kind: CodeKind::TokyoHot,
                },
            ));
        }
        return None;
    }
    if !b.first().is_some_and(|c| *c == b'N' || *c == b'K') {
        return None;
    }
    let count = digits(&s[1..]);
    if !(4..=5).contains(&count) {
        return None;
    }
    let end = 1 + count;
    next_boundary(s, end).then(|| {
        (
            end,
            ExtractedCode {
                value: s[..end].to_owned(),
                kind: CodeKind::TokyoHot,
            },
        )
    })
}

fn match_date_code(s: &str, prefix: CodeKind) -> Option<(usize, ExtractedCode)> {
    let b = s.as_bytes();
    if digits(s) != 6 || !valid_month_day(&s[..6]) {
        return None;
    }
    match b.get(6) {
        Some(c) if *c == b'-' => {
            if digits(&s[7..]) != 3 || !next_boundary(s, 10) {
                return None;
            }
            Some((
                10,
                ExtractedCode {
                    value: s[..10].to_owned(),
                    kind: CodeKind::Carib,
                },
            ))
        }
        Some(c) if *c == b'_' => {
            let count = digits(&s[7..]);
            let (end, kind) = match count {
                2 => (9, CodeKind::D2Pass(D2PassVariant::TenMusume)),
                3 => (10, prefix),
                _ => return None,
            };
            if !next_boundary(s, end) {
                return None;
            }
            Some((
                end,
                ExtractedCode {
                    value: s[..end].to_owned(),
                    kind,
                },
            ))
        }
        _ => None,
    }
}

/// Prefix words decide a `MMDDYY_NNN` factory (SCRX-U1); `carib` prefixes are
/// the Caribbean page even when the folder used `_`.
fn known_prefix_kind(prefix: &str) -> Option<CodeKind> {
    match prefix {
        "1PON" | "1PONDO" => Some(CodeKind::D2Pass(D2PassVariant::OnePondo)),
        "PACO" | "PACOPACOMAMA" => Some(CodeKind::D2Pass(D2PassVariant::Pacopacomama)),
        "10MU" | "10MUSUME" => Some(CodeKind::D2Pass(D2PassVariant::TenMusume)),
        "CARIBPR" | "CARIBBEANCOMPR" => Some(CodeKind::D2Pass(D2PassVariant::CaribPr)),
        "CARIB" | "CARIBBEANCOM" => Some(CodeKind::Carib),
        _ => None,
    }
}

/// The factory prefix before `start`, skipping separators/space and scanning
/// back across a whole `host.tld@` prefix (CRX-12), then any known token.
fn prefix_kind(upper: &str, start: usize) -> CodeKind {
    let b = upper.as_bytes();
    let mut end = start;
    while end > 0 && !b[end - 1].is_ascii_alphanumeric() {
        end -= 1;
    }
    let mut begin = end;
    while begin > 0 && (b[begin - 1].is_ascii_alphanumeric() || b[begin - 1] == b'.') {
        begin -= 1;
    }
    for token in upper[begin..end].split('.').filter(|t| !t.is_empty()).rev() {
        if let Some(kind) = known_prefix_kind(token) {
            return kind;
        }
    }
    CodeKind::D2Pass(D2PassVariant::Ambiguous)
}

fn valid_month_day(six: &str) -> bool {
    let month: u32 = six[..2].parse().unwrap_or(0);
    let day: u32 = six[2..4].parse().unwrap_or(0);
    let year: u32 = six[4..6].parse().unwrap_or(0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

/// LIB-B03 censored extraction; unchanged shape, now only reached when no
/// uncensored factory pattern matched.
fn extract_censored(upper: &str) -> Option<ExtractedCode> {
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
            // CRX-11: an impossible date-shaped token is never a censored code;
            // valid dates were already claimed by `best_uncensored`.
            let date_shaped = compact.len() == 9
                && compact.bytes().all(|c| c.is_ascii_digit())
                && matches!(core.as_bytes().get(6), Some(b'-' | b'_'));
            if date_shaped {
                continue;
            }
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
            return Some(ExtractedCode {
                value,
                kind: CodeKind::Censored,
            });
        }
    }
    None
}

/// Subtitle, disc and resolution marks that may follow a bare code.
const RELEASE_MARKS: &[&[u8]] = &[
    b"C", b"U", b"UC", b"CH", b"CD1", b"CD2", b"PART1", b"PART2", b"720P", b"1080P", b"4K", b"8K",
];

/// Codec, container, resolution and factory-prefix words that look like a
/// code label but are not one (SC-B3); `is_noise` shares this single list.
const TECHNICAL_WORDS: &[&str] = &[
    "X", "H", "HEVC", "AVC", "AV", "MP", "MKV", "FPS", "KBPS", "BIT", "HD", "FHD", "QHD", "CD",
    "DVD", "BD", "DISC", "DISK", "PART", "EP", "VOL", "NO", "SP", "SEASON", "UHD", "HDR", "AAC",
    "DTS", "FLAC", "WEB", "IMG", "DSC", "VID", "MOV", "PXL", "FC", "PPV", "HEYZO", "CARIB", "PACO",
    "4K", "8K", "1080P", "720P", "H264", "H265", "X264", "X265",
];

fn is_noise(value: &str) -> bool {
    TECHNICAL_WORDS.contains(&value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sbr_r15_numbers_of_the_new_sites() {
        let cases = [
            (
                "caribpr 010121_001",
                Some(("010121_001", CodeKind::D2Pass(D2PassVariant::CaribPr))),
            ),
            (
                "CARIBBEANCOMPR_010121_001",
                Some(("010121_001", CodeKind::D2Pass(D2PassVariant::CaribPr))),
            ),
            (
                "caribbeancompr.com@010121_001",
                Some(("010121_001", CodeKind::D2Pass(D2PassVariant::CaribPr))),
            ),
            (
                "010121_001",
                Some(("010121_001", CodeKind::D2Pass(D2PassVariant::Ambiguous))),
            ),
            ("H4610-ORI1234", Some(("H4610-ORI1234", CodeKind::H4610))),
            ("c0930_ki220101", Some(("C0930-KI220101", CodeKind::H4610))),
            ("h0930 ori1000", Some(("H0930-ORI1000", CodeKind::H4610))),
            ("h4610ab999", Some(("H4610-AB999", CodeKind::H4610))),
            ("H4610", None),
            ("C0930-12", None),
            ("ABC-0930", Some(("ABC-0930", CodeKind::Censored))),
            ("FC2-PPV-1234567", Some(("FC2-PPV-1234567", CodeKind::Fc2))),
            ("010121-001", Some(("010121-001", CodeKind::Carib))),
            ("caribpr-010121-001", Some(("010121-001", CodeKind::Carib))),
        ];
        for (input, expected) in cases {
            let got = extract_code(input, &[]).map(|code| (code.value, code.kind));
            let want = expected.map(|(value, kind)| (value.to_owned(), kind));
            assert_eq!(got, want, "{input}");
        }
        assert_eq!(
            CodeKind::decode("d2pass_carib_pr"),
            Some(CodeKind::D2Pass(D2PassVariant::CaribPr))
        );
        assert_eq!(
            CodeKind::D2Pass(D2PassVariant::CaribPr).as_str(),
            "d2pass_carib_pr"
        );
        assert_eq!(CodeKind::decode("h4610"), Some(CodeKind::H4610));
        assert_eq!(CodeKind::H4610.as_str(), "h4610");
    }
}
