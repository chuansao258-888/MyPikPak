use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryKind},
    drive_sort::natural_case_insensitive_cmp,
};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverSource {
    Manual,
    Auto,
    VideoFrame,
    None,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cover {
    pub entry_id: Option<String>,
    pub modified_at: Option<String>,
    pub source: CoverSource,
}

/// What the cover rules read of a picture, from the index or from a fresh listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub width: Option<u32>,
    pub height: Option<u32>,
}
impl<'a> From<&'a DriveEntry> for Picture<'a> {
    fn from(entry: &'a DriveEntry) -> Self {
        Self {
            id: &entry.id.0,
            name: &entry.name,
            width: entry.width,
            height: entry.height,
        }
    }
}

const LANDSCAPE: &[&str] = &[
    "fanart",
    "backdrop",
    "background",
    "landscape",
    "thumb",
    "still",
    "剧照",
];
const POSTER: &[&str] = &["poster", "cover", "folder", "front", "封面", "海报"];
/// From here on the name alone says that a picture is the cover.
const COVER_NAME_SCORE: i32 = 60;
const NEGATIVE: &[&str] = &["banner", "logo", "clearart", "disc"];

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}
fn tokens(value: &str) -> Vec<String> {
    let normalized = value
        .nfkc()
        .flat_map(char::to_lowercase)
        .collect::<String>();
    let mut out = Vec::new();
    let mut current = String::new();
    let mut previous_cjk = false;
    for ch in normalized.chars() {
        let cjk = matches!(
            ch,
            '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}'
                | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}'
                | '\u{20000}'..='\u{323af}'
        );
        if !current.is_empty() && (!ch.is_alphanumeric() || cjk != previous_cjk) {
            out.push(std::mem::take(&mut current));
        }
        if ch.is_alphanumeric() {
            current.push(ch);
        }
        previous_cjk = cjk;
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}
fn compact(value: &str) -> String {
    value
        .nfkc()
        .flat_map(char::to_lowercase)
        .filter(|c| !c.is_whitespace() && !"()[]【】（）《》-_.,·".contains(*c))
        .collect()
}
fn longest_common_substring(a: &str, b: &str) -> usize {
    let (a, b) = (a.chars().collect::<Vec<_>>(), b.chars().collect::<Vec<_>>());
    let mut prev = vec![0; b.len() + 1];
    let mut best = 0;
    for ac in a {
        for (i, bc) in b.iter().enumerate().rev() {
            prev[i + 1] = if ac == *bc { prev[i] + 1 } else { 0 };
            best = best.max(prev[i + 1]);
        }
    }
    best
}
/// The part of the score that the name gives.
fn name_score(folder_name: &str, file_name: &str) -> i32 {
    let name = stem(file_name);
    let parts = tokens(name);
    let mut score = 0;
    let landscape = parts.iter().any(|part| LANDSCAPE.contains(&part.as_str()))
        || ["-fanart", "_fanart", "-landscape"]
            .iter()
            .any(|suffix| name.to_lowercase().ends_with(suffix));
    let poster = parts.iter().any(|part| POSTER.contains(&part.as_str()))
        || ["-poster", "_poster", " poster"]
            .iter()
            .any(|suffix| name.to_lowercase().ends_with(suffix));
    if landscape {
        score += 110;
    } else if poster {
        score += 100;
    }
    if parts.iter().any(|part| NEGATIVE.contains(&part.as_str())) {
        score -= 80;
    }
    let a = compact(folder_name);
    let b = compact(name);
    let shorter = a.chars().count().min(b.chars().count());
    if shorter < 3 {
        if a == b {
            score += 60;
        }
    } else {
        let common = longest_common_substring(&a, &b);
        if common >= 3 && common * 2 >= shorter {
            score += 60;
        }
    }
    score
}
pub fn score_cover<'a>(folder_name: &str, candidate: impl Into<Picture<'a>>) -> i32 {
    let candidate = candidate.into();
    let mut score = name_score(folder_name, candidate.name);
    match (candidate.width, candidate.height) {
        (Some(w), Some(h)) if h > 0 && w as f64 / h as f64 >= 1.2 => score += 30,
        (Some(w), Some(h)) if w > 0 && h as f64 / w as f64 >= 1.2 => score -= 20,
        _ => {}
    }
    score
}
fn area(picture: &Picture<'_>) -> u64 {
    u64::from(picture.width.unwrap_or(0)).saturating_mul(u64::from(picture.height.unwrap_or(0)))
}

