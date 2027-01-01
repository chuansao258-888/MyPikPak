//! Library, scrape and organize requests.

use mypikpak_domain::control::ControlRequest;

use super::{Given, TwoOperands, check_count, check_count_at_most, see, usage};
use crate::args::commands::Kind;
use mypikpak_domain::control::ControlError;

// reuse-ignore: parses library arguments into the existing control request
pub(super) fn request(
    given: &Given<'_>,
    args: &TwoOperands<'_>,
) -> Result<ControlRequest, ControlError> {
    let (operands, first, second) = (args.list, args.first, args.second);
    Ok(match given.spec.kind {
        Kind::LibraryRoots => ControlRequest::LibraryRoots,
        Kind::LibraryAdd => {
            check_count_at_most(
                operands.len(),
                mypikpak_core::library::LIBRARY_ROOT_BATCH_MAX,
            )?;
            ControlRequest::LibraryRootAdd {
                write: given.write(),
                folders: operands
                    .iter()
                    .map(|folder| given.item(folder))
                    .collect::<Result<_, _>>()?,
            }
        }
        Kind::LibraryRemove => ControlRequest::LibraryRootRemove {
            write: given.write(),
            folder: given.item(first)?,
            confirmed: given.has("--yes"),
        },
        Kind::LibraryWorks => ControlRequest::LibraryWorks {
            text: given.value("--text").map(str::to_owned),
            actor: given.value("--actor").map(str::to_owned),
            tag: given.value("--tag").map(str::to_owned),
            director: given.value("--director").map(str::to_owned),
            series: given.value("--series").map(str::to_owned),
            studio: given.value("--studio").map(str::to_owned),
            label: given.value("--label").map(str::to_owned),
            state: given.value("--state").map(str::to_owned),
            subtitle: given.one_of("--subtitle", &[("yes", true), ("no", false)])?,
            sort: given
                .one_of(
                    "--sort",
                    &[
                        ("added", "added"),
                        ("date", "date"),
                        ("code", "code"),
                        ("title", "title"),
                    ],
                )?
                .map(str::to_owned),
            limit: given.rows()?,
        },
        Kind::LibraryInfo => ControlRequest::LibraryInfo { work: work(first)? },
        Kind::LibraryNames => {
            let kind = first;
            if !matches!(
                kind,
                "actor" | "tag" | "director" | "series" | "studio" | "label"
            ) {
                return Err(usage(
                    format!("Not a name kind: {kind}"),
                    "Use actor, tag, director, series, studio or label.",
                ));
            }
            ControlRequest::LibraryNames {
                kind: kind.to_owned(),
                text: operands.get(1).cloned(),
                limit: given.rows()?,
            }
        }
        Kind::LibraryTag => {
            check_count_at_most(
                operands.len(),
                mypikpak_core::library::LIBRARY_TAG_WORKS_MAX,
            )?;
            let add = owned(given.values("--add"));
            let remove = owned(given.values("--remove"));
            if add.is_empty() && remove.is_empty() {
                return Err(usage(
                    "library tag needs --add or --remove.",
                    see(given.spec),
                ));
            }
            ControlRequest::LibraryTag {
                write: given.write(),
                works: operands
                    .iter()
                    .map(|work| work_item(work))
                    .collect::<Result<_, _>>()?,
                add,
                remove,
            }
        }
        Kind::LibraryTagRename => {
            if second.is_empty() {
                return Err(usage("Not a name: ", "A new name is not empty."));
            }
            ControlRequest::LibraryTagRename {
                write: given.write(),
                tag: first.to_owned(),
                name: second.to_owned(),
                confirmed: given.has("--yes"),
            }
        }
        Kind::LibraryCode => {
            let clear = given.has("--clear");
            if clear == operands.get(1).is_some() {
                return Err(usage(
                    "library code takes a code or --clear.",
                    see(given.spec),
                ));
            }
            ControlRequest::LibraryCode {
                write: given.write(),
                work: work(first)?,
                code: if clear { None } else { Some(second.to_owned()) },
            }
        }
        Kind::LibrarySync => ControlRequest::LibrarySync {
            write: given.write(),
        },
        Kind::LibraryScrape => {
            check_count(operands.len())?;
            ControlRequest::ScrapePreview {
                write: given.write(),
                works: operands
                    .iter()
                    .map(|work| work_item(work))
                    .collect::<Result<_, _>>()?,
                wait: given.wait(),
            }
        }
        Kind::LibraryScrapeResults => ControlRequest::ScrapeResults {
            job: operands.first().cloned(),
            limit: given.rows()?,
        },
        Kind::LibraryScrapeChoose => {
            if operands.len() != 3 {
                return Err(usage(
                    "library scrape-choose needs a job, a work and a candidate.",
                    see(given.spec),
                ));
            }
            ControlRequest::ScrapeChoose {
                write: given.write(),
                job: first.to_owned(),
                work: work(second)?,
                candidate: operands[2].clone(),
            }
        }
        Kind::LibraryScrapeApply => {
            check_count(operands.len().saturating_sub(1))?;
            ControlRequest::ScrapeApply {
                write: given.write(),
                job: first.to_owned(),
                works: operands
                    .iter()
                    .skip(1)
                    .map(|work| work_item(work))
                    .collect::<Result<_, _>>()?,
                overwrite_cover: given.has("--overwrite-cover"),
                subtitles: given.has("--subtitles"),
                confirmed: given.has("--yes"),
                wait: given.wait(),
            }
        }
        Kind::LibraryOrganize => {
            check_count_at_most(
                operands.len(),
                mypikpak_core::library::LIBRARY_ORGANIZE_MAX_PICKED,
            )?;
            let Some(folder) = given.value("--to") else {
                return Err(usage(
                    "library organize needs --to <folder>.",
                    see(given.spec),
                ));
            };
            ControlRequest::OrganizePlan {
                write: given.write(),
                works: operands
                    .iter()
                    .map(|work| work_item(work))
                    .collect::<Result<_, _>>()?,
                folder: given.item(folder)?,
                all_together: given.has("--all-together"),
            }
        }
        Kind::LibraryOrganizeRun => ControlRequest::OrganizeRun {
            write: given.write(),
            plan: first.to_owned(),
            rows: {
                let rows = owned(given.values("--rows"));
                if rows.is_empty() { None } else { Some(rows) }
            },
            confirmed: given.has("--yes"),
            wait: given.wait(),
        },
        Kind::LibraryOrganizeStatus => ControlRequest::OrganizeStatus,
        Kind::LibraryOrganizeStop => ControlRequest::OrganizeStop {
            write: given.write(),
        },
        Kind::LibraryOrganizeResume => ControlRequest::OrganizeResume {
            write: given.write(),
        },
        Kind::LibraryOrganizeUndo => ControlRequest::OrganizeUndo {
            write: given.write(),
            confirmed: given.has("--yes"),
            wait: given.wait(),
        },
        _ => {
            return Err(usage("Nothing to send.", "See: mypikpak --help"));
        }
    })
}

fn owned(values: Vec<&str>) -> Vec<String> {
    values.into_iter().map(str::to_owned).collect()
}

// reuse-ignore: a library work is a folder, an id or a code
fn work(typed: &str) -> Result<String, ControlError> {
    if typed.is_empty() {
        return Err(usage("Not a work.", "Write a folder, id:<id> or a code."));
    }
    Ok(typed.to_owned())
}

fn work_item(typed: &str) -> Result<String, ControlError> {
    work(typed)
}
