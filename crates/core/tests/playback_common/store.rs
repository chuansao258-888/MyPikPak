use mypikpak_domain::playback::{EntryId, MediaCategory, MediaEntryRef};

pub fn entry(id: &str, category: MediaCategory, parent: Option<&str>) -> MediaEntryRef {
    MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId(id.into()),
        entry_name: format!("name-{id}"),
        category,
        parent_id: parent.map(|value| EntryId(value.into())),
        size_bytes: None,
        modified_at: None,
    }
}
