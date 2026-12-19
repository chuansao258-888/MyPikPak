use super::*;

pub fn record(id: &str, expiration: &ShareExpiration) -> ShareRecord {
    ShareRecord {
        id: ShareId(id.into()),
        name: "照片".into(),
        status: ShareStatus::Active,
        expiration_display_label: Some(expiration.display_label()),
        status_label: None,
        created_at: None,
        modified_at: None,
        size_bytes: None,
        view_count: None,
        save_count: None,
        follower_count: None,
        file_count: None,
        entry_kind: None,
    }
}

pub fn drive_item(id: &str, name: &str) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(id.into()),
        name: name.into(),
        kind: EntryKind::File,
        category: EntryCategory::Other,
        size_bytes: None,
        content_hash: None,
        modified_at: None,
        created_at: None,
        starred: false,
    }
}

pub fn result(id: &str, name: &str, outcome: MutationOutcome) -> BatchItemResult {
    BatchItemResult {
        entry_id: EntryId(id.into()),
        name: name.into(),
        outcome,
        final_name: None,
        code: None,
        receipt: None,
    }
}

pub fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).into()).collect()
}
pub fn preset_7() -> ShareExpiration {
    ShareExpiration::Preset {
        days: SharePresetDays::Seven,
    }
}
pub fn preset_14() -> ShareExpiration {
    ShareExpiration::Preset {
        days: SharePresetDays::Fourteen,
    }
}
pub fn preset_30() -> ShareExpiration {
    ShareExpiration::Preset {
        days: SharePresetDays::Thirty,
    }
}
pub fn custom_date(year: i32, month: u8, day: u8) -> ShareExpiration {
    ShareExpiration::Custom {
        date: CalendarDate::new(year, month, day),
    }
}
pub fn query() -> ShareListQuery {
    ShareListQuery {
        cursor: None,
        filter: ShareStatusFilter::All,
        sort: ShareSort::Created,
    }
}
