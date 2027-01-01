//! Drive, trash, star and archive requests.

use mypikpak_domain::control::{ControlError, ControlRequest, RenamePair};

use super::{Given, TwoOperands, check_count, check_count_at_most, usage};
use crate::args::commands::Kind;

// reuse-ignore: parses drive arguments into the existing control request
pub(super) fn request(
    given: &Given<'_>,
    args: &TwoOperands<'_>,
) -> Result<ControlRequest, ControlError> {
    Ok(match given.spec.kind {
        Kind::Mkdir => {
            if !args.first.starts_with('/') {
                return Err(usage(
                    format!("Not a path of the drive: {}", args.first),
                    "Write /A/B.",
                ));
            }
            ControlRequest::Mkdir {
                write: given.write(),
                path: args.first.to_owned(),
                parents: given.has("--parents"),
            }
        }
        Kind::Mv | Kind::Cp => {
            let (items, folder) = sources_and_folder(given, args.list)?;
            if given.spec.kind == Kind::Mv {
                ControlRequest::Mv {
                    write: given.write(),
                    items,
                    folder,
                }
            } else {
                ControlRequest::Cp {
                    write: given.write(),
                    items,
                    folder,
                }
            }
        }
        Kind::Rename if given.has("--from") => ControlRequest::RenameMany {
            write: given.write(),
            pairs: Vec::<RenamePair>::new(),
        },
        Kind::Rename => {
            if args.second.is_empty() || args.second.contains('/') {
                return Err(usage(
                    format!("Not a name: {}", args.second),
                    "A new name is not empty and has no /.",
                ));
            }
            ControlRequest::Rename {
                write: given.write(),
                item: given.item(args.first)?,
                name: args.second.to_owned(),
            }
        }
        Kind::Rm => ControlRequest::Rm {
            write: given.write(),
            items: items_or_from(given, args.list)?,
            confirmed: given.has("--yes"),
        },
        Kind::TrashList => ControlRequest::TrashList {
            limit: given.rows()?,
        },
        Kind::TrashRestore => {
            check_count(args.list.len())?;
            ControlRequest::TrashRestore {
                write: given.write(),
                ids: super::ids(args.list),
            }
        }
        Kind::Star | Kind::Unstar => {
            check_count_at_most(args.list.len(), mypikpak_core::drive::WRITE_BATCH_MAX)?;
            ControlRequest::Star {
                write: given.write(),
                items: given.items(args.list)?,
                starred: given.spec.kind == Kind::Star,
            }
        }
        Kind::ArchiveList => ControlRequest::ArchiveList {
            archive: given.item(args.first)?,
            inner: args.list.get(1).cloned(),
            password: None,
            limit: given.rows()?,
        },
        Kind::ArchiveStatus => ControlRequest::ArchiveStatus {
            operation: args.first.to_owned(),
        },
        Kind::ArchiveUnpack => ControlRequest::Unpack {
            write: given.write(),
            archive: given.item(args.first)?,
            folder: given
                .value("--to")
                .map(|folder| given.item(folder))
                .transpose()?,
            inner: given
                .values("--only")
                .into_iter()
                .map(str::to_owned)
                .collect(),
            password: None,
            wait: given.wait(),
        },
        _ => {
            return Err(usage("Nothing to send.", "See: mypikpak --help"));
        }
    })
}

fn sources_and_folder(
    given: &Given<'_>,
    operands: &[String],
) -> Result<(Vec<String>, String), ControlError> {
    if given.has("--from") {
        let folder = given.item(operands.first().map(String::as_str).unwrap_or_default())?;
        return Ok((Vec::new(), folder));
    }
    let mut items = given.items(operands)?;
    let folder = items.pop().unwrap_or_default();
    check_count(items.len())?;
    Ok((items, folder))
}

fn items_or_from(given: &Given<'_>, operands: &[String]) -> Result<Vec<String>, ControlError> {
    if given.has("--from") {
        return Ok(Vec::new());
    }
    check_count(operands.len())?;
    given.items(operands)
}
