#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    Actor,
    Series,
    Studio,
    Label,
    Director,
    Tag,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entity {
    pub entity_id: i64,
    pub kind: EntityKind,
    pub name: String,
    pub count: u64,
    pub avatar_entry_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FacetValue {
    pub entity_id: i64,
    pub name: String,
    pub count: u64,
    pub avatar_entry_id: Option<String>,
}
