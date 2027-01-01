//! Requests that look.

use mypikpak_domain::{
    control::{ControlRequest, FindSort},
    search::SearchFilter,
};

use super::Given;
use crate::args::commands::Kind;
use mypikpak_domain::control::ControlError;

// reuse-ignore: parses look-up arguments into the existing control request
pub(super) fn request(
    given: &Given<'_>,
    operands: &[String],
    first: &str,
) -> Result<ControlRequest, ControlError> {
    Ok(match given.spec.kind {
        Kind::AppStatus => ControlRequest::AppStatus,
        Kind::Quota => ControlRequest::Quota,
        Kind::Ls => ControlRequest::Ls {
            folder: operands
                .first()
                .map(|folder| given.item(folder))
                .transpose()?,
            limit: given.rows()?,
        },
        Kind::Info => ControlRequest::Info {
            item: given.item(first)?,
        },
        Kind::Search => ControlRequest::Search {
            text: first.to_owned(),
            filter: given.filter()?,
            limit: given.rows()?,
        },
        Kind::Find => ControlRequest::Find {
            folder: operands
                .first()
                .map(|folder| given.item(folder))
                .transpose()?,
            name: given.value("--name").map(str::to_owned),
            filter: given.filter()?,
            larger: given.size("--larger")?,
            smaller: given.size("--smaller")?,
            older: given.day("--older")?,
            newer: given.day("--newer")?,
            sort: given
                .one_of(
                    "--sort",
                    &[
                        ("size", FindSort::Size),
                        ("date", FindSort::Date),
                        ("name", FindSort::Name),
                    ],
                )?
                .unwrap_or(FindSort::Name),
            limit: given.rows()?,
        },
        Kind::Duplicates => ControlRequest::Duplicates {
            folder: operands
                .first()
                .map(|folder| given.item(folder))
                .transpose()?,
            larger: given.size("--larger")?,
            verify: given.has("--verify"),
            limit: given.rows()?,
        },
        Kind::History => ControlRequest::HistoryList {
            limit: given.rows()?,
        },
        _ => {
            return Err(super::usage("Nothing to send.", "See: mypikpak --help"));
        }
    })
}

impl Given<'_> {
    pub(super) fn filter(&self) -> Result<Option<SearchFilter>, ControlError> {
        self.one_of(
            "--type",
            &[
                ("starred", SearchFilter::Starred),
                ("audio", SearchFilter::Audio),
                ("image", SearchFilter::Image),
                ("video", SearchFilter::Video),
                ("folder", SearchFilter::Folder),
                ("shared", SearchFilter::Shared),
                ("uploaded", SearchFilter::Uploaded),
            ],
        )
    }
}
