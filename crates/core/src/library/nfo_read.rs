use super::{LibraryService, nfo, ports::*};
use crate::playback::{MediaContent, TEXT_MAX_BYTES, TextBytes, decode_text};
use mypikpak_domain::{drive::EntryId, error::DomainError};
use std::sync::Arc;

pub struct MediaNfoReader(pub Arc<dyn MediaContent>);
impl NfoContentReader for MediaNfoReader {
    fn read<'a>(&'a self, account: &'a str, entry: &'a str) -> LibraryFuture<'a, TextBytes> {
        Box::pin(async move {
            let id = EntryId(entry.to_owned());
            // MediaContent owns the one expired-link refresh.
            self.0.text_with_grant(account, &id, None).await
        })
    }
}
impl LibraryService {
    pub async fn nfo_import(
        &self,
        expected: &str,
        reader: &dyn NfoContentReader,
    ) -> Result<usize, DomainError> {
        let _guard = self.import_lock.lock().await;
        let (epoch, account) = self.account_epoch(expected)?;
        let items = self.store.pending_nfos(&account)?;
        let import = async |item: &NfoItem| -> Result<(), DomainError> {
            self.refence(expected, epoch, &account)?;
            let m = if item.size.is_some_and(|v| v > TEXT_MAX_BYTES as u64) {
                None
            } else {
                match reader.read(&account, &item.entry_id).await {
                    Ok(b) if !b.truncated && b.bytes.len() <= TEXT_MAX_BYTES => {
                        decode_text(&b.bytes, false)
                            .ok()
                            .and_then(|t| nfo::parse(&t.text).ok())
                    }
                    Ok(_) | Err(DomainError::SourceUnreadable) => None,
                    Err(e) => return Err(e),
                }
            };
            let store = Arc::clone(&self.store);
            let item = item.clone();
            let m = m.clone();
            self.session
                .with_committed_write(expected, Some(epoch), move |a| {
                    store.update_nfo_import(a, &item, m.as_ref())
                })
                .await
        };
        let mut error = None;
        for pair in items.chunks(2) {
            if let [a, b] = pair {
                let (x, y) = tokio::join!(import(a), import(b));
                error = error.or(x.and(y).err());
            } else {
                error = error.or(import(&pair[0]).await.err());
            }
            self.refence(expected, epoch, &account)?;
        }
        error.map_or(Ok(items.len()), Err)
    }
}
