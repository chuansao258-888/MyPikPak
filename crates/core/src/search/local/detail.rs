use mypikpak_domain::{
    drive::{DriveAncestor, DriveEntryDetail, EntryId},
    error::DomainError,
    session::AccountScope,
    time::format_rfc3339_utc_ms,
};

use crate::search::{SearchService, local::rows::row_to_entry};

impl SearchService {
    pub(crate) fn local_detail(
        &self,
        account: &AccountScope,
        id: &EntryId,
    ) -> Result<Option<DriveEntryDetail>, DomainError> {
        let store = self.store_ref()?;
        let Some(row) = store.entry(account, &id.0)? else {
            return Ok(None);
        };
        let created_at = row.created_at_ms.map(format_rfc3339_utc_ms);
        let mut current = row.parent_id.clone();
        let entry = row_to_entry(row);
        let mut ancestors = Vec::new();
        let mut seen = std::collections::HashSet::from([id.0.clone()]);
        for _ in 0..32 {
            let Some(parent_id) = current.take() else {
                break;
            };
            if !seen.insert(parent_id.clone()) {
                break;
            }
            let Some(parent) = store.entry(account, &parent_id)? else {
                return Ok(None);
            };
            current = parent.parent_id.clone();
            ancestors.push(DriveAncestor {
                id: Some(EntryId(parent.entry_id)),
                name: parent.display_name,
            });
        }
        ancestors.reverse();
        ancestors.insert(
            0,
            DriveAncestor {
                id: None,
                name: "全部文件".into(),
            },
        );
        Ok(Some(DriveEntryDetail {
            entry,
            location_path: ancestors,
            created_at,
            folder_stats: None,
            add_source: None,
            source_link: None,
        }))
    }

    /// DRV-04 `localOnly` read: the local mirror's location path without the
    /// remote fill, so opening a folder from search never waits for network.
    pub fn local_detail_for_session(
        &self,
        expected_session_id: &str,
        entry_id: &str,
    ) -> Result<DriveEntryDetail, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(account.to_owned())
                })?;
        self.local_detail(&account, &EntryId(entry_id.to_string()))?
            .ok_or(DomainError::DriveNotFound)
    }
}
