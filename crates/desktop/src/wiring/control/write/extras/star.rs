//! CLI-R18 `star` / `unstar` command.

use std::collections::HashMap;

use mypikpak_core::drive::{WRITE_BATCH_MAX, resolve::ResolvedPath};
use mypikpak_domain::{
    control::{ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRow, ItemRow},
    drive::{EntryId, MutationOutcome},
};

use super::ExtrasContext;
use crate::wiring::control::{
    areas::Call,
    errors::{fixed_error, to_control_error},
    read::{EventSink, emit_rows_in_chunks, resolve_error_to_control},
};

// reuse-ignore: CLI control handler/adapter for run_star; distinct from run_duplicates
pub(super) async fn run_star(
    ctx: &dyn ExtrasContext,
    call: &Call<'_>,
    request_id: &str,
    dry_run: bool,
    items: &[String],
    starred: bool,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    if items.is_empty() {
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Usage,
                "At least one item is required.",
                "Pass one or more item paths or ids.",
            )),
            0,
        );
    }
    // B1: enforce the service's WRITE_BATCH_MAX (128) before doing anything.
    if items.len() > WRITE_BATCH_MAX {
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Usage,
                format!("At most {WRITE_BATCH_MAX} items can be changed at once."),
                "Split the items into smaller batches.",
            )),
            0,
        );
    }

    let mut resolved: Vec<(String, EntryId)> = Vec::with_capacity(items.len());
    let mut rows: Vec<ControlRow> = Vec::with_capacity(items.len());
    let mut had_failure = false;

    for raw in items {
        match ctx.resolve_for_write(call.session_id, raw).await {
            Ok(ResolvedPath::Entry(entry)) => resolved.push((raw.clone(), entry.id)),
            Ok(ResolvedPath::Root) => {
                had_failure = true;
                rows.push(ControlRow::Item(ItemRow {
                    item: raw.clone(),
                    code: Some(ControlErrorCode::Usage),
                    message: Some("The root folder cannot be starred.".to_owned()),
                }));
            }
            Err(error) => {
                had_failure = true;
                let ctrl = resolve_error_to_control(error);
                rows.push(ControlRow::Item(ItemRow {
                    item: raw.clone(),
                    code: Some(ctrl.code),
                    message: Some(ctrl.message),
                }));
            }
        }
    }

    if dry_run {
        let label = if starred {
            "would star"
        } else {
            "would unstar"
        };
        for (raw, _) in &resolved {
            rows.push(ControlRow::Item(ItemRow {
                item: raw.clone(),
                code: None,
                message: Some(label.to_owned()),
            }));
        }
        let emitted = emit_rows_in_chunks(rows, sink).await;
        if had_failure {
            return (
                ControlOutcome::Error(fixed_error(ControlErrorCode::PartFailed)),
                emitted,
            );
        }
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: emitted,
                dry_run: true,
            }),
            emitted,
        );
    }

    if !resolved.is_empty() {
        let raw_by_id: HashMap<String, String> = resolved
            .iter()
            .map(|(raw, id)| (id.0.clone(), raw.clone()))
            .collect();
        let ids: Vec<EntryId> = resolved.into_iter().map(|(_, id)| id).collect();
        let results = match ctx
            .set_starred(call.session_id, request_id, ids, starred)
            .await
        {
            Ok(results) => results,
            Err(error) => {
                let emitted = emit_rows_in_chunks(rows, sink).await;
                return (ControlOutcome::Error(to_control_error(error)), emitted);
            }
        };
        for item in results {
            let label = raw_by_id
                .get(&item.entry_id.0)
                .cloned()
                .unwrap_or_else(|| item.entry_id.0.clone());
            match item.outcome {
                MutationOutcome::Succeeded => rows.push(ControlRow::Item(ItemRow {
                    item: label,
                    code: None,
                    message: None,
                })),
                MutationOutcome::Unknown => {
                    had_failure = true;
                    let message = item.receipt.as_ref().map_or_else(
                        || "Outcome is unknown; check the item before trying again.".to_owned(),
                        |receipt| {
                            format!(
                                "Outcome is unknown (receipt {}). Check the item.",
                                receipt.0
                            )
                        },
                    );
                    rows.push(ControlRow::Item(ItemRow {
                        item: label,
                        code: Some(ControlErrorCode::OutcomeUnknown),
                        message: Some(message),
                    }));
                }
                MutationOutcome::Failed => {
                    had_failure = true;
                    rows.push(ControlRow::Item(ItemRow {
                        item: label,
                        code: Some(ControlErrorCode::Failed),
                        message: item.code,
                    }));
                }
            }
        }
    }

    let emitted = emit_rows_in_chunks(rows, sink).await;
    if had_failure {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::PartFailed)),
            emitted,
        );
    }
    (
        ControlOutcome::Data(ControlData::Written {
            rows: emitted,
            dry_run: false,
        }),
        emitted,
    )
}
