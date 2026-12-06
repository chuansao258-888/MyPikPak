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
pub fn score_cover(folder_name: &str, candidate: &DriveEntry) -> i32 {
    let name = stem(&candidate.name);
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
    match (candidate.width, candidate.height) {
        (Some(w), Some(h)) if h > 0 && w as f64 / h as f64 >= 1.2 => score += 30,
        (Some(w), Some(h)) if w > 0 && h as f64 / w as f64 >= 1.2 => score -= 20,
        _ => {}
    }
    score
}
fn area(entry: &DriveEntry) -> u64 {
    u64::from(entry.width.unwrap_or(0)).saturating_mul(u64::from(entry.height.unwrap_or(0)))
}

pub fn is_cover_image(entry: &DriveEntry) -> bool {
    entry.kind == EntryKind::File
        && entry.category == EntryCategory::Image
        && entry.name.rsplit_once('.').is_some_and(|(_, extension)| {
            ["jpg", "jpeg", "png", "webp"]
                .iter()
                .any(|supported| extension.eq_ignore_ascii_case(supported))
        })
}

pub fn choose_cover(folder_name: &str, children: &[DriveEntry], manual: Option<&str>) -> Cover {
    let images = children
        .iter()
        .filter(|entry| is_cover_image(entry))
        .collect::<Vec<_>>();
    if let Some(entry) = manual.and_then(|id| images.iter().find(|entry| entry.id.0 == id)) {
        return Cover {
            entry_id: Some(entry.id.0.clone()),
            modified_at: entry.modified_at.clone(),
            source: CoverSource::Manual,
        };
    }
    if let Some((_, entry)) = images
        .into_iter()
        .map(|entry| (score_cover(folder_name, entry), entry))
        .max_by(|(a_score, a), (b_score, b)| {
            a_score
                .cmp(b_score)
                .then_with(|| area(a).cmp(&area(b)))
                .then_with(|| b.name.cmp(&a.name))
                .then_with(|| b.id.0.cmp(&a.id.0))
        })
    {
        return Cover {
            entry_id: Some(entry.id.0.clone()),
            modified_at: entry.modified_at.clone(),
            source: CoverSource::Auto,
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
