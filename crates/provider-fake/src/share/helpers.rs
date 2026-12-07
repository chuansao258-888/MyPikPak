use mypikpak_domain::drive::{BatchItemResult, EntryId, EntryKind, MutationOutcome};

pub(super) fn text(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}
pub(super) fn number(value: &str) -> Option<u64> {
    text(value).map(|number| number.parse().expect("invalid synthetic share number"))
}

/// The synthetic shares fixture carries only a name; names with a file
/// extension are files and the rest are folders, matching the preview data.
pub(super) fn kind_from_name(name: &str) -> EntryKind {
    let is_file = name
        .rsplit_once('.')
        .is_some_and(|(stem, extension)| !stem.is_empty() && !extension.is_empty());
    if is_file {
        EntryKind::File
    } else {
        EntryKind::Folder
    }
}

pub(super) fn result(id: &str, name: &str, code: Option<&str>) -> BatchItemResult {
    BatchItemResult {
        entry_id: EntryId(id.into()),
        name: name.into(),
        outcome: if code.is_some() {
            MutationOutcome::Failed
        } else {
            MutationOutcome::Succeeded
        },
        final_name: None,
        code: code.map(str::to_owned),
        receipt: None,
    }
}
