use crate::drive::DriveEntry;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionNode {
    pub collection_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub item_count: u64,
    pub direct_item_count: u64,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionItem {
    pub entry_id: String,
    pub added_at_ms: i64,
    pub entry: Option<DriveEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionMembership {
    pub entry_id: String,
    pub collection_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedCollectionNode {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub sort_key: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedCollectionItem {
    pub collection_id: String,
    pub entry_id: String,
    pub added_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedCollectionSnapshot {
    pub root: DeletedCollectionNode,
    pub descendants: Vec<DeletedCollectionNode>,
    pub items: Vec<DeletedCollectionItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollectionDeletePreview {
    pub descendants: u64,
    pub distinct_items: u64,
}
