use mypikpak_domain::drive::{BatchItemResult, EntryId, MutationOutcome};

pub(super) fn text(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}
pub(super) fn number(value: &str) -> Option<u64> {
    text(value).map(|number| number.parse().expect("invalid synthetic share number"))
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
