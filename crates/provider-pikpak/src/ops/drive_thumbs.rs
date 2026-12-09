use mypikpak_core::drive::{DriveFuture, ThumbnailContentRemote};
use mypikpak_domain::{drive::EntryId, error::DomainError, session::AccountScope};

use crate::ops::download::expired_status;
use crate::ops::drive_read::{OP_BATCH_GET, PikPakDrive};
use crate::transport::{ApiTransport, ContentBody, SecretText, Sleeper};

const BATCH_GET_MAX_IDS: usize = 50;
const THUMBNAIL_MAX_BYTES: u64 = 2 * 1024 * 1024;
const EXPIRY_SKEW_SECS: u64 = 5;

impl<T: ApiTransport, S: Sleeper> PikPakDrive<T, S> {
    fn valid_thumbnail_url(&self, account: &AccountScope, entry_id: &str) -> Option<SecretText> {
        let now = self.clock.now_secs();
        let cache = self.thumbnail_links.lock().unwrap();
        let link = cache.get(&(account.clone(), entry_id.to_owned()))?;
        if let Some(exp) = link.expires_at.as_deref()
            && let Ok(exp_sec) = exp.parse::<u64>()
            && exp_sec <= now.saturating_add(EXPIRY_SKEW_SECS)
        {
            return None;
        }
        Some(link.url.clone())
    }

    fn invalidate_thumbnail_url(&self, account: &AccountScope, entry_id: &str) {
        self.thumbnail_links
            .lock()
            .unwrap()
            .remove(&(account.clone(), entry_id.to_owned()));
    }

    async fn refresh_missing_links(
        &self,
        account: &AccountScope,
        entry_ids: &[EntryId],
    ) -> Result<(), DomainError> {
        let missing: Vec<EntryId> = entry_ids
            .iter()
            .filter(|id| {
                !id.0.trim().is_empty() && self.valid_thumbnail_url(account, &id.0).is_none()
            })
            .cloned()
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        for chunk in missing.chunks(BATCH_GET_MAX_IDS) {
            let (files, rejected) = self.client.batch_get_rows(chunk).await?;
            self.row_skips.record(OP_BATCH_GET, &rejected);
            self.harvest_thumbnail_links(account, &files);
        }
        Ok(())
    }

    async fn fetch_thumbnail_bytes_once(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
    ) -> Result<Vec<u8>, DomainError> {
        let content = self
            .content
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let url = match self.valid_thumbnail_url(account, &entry_id.0) {
            Some(url) => url,
            None => {
                self.refresh_missing_links(account, std::slice::from_ref(entry_id))
                    .await?;
                self.valid_thumbnail_url(account, &entry_id.0)
                    .ok_or(DomainError::DriveNotFound)?
            }
        };
        let response = content
            .get_range(&url, 0, THUMBNAIL_MAX_BYTES)
            .await
            .map_err(|_| DomainError::NetworkFailed)?;
        if expired_status(response.status) {
            return Err(DomainError::TransferSourceExpired);
        }
        if !(200..300).contains(&response.status) {
            return Err(DomainError::SourceUnreadable);
        }
        collect_thumbnail_body(response.body, THUMBNAIL_MAX_BYTES).await
    }
}

async fn collect_thumbnail_body(
    mut body: Box<dyn ContentBody>,
    budget: u64,
) -> Result<Vec<u8>, DomainError> {
    let mut bytes = Vec::new();
    while (bytes.len() as u64) <= budget {
        let want = usize::try_from(budget - bytes.len() as u64 + 1).unwrap_or(usize::MAX);
        match body.next(want).await {
            Err(_) => return Err(DomainError::NetworkFailed),
            Ok(None) => return Ok(bytes),
            Ok(Some(chunk)) => {
                bytes.extend_from_slice(&chunk);
                if (bytes.len() as u64) > budget {
                    return Err(DomainError::SourceUnreadable);
                }
            }
        }
    }
    Err(DomainError::SourceUnreadable)
}

impl<T: ApiTransport + 'static, S: Sleeper + 'static> ThumbnailContentRemote for PikPakDrive<T, S> {
    fn thumbnail_bytes<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            match self.fetch_thumbnail_bytes_once(account, entry_id).await {
                Err(DomainError::TransferSourceExpired) => {
                    self.invalidate_thumbnail_url(account, &entry_id.0);
                    match self.fetch_thumbnail_bytes_once(account, entry_id).await {
                        // PV-39 one re-resolution already failed on a fresh
                        // link: the source itself is unreadable (e.g. the
                        // CDN never has this thumbnail). Reporting another
                        // expiry would make every caller retry forever.
                        Err(DomainError::TransferSourceExpired) => {
                            Err(DomainError::SourceUnreadable)
                        }
                        other => other,
                    }
                }
                other => other,
            }
        })
    }

    fn refresh_thumbnail_links<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_ids: &'a [EntryId],
    ) -> DriveFuture<'a, ()> {
        Box::pin(async move { self.refresh_missing_links(account, entry_ids).await })
    }
}
