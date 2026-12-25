use mypikpak_domain::playback::{MediaEntryRef, MediaTrack};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubtitleCandidateKind {
    Embedded,
    Cloud,
    Server,
}

impl SubtitleCandidateKind {
    pub fn source(self) -> &'static str {
        match self {
            Self::Embedded => "embedded",
            Self::Cloud => "cloud",
            Self::Server => "server",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtitleCandidate {
    pub kind: SubtitleCandidateKind,
    pub key: String,
    pub label: String,
    pub language: Option<String>,
    pub forced: bool,
    pub ff_index: Option<u32>,
}

pub fn embedded_remember_key(candidate: &SubtitleCandidate) -> Option<String> {
    Some(format!(
        "{}\t{}\t{}",
        candidate.ff_index?,
        candidate.language.as_deref().unwrap_or(""),
        candidate.label
    ))
}

pub fn embedded_candidates(tracks: &[MediaTrack]) -> Vec<SubtitleCandidate> {
    tracks
        .iter()
        .filter(|track| {
            track.embedded && track.kind == mypikpak_domain::playback::TrackKind::Subtitle
        })
        .map(|track| SubtitleCandidate {
            kind: SubtitleCandidateKind::Embedded,
            key: track.track_id.clone(),
            label: track.label.clone(),
            language: track.language.clone(),
            forced: track.forced,
            ff_index: track.ff_index,
        })
        .collect()
}

pub fn pair_cloud_candidates(video_name: &str, items: &[MediaEntryRef]) -> Vec<SubtitleCandidate> {
    let video_stem = stem(video_name).unwrap_or(video_name);
    if video_stem.is_empty() {
        return Vec::new();
    }
    let mut result: Vec<SubtitleCandidate> = items
        .iter()
        .filter_map(|entry| {
            let (subtitle_stem, ext) = entry.entry_name.rsplit_once('.')?;
            if !ext.eq_ignore_ascii_case("srt") && !ext.eq_ignore_ascii_case("vtt") {
                return None;
            }
            if !paired(video_stem, subtitle_stem) {
                return None;
            }
            Some(SubtitleCandidate {
                kind: SubtitleCandidateKind::Cloud,
                key: entry.entry_id.0.clone(),
                label: entry.entry_name.clone(),
                language: None,
                forced: contains_ascii_ci(subtitle_stem, "forced"),
                ff_index: None,
            })
        })
        .collect();
    result.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.key.cmp(&b.key)));
    result
}

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let needle = needle.as_bytes();
    let Some(first) = needle.first() else {
        return false;
    };
    // The first letter alone rules out most places.
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|window| window[0].eq_ignore_ascii_case(first) && window.eq_ignore_ascii_case(needle))
}

fn stem(name: &str) -> Option<&str> {
    name.rsplit_once('.').map(|(stem, _)| stem)
}

fn paired(video: &str, subtitle: &str) -> bool {
    if !video.is_ascii() || !subtitle.is_ascii() {
        return super::select::folded_equal(video, subtitle)
            || subtitle.rmatch_indices('.').take(3).any(|(dot, _)| {
                super::select::folded_equal(video, &subtitle[..dot])
                    && valid_tags(&subtitle[dot + 1..])
            });
    }
    paired_ascii_tags(video, subtitle)
}

fn paired_ascii_tags(video: &str, subtitle: &str) -> bool {
    if video.eq_ignore_ascii_case(subtitle) {
        return true;
    }
    let Some(suffix) = subtitle.get(video.len()..) else {
        return false;
    };
    if !subtitle[..video.len()].eq_ignore_ascii_case(video) {
        return false;
    }
    let Some(suffix) = suffix.strip_prefix('.') else {
        return false;
    };
    valid_tags(suffix)
}

fn valid_tags(suffix: &str) -> bool {
    suffix.split('.').enumerate().all(|(index, part)| {
        index < 3
            && (1..=12).contains(&part.len())
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::{drive::EntryId, playback::MediaCategory};

    fn entry(name: &str, id: &str) -> MediaEntryRef {
        MediaEntryRef {
            width: None,
            height: None,
            entry_id: EntryId(id.into()),
            entry_name: name.into(),
            category: MediaCategory::Text,
            parent_id: None,
            size_bytes: None,
            modified_at: None,
        }
    }

    #[test]
    fn vwr_b19_candidates_from_all_sources() {
        let items = vec![
            entry("Movie.srt", "1"),
            entry("Movie.chs.srt", "2"),
            entry("other.srt", "3"),
            entry("Movie.ass", "4"),
        ];
        let found = pair_cloud_candidates("Movie.mkv", &items);
        assert_eq!(
            found.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(),
            ["2", "1"]
        );
    }

    #[test]
    fn vwr_b19_locale_tag_and_paired_fallback() {
        assert_eq!(
            pair_cloud_candidates(
                "movie.mkv",
                &[
                    entry("MOVIE.zh-CN.srt", "1"),
                    entry("movie.a.b.c.vtt", "2"),
                    entry("movie.a.b.c.d.srt", "3")
                ]
            )
            .len(),
            2
        );
    }

    #[test]
    fn full_width_same_stem_is_collected() {
        let found = pair_cloud_candidates("ＭＯＶＩＥ.mkv", &[entry("movie.srt", "exact")]);
        assert_eq!(
            found.first().map(|candidate| candidate.key.as_str()),
            Some("exact")
        );
    }
}
