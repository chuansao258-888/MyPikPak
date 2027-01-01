//! Upload, download, transfers, offline tasks and subtitles.

use mypikpak_domain::{
    cloud::CloudTaskState,
    control::{ControlRequest, OnConflict, TransferSelection},
};

use super::{Given, check_count, ids, see, usage};
use crate::args::commands::Kind;
use mypikpak_domain::control::ControlError;

// reuse-ignore: parses queue arguments into the existing control request
pub(super) fn request(
    given: &Given<'_>,
    operands: &[String],
    first: &str,
) -> Result<ControlRequest, ControlError> {
    Ok(match given.spec.kind {
        Kind::Upload => {
            check_count(operands.len())?;
            let Some(folder) = given.value("--to") else {
                return Err(usage("upload needs --to <folder>.", see(given.spec)));
            };
            ControlRequest::Upload {
                write: given.write(),
                local_paths: operands
                    .iter()
                    .map(|path| given.local(path))
                    .collect::<Result<_, _>>()?,
                folder: given.item(folder)?,
                on_conflict: given
                    .one_of(
                        "--on-conflict",
                        &[
                            ("skip", OnConflict::Skip),
                            ("keep-both", OnConflict::KeepBoth),
                            ("fail", OnConflict::Fail),
                        ],
                    )?
                    .unwrap_or_default(),
                wait: given.wait(),
            }
        }
        Kind::Download => ControlRequest::Download {
            write: given.write(),
            items: if given.has("--from") {
                Vec::new()
            } else {
                check_count(operands.len())?;
                given.items(operands)?
            },
            local_folder: given
                .value("--to")
                .map(|dir| given.local(dir))
                .transpose()?,
            wait: given.wait(),
        },
        Kind::TransfersList => ControlRequest::TransfersList {
            state: given
                .one_of(
                    "--state",
                    &[
                        ("waiting", "waiting"),
                        ("running", "running"),
                        ("paused", "paused"),
                        ("failed", "failed"),
                        ("completed", "completed"),
                        ("open", "open"),
                    ],
                )?
                .map(str::to_owned),
            limit: given.rows()?,
        },
        Kind::TransfersPause => ControlRequest::TransfersPause {
            write: given.write(),
            transfers: transfers(given, operands)?,
        },
        Kind::TransfersResume => ControlRequest::TransfersResume {
            write: given.write(),
            transfers: transfers(given, operands)?,
        },
        Kind::TransfersCancel => ControlRequest::TransfersCancel {
            write: given.write(),
            transfers: transfers(given, operands)?,
            confirmed: given.has("--yes"),
        },
        Kind::Add => {
            check_count(operands.len())?;
            ControlRequest::Add {
                write: given.write(),
                links: operands
                    .iter()
                    .filter(|link| *link != "-")
                    .cloned()
                    .collect(),
                folder: given.value("--to").map(|to| given.item(to)).transpose()?,
                wait: given.wait(),
            }
        }
        Kind::TasksList => ControlRequest::TasksList {
            state: given.one_of(
                "--state",
                &[
                    ("queued", CloudTaskState::Queued),
                    ("running", CloudTaskState::Running),
                    ("paused", CloudTaskState::Paused),
                    ("completed", CloudTaskState::Completed),
                    ("failed", CloudTaskState::Failed),
                    ("removed", CloudTaskState::Removed),
                    ("outcome_unknown", CloudTaskState::OutcomeUnknown),
                ],
            )?,
            limit: given.rows()?,
        },
        Kind::Subtitle => ControlRequest::Subtitle {
            write: given.write(),
            video: given.item(first)?,
            to_lang: given.value("--to-lang").unwrap_or("zh").to_owned(),
            from_lang: given.value("--from-lang").map(str::to_owned),
            wait: given.wait(),
        },
        _ => {
            return Err(usage("Nothing to send.", "See: mypikpak --help"));
        }
    })
}

fn transfers(given: &Given<'_>, operands: &[String]) -> Result<TransferSelection, ControlError> {
    if given.has("--all") {
        return Ok(TransferSelection::All);
    }
    check_count(operands.len())?;
    Ok(TransferSelection::Ids(ids(operands)))
}
