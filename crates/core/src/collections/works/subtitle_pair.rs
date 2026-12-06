use mypikpak_domain::drive::{DriveEntry, EntryKind};
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

pub fn subtitle_stem(name: &str) -> Option<String> {
    let (stem, extension) = name.rsplit_once('.')?;
    if !matches!(extension.to_ascii_lowercase().as_str(), "srt" | "vtt") {
        return None;
    }
    Some(stem.to_owned())
}

fn norm(value: &str) -> String {
    value.nfkc().flat_map(char::to_lowercase).collect()
}

fn paired(video: &str, subtitle: &str) -> bool {
    let video = norm(video);
    video == norm(subtitle)
        || subtitle.rmatch_indices('.').take(3).any(|(dot, _)| {
            video == norm(&subtitle[..dot])
                && subtitle[dot + 1..].split('.').all(|part| {
                    (1..=12).contains(&part.len())
                        && part.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
                        })
                })
        })
}

pub fn pair_subtitles(children: &[DriveEntry]) -> HashMap<String, Vec<String>> {
    let subtitles = children
        .iter()
        .filter(|entry| entry.kind != EntryKind::Folder && subtitle_stem(&entry.name).is_some())
        .collect::<Vec<_>>();
    let mut result = HashMap::new();
    for video in children
        .iter()
        .filter(|entry| entry.category == mypikpak_domain::drive::EntryCategory::Video)
    {
        let video_stem = video
            .name
            .rsplit_once('.')
            .map_or(video.name.as_str(), |(stem, _)| stem);
        let mut matches = subtitles
            .iter()
            .filter_map(|subtitle| {
                let sub_stem = subtitle_stem(&subtitle.name)?;
                paired(video_stem, &sub_stem)
                    .then_some((subtitle.name.to_lowercase(), subtitle.id.0.clone()))
            })
            .collect::<Vec<_>>();
        matches.sort();
        if !matches.is_empty() {
            result.insert(
                video.id.0.clone(),
                matches.into_iter().map(|(_, id)| id).collect(),
            );
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::drive::{EntryCategory, EntryId};

    fn entry(id: &str, name: &str, category: EntryCategory) -> DriveEntry {
        DriveEntry {
            width: None,
            height: None,
            id: EntryId(id.into()),
            name: name.into(),
            kind: EntryKind::File,
            category,
            size_bytes: None,
            content_hash: None,
            modified_at: None,
            created_at: None,
            starred: false,
        }
    }

    #[test]
    fn col_3d_reel_subtitle_tag_uses_vwr_b19_pairing() {
        let rows = vec![
            entry("v", "Film.mkv", EntryCategory::Video),
            entry("same", "film.srt", EntryCategory::Other),
            entry("tag1", "Film.zh-CN.srt", EntryCategory::Other),
            entry("tag2", "film.a_b-1.x.vtt", EntryCategory::Other),
            entry("tag3", "film.zh.CN.srt", EntryCategory::Doc),
            entry("tag3full", "film.a.b.c.srt", EntryCategory::Other),
            entry("four", "film.a.b.c.d.srt", EntryCategory::Other),
            entry("long", "film.abcdefghijkl.srt", EntryCategory::Other),
            entry("longer", "film.abcdefghijklm.srt", EntryCategory::Other),
            entry("only-ascii-tags", "Film.ａｂ.srt", EntryCategory::Other),
            entry("no-fullwidth-dot-tag", "Film．en.srt", EntryCategory::Other),
            entry("dash", "Film2.srt", EntryCategory::Other),
            entry("only", "film.ass", EntryCategory::Other),
        ];
        let pairs = pair_subtitles(&rows);
        let ids = pairs.get("v").unwrap();
        assert_eq!(
            ids,
            &vec![
                "tag3full".to_owned(),
                "tag2".to_owned(),
                "long".to_owned(),
                "same".to_owned(),
                "tag1".to_owned(),
                "tag3".to_owned(),
            ]
        );
    }
}
