use super::LibraryService;
use mypikpak_domain::{
    error::DomainError,
    library::{TagDeleteResult, TagEditResult, TagRenameResult},
};

impl LibraryService {
    pub fn tags_edit(
        &self,
        expected: &str,
        request_id: &str,
        folder_ids: &[String],
        add: &[String],
        remove: &[i64],
    ) -> Result<TagEditResult, DomainError> {
        if request_id.trim().is_empty()
            || request_id.len() > 128
            || folder_ids.is_empty()
            || folder_ids.len() > crate::limits::LIBRARY_TAG_WORKS_MAX
            || add.len() > 200
            || remove.len() > 500
            || remove.iter().any(|id| *id <= 0)
        {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let result =
            self.store
                .tags_edit(&account, folder_ids, add, remove, self.store.now_ms())?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }

    pub fn tag_rename(
        &self,
        expected: &str,
        entity_id: i64,
        name: &str,
        confirm_merge: bool,
    ) -> Result<TagRenameResult, DomainError> {
        let name = name.trim();
        if entity_id <= 0 || name.is_empty() || name.chars().count() > 80 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self.store.tag_rename(
            &account,
            entity_id,
            name,
            confirm_merge,
            self.store.now_ms(),
        )?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }

    pub fn tag_delete(
        &self,
        expected: &str,
        entity_id: i64,
    ) -> Result<TagDeleteResult, DomainError> {
        if entity_id <= 0 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.account_epoch(expected)?;
        let result = self
            .store
            .tag_delete(&account, entity_id, self.store.now_ms())?;
        self.refence(expected, epoch, &account)?;
        Ok(result)
    }
}
