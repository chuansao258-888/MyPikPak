//! Full-listing observations used to reconcile uncertain share mutations.

use std::collections::HashSet;

use mypikpak_domain::{
    drive::{DriveEntry, DriveListQuery, EntryId},
    error::DomainError,
    session::AccountScope,
    share::{ShareListQuery, ShareRecord},
};

use crate::share::{ports::ShareRemote, views::OBSERVATION_MAX_PAGES};

use crate::share::service::ShareService;

impl ShareService {
    pub(in crate::share) async fn observe_shares(
        &self,
        session: &str,
        epoch: u64,
        account: &AccountScope,
        remote: &dyn ShareRemote,
    ) -> Result<Option<Vec<ShareRecord>>, DomainError> {
        let mut query = ShareListQuery {
            cursor: None,
            filter: Default::default(),
            sort: Default::default(),
        };
        let mut seen = HashSet::new();
        let mut records = Vec::new();
        let mut ids = HashSet::new();
        for _ in 0..OBSERVATION_MAX_PAGES {
            self.scoped(session, Some(epoch), |_, _, _| Ok(()))?;
            let page = remote.list(account, &query).await;
            self.scoped(session, Some(epoch), |_, _, _| Ok(()))?;
            let Ok(page) = page else {
                return Ok(None);
            };
            for record in page.items {
                if !ids.insert(record.id.clone()) {
                    return Ok(None);
                }
                records.push(record);
            }
            match page.next_cursor {
                Some(cursor)
                    if !cursor.trim().is_empty()
                        && cursor.len() <= 4096
                        && seen.insert(cursor.clone()) =>
                {
                    query.cursor = Some(cursor)
                }
                None => return Ok(Some(records)),
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    pub(in crate::share) async fn observe_target(
        &self,
        session: &str,
        epoch: u64,
        target: Option<EntryId>,
    ) -> Result<Option<Vec<DriveEntry>>, DomainError> {
        let mut query = DriveListQuery {
            parent_id: target,
            ..Default::default()
        };
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        for _ in 0..OBSERVATION_MAX_PAGES {
            self.scoped(session, Some(epoch), |_, _, _| Ok(()))?;
            let page = self.drive.list_directory(session, query.clone()).await;
            self.scoped(session, Some(epoch), |_, _, _| Ok(()))?;
            let Ok(page) = page else {
                return Ok(None);
            };
            entries.extend(page.items);
            match page.next_cursor {
                Some(cursor) if seen.insert(cursor.clone()) => query.cursor = Some(cursor),
                None => return Ok(Some(entries)),
                _ => return Ok(None),
            }
        }
        Ok(None)
    }
}
