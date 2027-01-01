//! Collection and share requests.

use mypikpak_domain::control::{ControlError, ControlRequest};

use super::{Given, TwoOperands, check_count, check_count_at_most, see, usage, when};
use crate::args::commands::Kind;

// reuse-ignore: parses collection and share arguments into the existing control request
pub(super) fn request(
    given: &Given<'_>,
    args: &TwoOperands<'_>,
) -> Result<ControlRequest, ControlError> {
    Ok(match given.spec.kind {
        Kind::CollectionsList => ControlRequest::CollectionsList,
        Kind::CollectionsShow => ControlRequest::CollectionItems {
            collection: collection(args.first)?,
            below: given.has("--below"),
            limit: given.rows()?,
        },
        Kind::CollectionsCreate => ControlRequest::CollectionCreate {
            write: given.write(),
            name: args.first.to_owned(),
            parent: given.value("--in").map(collection).transpose()?,
        },
        Kind::CollectionsRename => ControlRequest::CollectionRename {
            write: given.write(),
            collection: collection(args.first)?,
            name: args.second.to_owned(),
        },
        Kind::CollectionsMove => ControlRequest::CollectionMove {
            write: given.write(),
            collection: collection(args.first)?,
            parent: given.value("--in").map(collection).transpose()?,
        },
        Kind::CollectionsAdd | Kind::CollectionsRemove => {
            if args.list.len() < 2 {
                return Err(usage(
                    format!("{} needs a collection and an item.", given.spec.name),
                    see(given.spec),
                ));
            }
            check_count(args.list.len() - 1)?;
            let items = given.items(&args.list[1..])?;
            if given.spec.kind == Kind::CollectionsAdd {
                ControlRequest::CollectionAdd {
                    write: given.write(),
                    collection: collection(args.first)?,
                    items,
                }
            } else {
                ControlRequest::CollectionRemove {
                    write: given.write(),
                    collection: collection(args.first)?,
                    items,
                }
            }
        }
        Kind::SharesList => ControlRequest::SharesList {
            limit: given.rows()?,
        },
        Kind::SharesInfo => ControlRequest::ShareInfo {
            share: args.first.to_owned(),
        },
        Kind::SharesCreate => {
            check_count_at_most(args.list.len(), mypikpak_core::share::SHARE_BATCH_MAX)?;
            if given.has("--days") && given.has("--until") {
                return Err(usage(
                    "--days and --until cannot be used together.",
                    see(given.spec),
                ));
            }
            let until = given
                .value("--until")
                .map(|date| {
                    if when::parse_day(date).is_some() {
                        Ok(date.to_owned())
                    } else {
                        Err(usage(
                            "--until needs a date as 2027-03-01.",
                            see(given.spec),
                        ))
                    }
                })
                .transpose()?;
            ControlRequest::ShareCreate {
                write: given.write(),
                items: given.items(args.list)?,
                days: given.days()?,
                until,
                password: given.has("--password"),
                confirmed: given.has("--yes"),
            }
        }
        Kind::SharesView => ControlRequest::ShareView {
            link: args.first.to_owned(),
            passcode: None,
            folder: args.list.get(1).cloned(),
            limit: given.rows()?,
        },
        Kind::SharesSave => {
            check_count(args.list.len().saturating_sub(1))?;
            ControlRequest::ShareSave {
                write: given.write(),
                link: args.first.to_owned(),
                passcode: None,
                ids: args.list.iter().skip(1).cloned().collect(),
                folder: given
                    .value("--to")
                    .map(|folder| given.item(folder))
                    .transpose()?,
            }
        }
        _ => {
            return Err(usage("Nothing to send.", "See: mypikpak --help"));
        }
    })
}

fn collection(typed: &str) -> Result<String, ControlError> {
    if typed.is_empty() {
        return Err(usage("Not a collection.", "Write A/B or id:<id>."));
    }
    Ok(typed.to_owned())
}

impl Given<'_> {
    fn days(&self) -> Result<Option<u32>, ControlError> {
        let Some(typed) = self.value("--days") else {
            return Ok(None);
        };
        match typed {
            "7" | "14" | "30" => Ok(typed.parse().ok()),
            _ => Err(usage(
                format!("--days does not know {typed}."),
                "Use --days 7, 14 or 30.",
            )),
        }
    }
}
