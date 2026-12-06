use mypikpak_domain::playback::{EntryId, MediaCategory, MediaEntryRef};

/// Synthetic media manifest from `specs/fixtures/playback/media.tsv`
/// (TEST-01: tracked fixture, no environment or wall clock reads).
#[derive(Clone)]
pub struct PlaybackFixture {
    pub entries: Vec<MediaEntryRef>,
}

const TSV: &str = include_str!("../../../../specs/fixtures/playback/media.tsv");

fn category_of(value: &str) -> Option<MediaCategory> {
    match value {
        "video" => Some(MediaCategory::Video),
        "image" => Some(MediaCategory::Image),
        "audio" => Some(MediaCategory::Audio),
        _ => None,
    }
}

impl PlaybackFixture {
    /// Parses the fixture table; the header line is skipped, `root` is the
    /// account root, every other parent column is a folder id.
    pub fn load() -> Vec<MediaEntryRef> {
        TSV.lines()
            .skip(1)
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| {
                let mut columns = line.split('\t');
                let entry_id = columns.next()?;
                let name = columns.next()?;
                let category = category_of(columns.next()?)?;
                let parent = columns.next()?;
                Some(MediaEntryRef {
                    width: (category == MediaCategory::Image).then_some(1920),
                    height: (category == MediaCategory::Image).then_some(1080),
                    entry_id: EntryId(entry_id.to_owned()),
                    entry_name: name.to_owned(),
                    category,
                    parent_id: (parent != "root").then(|| EntryId(parent.to_owned())),
                    size_bytes: None,
                    modified_at: None,
                })
            })
            .collect()
    }
}

impl Default for PlaybackFixture {
    fn default() -> Self {
        Self {
            entries: Self::load(),
        }
    }
}
