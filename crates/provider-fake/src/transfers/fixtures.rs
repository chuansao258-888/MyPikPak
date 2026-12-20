use mypikpak_domain::drive::EntryCategory;

use crate::rows;

pub(super) const UPLOADS: &str = include_str!("../../../../specs/fixtures/transfers/uploads.tsv");
pub(super) const DOWNLOADS: &str =
    include_str!("../../../../specs/fixtures/transfers/downloads.tsv");
pub(super) const TREE: &str = include_str!("../../../../specs/fixtures/drive/entries.tsv");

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
    DOWNLOADS.lines().filter_map(|line| {
        let columns: Vec<_> = line.split('\t').collect();
        let [account, entry, name, kind, total, identity, seed] = columns[..] else {
            return None;
        };
        Some(DownloadRecord {
            account,
            entry,
            name,
            category: rows::category(kind)?,
            total: total.parse().ok()?,
            identity,
            seed: seed.parse().ok()?,
        })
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
    TREE.lines().filter_map(|line| {
        let columns: Vec<_> = line.split('\t').collect();
        let [account, parent, entry, name, kind, _size, time, starred] = columns[..] else {
            return None;
        };
        Some(TreeRecord {
            account,
            parent: (parent != "__root__").then_some(parent),
            entry,
            name,
            category: rows::category(kind)?,
            modified_at: (!time.is_empty()).then_some(time),
            starred: starred == "1",
        })
    })
}
