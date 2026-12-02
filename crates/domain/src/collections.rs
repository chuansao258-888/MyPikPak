use crate::drive::DriveEntry;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionNode {
    pub collection_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub item_count: u64,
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
