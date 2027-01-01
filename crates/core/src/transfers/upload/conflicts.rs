//! CLI-R14: upload name conflict checks against a live target folder listing.
//! Nothing is ever overwritten; two local items with the same name (ignoring
//! case) are judged in the same pass as the remote names.

use std::collections::HashSet;

use mypikpak_domain::{
    control::OnConflict,
    drive::{DriveEntry, EntryId},
    error::DomainError,
};

use crate::drive::DriveService;

/// Outcome for one local item in the submitted order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictDecision {
    Upload { index: usize, name: String },
    Skip { index: usize, name: String },
}

/// Complete conflict resolution plan for one upload command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictPlan {
    pub decisions: Vec<ConflictDecision>,
    /// Original names that collided with the target or an earlier local item.
    pub conflicts: Vec<String>,
}

/// Error returned when a target folder listing fails or `OnConflict::Fail`
/// rejects the upload because at least one name is taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetConflictError {
    ListingFailed(DomainError),
    Conflict(Vec<String>),
}

/// Reads the target folder live with `DriveService::list_folder_strict` and
/// resolves conflicts for `local_names`. If the live read fails, nothing is
/// uploaded (CLI-R14).
pub async fn check_target_conflicts(
    drive: &DriveService,
    session_id: &str,
    folder: Option<&EntryId>,
    local_names: &[String],
    mode: OnConflict,
) -> Result<ConflictPlan, TargetConflictError> {
    let entries: Vec<DriveEntry> = drive
        .list_folder_strict(session_id, folder)
        .await
        .map_err(TargetConflictError::ListingFailed)?;
    let existing: Vec<String> = entries.into_iter().map(|entry| entry.name).collect();
    resolve_conflicts(local_names, &existing, mode).map_err(TargetConflictError::Conflict)
}

/// Resolves `local_names` against `existing_names` without regard to case.
/// Two local items with the same folded name collide even when the target
/// folder does not contain that name yet.
pub fn resolve_conflicts(
    local_names: &[String],
    existing_names: &[String],
    mode: OnConflict,
) -> Result<ConflictPlan, Vec<String>> {
    let mut taken: HashSet<String> = existing_names.iter().map(|name| fold_name(name)).collect();
    let mut decisions = Vec::with_capacity(local_names.len());
    let mut conflicts = Vec::new();

    for (index, name) in local_names.iter().enumerate() {
        let folded = fold_name(name);
        if !taken.contains(&folded) {
            taken.insert(folded);
            decisions.push(ConflictDecision::Upload {
                index,
                name: name.clone(),
            });
            continue;
        }

        conflicts.push(name.clone());
        match mode {
            OnConflict::Fail => {
                // Collect every colliding name before returning so the caller
                // can report the full list.
            }
            OnConflict::Skip => {
                decisions.push(ConflictDecision::Skip {
                    index,
                    name: name.clone(),
                });
            }
            OnConflict::KeepBoth => {
                let candidate = next_free_name(name, &taken);
                taken.insert(fold_name(&candidate));
                decisions.push(ConflictDecision::Upload {
                    index,
                    name: candidate,
                });
            }
        }
    }

    if mode == OnConflict::Fail && !conflicts.is_empty() {
        return Err(conflicts);
    }

    Ok(ConflictPlan {
        decisions,
        conflicts,
    })
}

/// Picks the first free `"{stem} ({n}){ext}"` name starting at `n = 2`,
/// matching the case-insensitive rule used against `taken`.
pub fn next_free_name(original: &str, taken: &HashSet<String>) -> String {
    let (stem, ext) = split_stem_ext(original);
    let mut n: u64 = 2;
    loop {
        let candidate = if ext.is_empty() {
            format!("{stem} ({n})")
        } else {
            format!("{stem} ({n}){ext}")
        };
        if !taken.contains(&fold_name(&candidate)) {
            return candidate;
        }
        n = n.saturating_add(1);
    }
}

fn split_stem_ext(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => {
            (&name[..stem.len()], &name[stem.len()..])
        }
        _ => (name, ""),
    }
}

fn fold_name(name: &str) -> String {
    name.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_r14_skip_and_keep_both_never_overwrite() {
        let local = vec!["movie.mkv".to_owned(), "other.mkv".to_owned()];
        let existing = vec!["Movie.MKV".to_owned(), "movie (2).mkv".to_owned()];

        let skipped = resolve_conflicts(&local, &existing, OnConflict::Skip).unwrap();
        assert_eq!(skipped.conflicts, vec!["movie.mkv".to_owned()]);
        assert_eq!(
            skipped.decisions,
            vec![
                ConflictDecision::Skip {
                    index: 0,
                    name: "movie.mkv".to_owned(),
                },
                ConflictDecision::Upload {
                    index: 1,
                    name: "other.mkv".to_owned(),
                },
            ]
        );

        let kept = resolve_conflicts(&local, &existing, OnConflict::KeepBoth).unwrap();
        assert_eq!(kept.conflicts, vec!["movie.mkv".to_owned()]);
        assert_eq!(
            kept.decisions,
            vec![
                ConflictDecision::Upload {
                    index: 0,
                    name: "movie (3).mkv".to_owned(),
                },
                ConflictDecision::Upload {
                    index: 1,
                    name: "other.mkv".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn cli_r14_two_local_files_of_one_name_are_judged() {
        let local = vec![
            "Note.txt".to_owned(),
            "note.TXT".to_owned(),
            "NOTE.txt".to_owned(),
        ];

        let failed = resolve_conflicts(&local, &[], OnConflict::Fail).unwrap_err();
        assert_eq!(failed, vec!["note.TXT".to_owned(), "NOTE.txt".to_owned()]);

        let skipped = resolve_conflicts(&local, &[], OnConflict::Skip).unwrap();
        assert_eq!(
            skipped.decisions,
            vec![
                ConflictDecision::Upload {
                    index: 0,
                    name: "Note.txt".to_owned(),
                },
                ConflictDecision::Skip {
                    index: 1,
                    name: "note.TXT".to_owned(),
                },
                ConflictDecision::Skip {
                    index: 2,
                    name: "NOTE.txt".to_owned(),
                },
            ]
        );

        let kept = resolve_conflicts(&local, &[], OnConflict::KeepBoth).unwrap();
        assert_eq!(
            kept.decisions,
            vec![
                ConflictDecision::Upload {
                    index: 0,
                    name: "Note.txt".to_owned(),
                },
                ConflictDecision::Upload {
                    index: 1,
                    name: "note (2).TXT".to_owned(),
                },
                ConflictDecision::Upload {
                    index: 2,
                    name: "NOTE (3).txt".to_owned(),
                },
            ]
        );
    }
}
