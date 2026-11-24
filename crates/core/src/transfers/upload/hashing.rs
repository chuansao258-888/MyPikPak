use mypikpak_domain::error::DomainError;

use super::runner::UploadWorker;

impl UploadWorker {
    pub(super) async fn verify(&self) -> Result<(), DomainError> {
        let now = self
            .assembly
            .source
            .fingerprint(&self.record.source)
            .await?;
        let original = &self.record.fingerprint;
        if now.size_bytes != original.size_bytes
            || now.modified_at_unix_ms != original.modified_at_unix_ms
            || now.identity != original.identity
        {
            return Err(DomainError::SourceChanged);
        }
        self.fence.check()
    }

    pub(super) async fn read_checked(
        &mut self,
        offset: u64,
        len: usize,
    ) -> Result<Vec<u8>, DomainError> {
        self.check_stop()?;
        self.verify().await?;
        let bytes = self
            .assembly
            .source
            .read(&self.record.source, offset, len)
            .await?;
        self.verify().await?;
        self.check_stop()?;
        if bytes.len() != len {
            return Err(DomainError::SourceChanged);
        }
        Ok(bytes)
    }
}
