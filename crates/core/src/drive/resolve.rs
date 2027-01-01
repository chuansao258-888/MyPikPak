//! Resolve CLI addresses using the index and live drive listings.

use std::collections::HashMap;

use super::DriveService;
use crate::search::SearchService;
use mypikpak_domain::{
    drive::{DriveEntry, DriveListQuery, EntryId},
    error::DomainError,
};

/// One live listing per parent for a writing command (CLI-R9).
#[derive(Default)]
pub struct WriteFolderCache {
    folders: HashMap<Option<String>, Vec<DriveEntry>>,
}

pub enum ResolveError {
    InvalidAddress,
    NotFound { segment: String },
    Ambiguous { segment: String, ids: Vec<EntryId> },
    Service(DomainError),
}

// Names must not appear in Debug output (CLI-R15).
impl std::fmt::Debug for ResolveError {
    // reuse-ignore: Debug that omits path names (CLI-R15); capability.rs fmt is an unrelated Display helper
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidAddress => f.write_str("ResolveError::InvalidAddress"),
            Self::NotFound { .. } => f.write_str("ResolveError::NotFound"),
            Self::Ambiguous { ids, .. } => f.debug_struct("Ambiguous").field("ids", ids).finish(),
            Self::Service(error) => f.debug_tuple("Service").field(error).finish(),
        }
    }
}

impl From<DomainError> for ResolveError {
    fn from(error: DomainError) -> Self {
        Self::Service(error)
    }
}

/// Root has no provider entry; all other results contain the resolved entry.
#[derive(Debug)]
pub enum ResolvedPath {
    Root,
    Entry(DriveEntry),
}

pub struct PathResolver<'a> {
    pub drive: &'a DriveService,
    pub search: &'a SearchService,
}

impl PathResolver<'_> {
    // reuse-ignore: index-first CLI path resolve for reading commands; for_write lists every parent live
    pub async fn for_read(
        &self,
        session: &str,
        address: &str,
    ) -> Result<ResolvedPath, ResolveError> {
        self.resolve(session, address, false, None).await
    }

    // reuse-ignore: live CLI path resolve for writing commands; for_read may use the index first
    pub async fn for_write(
        &self,
        session: &str,
        address: &str,
    ) -> Result<ResolvedPath, ResolveError> {
        self.resolve(session, address, true, None).await
    }

    /// Same as [`Self::for_write`], listing each parent once through `cache`.
    // reuse-ignore: cached live CLI path resolve for one writing command; for_write lists without a cache
    pub async fn for_write_cached(
        &self,
        session: &str,
        address: &str,
        cache: &mut WriteFolderCache,
    ) -> Result<ResolvedPath, ResolveError> {
        self.resolve(session, address, true, Some(cache)).await
    }

    // reuse-ignore: walks CLI path segments over DriveService listings; ls::run lists one folder for the control reply
    async fn resolve(
        &self,
        session: &str,
        address: &str,
        write: bool,
        mut cache: Option<&mut WriteFolderCache>,
    ) -> Result<ResolvedPath, ResolveError> {
        if address.chars().any(char::is_control) {
            return Err(ResolveError::InvalidAddress);
        }
        if let Some(id) = address.strip_prefix("id:") {
            if id.is_empty() {
                return Err(ResolveError::InvalidAddress);
            }
            return Ok(ResolvedPath::Entry(
                self.drive
                    .get_entry(session, &EntryId(id.to_owned()))
                    .await?
                    .entry,
            ));
        }
        if address == "/" {
            return Ok(ResolvedPath::Root);
        }
        let segments = parse_drive_path(address).ok_or(ResolveError::InvalidAddress)?;
        if !write {
            let owned_segments: Vec<String> = segments
                .iter()
                .map(|segment| (*segment).to_owned())
                .collect();
            if let Some((ancestors, id)) = self
                .search
                .resolve_index_path(session, &owned_segments)
                .await
            {
                match self.drive.get_entry(session, &EntryId(id.clone())).await {
                    Ok(detail)
                        if detail.entry.id.0 == id
                            && detail.entry.name == segments[segments.len() - 1] =>
                    {
                        let actual_ancestors: Vec<_> = detail
                            .location_path
                            .iter()
                            .filter_map(|ancestor| {
                                ancestor.id.as_ref().map(|id| (id, &ancestor.name))
                            })
                            .collect();
                        if actual_ancestors.len() == ancestors.len()
                            && actual_ancestors
                                .iter()
                                .zip(ancestors.iter().zip(&segments))
                                .all(|((actual_id, actual_name), (expected_id, expected_name))| {
                                    actual_id.0 == *expected_id
                                        && actual_name.as_str() == *expected_name
                                })
                        {
                            return Ok(ResolvedPath::Entry(detail.entry));
                        }
                    }
                    Ok(_) | Err(DomainError::DriveNotFound) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        let mut parent: Option<EntryId> = None;
        let mut result = None;
        for segment in segments {
            let mut matches = Vec::new();
            if write {
                let listed = if let Some(cache) = cache.as_mut() {
                    let key = parent.as_ref().map(|id| id.0.clone());
                    if let Some(hit) = cache.folders.get(&key) {
                        hit.clone()
                    } else {
                        let listed = self
                            .drive
                            .list_folder_strict(session, parent.as_ref())
                            .await?;
                        cache.folders.insert(key, listed.clone());
                        listed
                    }
                } else {
                    self.drive
                        .list_folder_strict(session, parent.as_ref())
                        .await?
                };
                matches.extend(listed.into_iter().filter(|entry| entry.name == segment));
            } else {
                let mut query = DriveListQuery {
                    parent_id: parent,
                    ..Default::default()
                };
                loop {
                    let page = self.drive.list_directory(session, query.clone()).await?;
                    matches.extend(page.items.into_iter().filter(|entry| entry.name == segment));
                    query.cursor = page.next_cursor;
                    if query.cursor.is_none() {
                        break;
                    }
                }
            }
            if matches.is_empty() {
                return Err(ResolveError::NotFound {
                    segment: segment.to_owned(),
                });
            }
            if matches.len() > 1 {
                return Err(ResolveError::Ambiguous {
                    segment: segment.to_owned(),
                    ids: matches.into_iter().map(|entry| entry.id).collect(),
                });
            }
            let Some(entry) = matches.pop() else {
                return Err(ResolveError::InvalidAddress);
            };
            parent = Some(entry.id.clone());
            result = Some(entry);
        }
        result
            .map(ResolvedPath::Entry)
            .ok_or(ResolveError::InvalidAddress)
    }
}

/// Splits an absolute `/a/b/c` drive address into validated path segments.
pub fn parse_drive_path(address: &str) -> Option<Vec<&str>> {
    let path = address.strip_prefix('/')?;
    let segments: Vec<&str> = path.split('/').collect();
    if segments
        .iter()
        .any(|segment| segment.is_empty() || *segment == "." || *segment == "..")
    {
        return None;
    }
    Some(segments)
}
