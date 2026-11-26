//! Archive entry listing with path sanitisation.

use mypikpak_domain::error::DomainError;

use crate::cloud::{
    ports::{self, ArchivePage},
    state::{safe_entry_path, valid_token},
};

use crate::cloud::service::CloudService;

use crate::cloud::views::{ARCHIVE_LIST_OPERATION, ArchiveListInput, ArchiveListing};

impl CloudService {
    pub async fn list_entries(
        &self,
        expected: &str,
        input: ArchiveListInput,
    ) -> Result<ArchiveListing, DomainError> {
        if !valid_token(&input.archive_file_id)
            || input.archive_file_id.len() > 256
            || input
                .cursor
                .as_ref()
                .is_some_and(|value| !valid_token(value) || value.len() > 512)
            || (!input.inner_path.is_empty() && safe_entry_path(&input.inner_path).is_none())
        {
            return Err(DomainError::InvalidInput);
        }
        let epoch = self.require_archive(expected, ARCHIVE_LIST_OPERATION)?;
        let remote = self.archive_remote()?;
        let account = self.account(expected, epoch)?;
        self.fence(expected, epoch)?;
        let page: ArchivePage = remote
            .list_entries(
                &account,
                ports::ArchiveListRequest {
                    archive_file_id: input.archive_file_id,
                    inner_path: input.inner_path,
                    cursor: input.cursor,
                    password: input.password,
                },
            )
            .await?;
        self.fence(expected, epoch)?;
        // Malicious entry paths never reach the UI.
        let entries = page
            .entries
            .into_iter()
            .filter_map(|mut entry| {
                entry.path = safe_entry_path(&entry.path)?;
                Some(entry)
            })
            .collect();
        Ok(ArchiveListing {
            archive_name: page.archive_name,
            encrypted: page.encrypted,
            uses_default_destination: page.uses_default_destination,
            entries,
            next_cursor: page.next_cursor,
        })
    }
}
