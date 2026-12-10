use std::collections::HashSet;

use mypikpak_domain::{error::DomainError, time::parse_rfc3339_utc_ms};

use crate::search::{
    SearchService,
    builder::BuildRun,
    fold::fold_name,
    ports::{IndexPatch, IndexedEntry},
    query::error_code,
    track_max_sync_time,
};

impl SearchService {
    pub(super) async fn run_resume_catchup(
        &self,
        build: &BuildRun,
        initial_sync_time: &str,
    ) -> Result<(Vec<IndexPatch>, Option<String>), &'static str> {
        let mut page_token: Option<String> = None;
        let mut seen: HashSet<Option<String>> = HashSet::new();
        let mut patches: Vec<IndexPatch> = Vec::new();
        // D9c (S9): the catch-up tracks the MAX page sync_time (PR-1), never
        // the first page's.
        let mut max_sync_time: Option<(i64, String)> = None;

        loop {
            if self.is_fenced(build) {
                return Err("cancelled");
            }
            self.session
                .with_committed_account(&build.session_id, Some(build.epoch), |_, live| {
                    (live == &build.account)
                        .then_some(())
                        .ok_or(DomainError::SessionChanged)
                })
                .map_err(|_| "session_changed")?;
            if !seen.insert(page_token.clone()) {
                return Err("duplicate_cursor");
            }
            let page = match build
                .source
                .list_changes_since(&build.account, initial_sync_time, page_token.as_deref())
                .await
            {
                Ok(page) => page,
                Err(DomainError::UnsupportedCapability) if page_token.is_none() => {
                    return Ok((Vec::new(), None));
                }
                Err(error) => return Err(error_code(&error)),
            };
            track_max_sync_time(&mut max_sync_time, page.sync_time.as_deref());
            for item in page.items {
                if item.trashed {
                    patches.push(IndexPatch::Delete(item.entry.id.0));
                } else {
                    patches.push(IndexPatch::Upsert(IndexedEntry {
                        width: item.entry.width,
                        height: item.entry.height,
                        entry_id: item.entry.id.0,
                        parent_id: item.parent_id.map(|id| id.0),
                        display_name: item.entry.name.clone(),
                        folded_name: fold_name(&item.entry.name),
                        entry_kind: item.entry.kind,
                        category: item.entry.category,
                        size_bytes: item.entry.size_bytes,
                        content_hash: item.entry.content_hash.clone(),
                        modified_at_ms: parse_rfc3339_utc_ms(item.entry.modified_at.as_deref()),
                        created_at_ms: parse_rfc3339_utc_ms(item.created_at.as_deref()),
                        starred: item.entry.starred,
                        shared: Some(item.shared),
                        uploaded: Some(item.uploaded),
                    }));
                }
            }
            let Some(next) = page.next_token else {
                break;
            };
            if seen.contains(&Some(next.clone())) {
                return Err("duplicate_cursor");
            }
            page_token = Some(next);
        }

        Ok((patches, max_sync_time.map(|(_, s)| s)))
    }
}