fn has_cover_extension(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        ["jpg", "jpeg", "png", "webp"]
            .iter()
            .any(|supported| extension.eq_ignore_ascii_case(supported))
    })
}

pub fn is_cover_image(entry: &DriveEntry) -> bool {
    entry.kind == EntryKind::File
        && entry.category == EntryCategory::Image
        && has_cover_extension(&entry.name)
}

fn pick<'a>(
    folder_name: &str,
    pictures: &[Picture<'a>],
    manual: Option<&str>,
) -> Option<(Picture<'a>, CoverSource)> {
    if let Some(chosen) = manual.and_then(|id| pictures.iter().find(|picture| picture.id == id)) {
        return Some((*chosen, CoverSource::Manual));
    }
    pictures
        .iter()
        .map(|picture| (score_cover(folder_name, *picture), picture))
        .max_by(|(a_score, a), (b_score, b)| {
            a_score
                .cmp(b_score)
                .then_with(|| area(a).cmp(&area(b)))
                .then_with(|| b.name.cmp(a.name))
                .then_with(|| b.id.cmp(a.id))
        })
        .map(|(_, picture)| (*picture, CoverSource::Auto))
}

/// The name of a picture in a numbered row: what stands before the number, and the number.
fn numbered(name: &str) -> Option<(String, &str)> {
    let name = stem(name).trim_end_matches([')', '）', ']', '】']);
    let row = name.trim_end_matches(char::is_numeric);
    (row.len() < name.len()).then(|| (row.to_lowercase(), &name[row.len()..]))
}
/// `still-01` beside `still-02`: one of a row of stills, whatever its name says.
fn is_numbered_still(picture: &Picture<'_>, pictures: &[Picture<'_>]) -> bool {
    numbered(picture.name).is_some_and(|(row, number)| {
        pictures
            .iter()
            .filter_map(|other| numbered(other.name))
            .any(|(other, its)| other == row && its != number)
    })
}

/// LC-80: the cover that a work has, out of the files of its folder: the picture
/// that the wall shows when it was chosen, its name speaks for it or it is the
/// only one. Several pictures without such a name, or with a number, are stills.
pub fn standing_cover<'a>(
    folder_name: &str,
    files: &[Picture<'a>],
    manual: Option<&str>,
) -> Option<Picture<'a>> {
    let pictures = files
        .iter()
        .copied()
        .filter(|file| has_cover_extension(file.name))
        .collect::<Vec<_>>();
    let (picture, source) = pick(folder_name, &pictures, manual)?;
    (source == CoverSource::Manual
        || pictures.len() == 1
        || compact(stem(picture.name)) == compact(folder_name)
        || name_score(folder_name, picture.name) >= COVER_NAME_SCORE
            && !is_numbered_still(&picture, &pictures))
    .then_some(picture)
}

pub fn choose_cover(folder_name: &str, children: &[DriveEntry], manual: Option<&str>) -> Cover {
    let pictures = children
        .iter()
        .filter(|entry| is_cover_image(entry))
        .map(Picture::from)
        .collect::<Vec<_>>();
    if let Some((picture, source)) = pick(folder_name, &pictures, manual) {
        return Cover {
            entry_id: Some(picture.id.to_owned()),
            modified_at: children
                .iter()
                .find(|entry| entry.id.0 == picture.id)
                .and_then(|entry| entry.modified_at.clone()),
            source,
        };
    }
    children
        .iter()
        .filter(|entry| entry.category == EntryCategory::Video)
        .min_by(|a, b| {
            natural_case_insensitive_cmp(&a.name, &b.name).then_with(|| a.id.0.cmp(&b.id.0))
        })
        .map(|entry| Cover {
            entry_id: Some(entry.id.0.clone()),
            modified_at: entry.modified_at.clone(),
            source: CoverSource::VideoFrame,
        })
        .unwrap_or(Cover {
            entry_id: None,
            modified_at: None,
            source: CoverSource::None,
        })
}

#[cfg(test)]
#[path = "cover/tests.rs"]
mod tests;
