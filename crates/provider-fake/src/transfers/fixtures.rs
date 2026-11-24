use mypikpak_domain::drive::EntryCategory;

pub(super) const UPLOADS: &str = include_str!("../../../../specs/fixtures/transfers/uploads.tsv");
pub(super) const DOWNLOADS: &str =
    include_str!("../../../../specs/fixtures/transfers/downloads.tsv");
pub(super) const TREE: &str = include_str!("../../../../specs/fixtures/drive/entries.tsv");

fn category(value: &str) -> EntryCategory {
    match value {
        "folder" => EntryCategory::Folder,
        "video" => EntryCategory::Video,
        "image" => EntryCategory::Image,
        "audio" => EntryCategory::Audio,
        "doc" => EntryCategory::Doc,
        "archive" => EntryCategory::Archive,
        "other" => EntryCategory::Other,
        _ => panic!("invalid synthetic transfer category"),
    }
}

pub(super) struct DownloadRecord {
    pub(super) account: &'static str,
    pub(super) entry: &'static str,
    pub(super) name: &'static str,
    pub(super) category: EntryCategory,
    pub(super) total: u64,
    pub(super) identity: &'static str,
    pub(super) seed: u64,
}

pub(super) fn downloads() -> impl Iterator<Item = DownloadRecord> {
    DOWNLOADS.lines().map(|line| {
        let columns: Vec<_> = line.split('\t').collect();
        let [account, entry, name, kind, total, identity, seed] = columns[..] else {
            panic!("invalid synthetic download record");
        };
        DownloadRecord {
            account,
            entry,
            name,
            category: category(kind),
            total: total.parse().expect("synthetic download size"),
            identity,
            seed: seed.parse().expect("synthetic scenario seed"),
        }
    })
}

pub(super) struct TreeRecord {
    pub(super) account: &'static str,
    pub(super) parent: Option<&'static str>,
    pub(super) entry: &'static str,
    pub(super) name: &'static str,
    pub(super) category: EntryCategory,
    pub(super) modified_at: Option<&'static str>,
    pub(super) starred: bool,
}

pub(super) fn tree() -> impl Iterator<Item = TreeRecord> {
    TREE.lines().map(|line| {
        let columns: Vec<_> = line.split('\t').collect();
        let [account, parent, entry, name, kind, _size, time, starred] = columns[..] else {
            panic!("invalid synthetic drive record");
        };
        TreeRecord {
            account,
            parent: (parent != "__root__").then_some(parent),
            entry,
            name,
            category: category(kind),
            modified_at: (!time.is_empty()).then_some(time),
            starred: starred == "1",
        }
    })
}
