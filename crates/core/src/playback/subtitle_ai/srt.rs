//! SAI-R6: write and name the finished subtitle file.

use super::{LanguageCode, TranslatedLine};
use crate::{limits::SAI_FILE_NAMES_MAX, transfers::sanitize_segment};
use mypikpak_domain::limits::NAME_MAX_UTF16;

/// The text of the file, `None` when no line has a text.
pub fn write(lines: &[TranslatedLine]) -> Option<String> {
    let mut lines: Vec<_> = lines
        .iter()
        .filter_map(|line| {
            let text = line
                .text
                .replace("-->", "→")
                .lines()
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            (!text.is_empty()).then_some((line, text))
        })
        .collect();
    lines.sort_by_key(|(line, _)| (line.start_ms, line.end_ms));
    if lines.is_empty() {
        return None;
    }
    let mut output = String::new();
    for (index, (line, text)) in lines.iter().enumerate() {
        output.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            index + 1,
            timestamp(line.start_ms),
            timestamp(line.end_ms),
            text
        ));
    }
    Some(output)
}

fn timestamp(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1_000 % 60,
        ms % 1_000
    )
}

/// SAI-R6: `<stem>.<lang>.srt`, then `.2`, `.3` … in the order they are tried.
pub fn file_names(video_name: &str, target: &LanguageCode) -> Vec<String> {
    let stem: String = video_name
        .rsplit_once('.')
        .map_or(video_name, |(stem, _)| stem)
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    (1..=SAI_FILE_NAMES_MAX)
        .map(|number| {
            let suffix = if number == 1 {
                format!(".{}.srt", target.as_str())
            } else {
                format!(".{}.{number}.srt", target.as_str())
            };
            with_suffix(&stem, &suffix)
        })
        .collect()
}

/// Shortens the stem so that the whole name is allowed on the drive.
// reuse-ignore: keeps language tag and number whole while it shortens the stem; no other name does
fn with_suffix(stem: &str, suffix: &str) -> String {
    let budget = NAME_MAX_UTF16.saturating_sub(suffix.encode_utf16().count());
    let mut used = 0;
    let stem: String = stem
        .chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= budget
        })
        .collect();
    let stem = stem.trim_end_matches(['.', ' ']);
    let name = format!("{stem}{suffix}");
    if stem.is_empty() || sanitize_segment(&name).is_none() {
        format!("_{name}")
    } else {
        name
    }
}

/// The first name that the folder does not have, upper and lower case being the
/// same name.
pub fn free_name(names: Vec<String>, taken: &[String]) -> Option<String> {
    names
        .into_iter()
        .find(|name| !taken.iter().any(|old| old.eq_ignore_ascii_case(name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn line(start_ms: u64, text: &str) -> TranslatedLine {
        TranslatedLine {
            start_ms,
            end_ms: start_ms + 1000,
            source: String::new(),
            text: text.into(),
        }
    }
    #[test]
    fn sai_r6_a_taken_name_gets_the_next_number() {
        let names = file_names("Film.mp4", &LanguageCode::parse("zh").unwrap());
        assert_eq!(names[0], "Film.zh.srt");
        let taken: [String; 2] = ["film.ZH.srt".into(), "FILM.zh.2.SRT".into()];
        assert_eq!(
            free_name(names.clone(), &taken).as_deref(),
            Some("Film.zh.3.srt")
        );
        assert_eq!(free_name(names.clone(), &names), None);
    }
    #[test]
    fn sai_r6_an_empty_result_gives_no_file() {
        assert_eq!(write(&[]), None);
    }
    #[test]
    fn sai_r6_a_line_cannot_break_the_file() {
        let text = write(&[line(2000, "a\n\n--> b"), line(0, "first")]).unwrap();
        assert_eq!(
            text,
            "1\n00:00:00,000 --> 00:00:01,000\nfirst\n\n2\n00:00:02,000 --> 00:00:03,000\na\n→ b\n\n"
        );
    }

    #[test]
    fn sai_r6_names_stay_valid_without_extension_or_within_length() {
        let zh = LanguageCode::parse("zh").unwrap();
        assert_eq!(file_names("clip", &zh)[0], "clip.zh.srt");

        for bad in ["", "   ", ".", "..", "a/b.mkv", "a\\b.mkv", "bad\0name.mkv"] {
            let names = file_names(bad, &zh);
            assert_eq!(names.len(), SAI_FILE_NAMES_MAX, "{bad:?}");
            for name in &names {
                assert!(sanitize_segment(name).is_some(), "{bad:?} -> {name:?}");
                assert!(
                    !name.trim().is_empty()
                        && !matches!(name.trim(), "." | "..")
                        && !name
                            .chars()
                            .any(|c| c.is_control() || c == '/' || c == '\\'),
                    "{bad:?} -> {name:?}"
                );
                assert!(
                    name.encode_utf16().count() <= NAME_MAX_UTF16,
                    "{bad:?} -> {name:?}"
                );
            }
        }

        let too_long = format!("{}.mkv", "a".repeat(NAME_MAX_UTF16));
        for name in file_names(&too_long, &zh) {
            assert!(name.encode_utf16().count() <= NAME_MAX_UTF16);
            assert!(name.ends_with(".srt"));
        }

        let stem_len = NAME_MAX_UTF16 - ".zh.srt".encode_utf16().count();
        let borderline = format!("{}.mkv", "b".repeat(stem_len));
        let names = file_names(&borderline, &zh);
        assert_eq!(names[0].encode_utf16().count(), NAME_MAX_UTF16);
        assert!(
            names
                .iter()
                .all(|name| name.encode_utf16().count() <= NAME_MAX_UTF16)
        );
    }

    #[test]
    fn sai_r6_every_name_is_paired_with_its_video() {
        use crate::playback::subtitle_auto::pair_cloud_candidates;
        use mypikpak_domain::{
            drive::EntryId,
            playback::{MediaCategory, MediaEntryRef},
        };

        let videos = ["Movie.mkv", "Show.S01E01.1080p.mp4", "中文电影.mkv", "clip"];
        let tags = ["zh", "zh-Hant", "yue", "en", "ja", "ko"];
        for video in videos {
            for tag in tags {
                let target = LanguageCode::parse(tag).unwrap();
                let candidates = file_names(video, &target);
                let items: Vec<MediaEntryRef> = candidates
                    .iter()
                    .enumerate()
                    .map(|(i, name)| MediaEntryRef {
                        width: None,
                        height: None,
                        entry_id: EntryId(format!("sub-{i}")),
                        entry_name: name.clone(),
                        category: MediaCategory::Text,
                        parent_id: None,
                        size_bytes: None,
                        modified_at: None,
                    })
                    .collect();
                let paired = pair_cloud_candidates(video, &items);
                assert_eq!(
                    paired.len(),
                    candidates.len(),
                    "video={video} tag={tag} lost a candidate during VWR-B19 pairing"
                );
            }
        }
    }
}
