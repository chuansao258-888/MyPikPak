use std::sync::Arc;

use mypikpak_domain::{drive::EntryId, error::DomainError, session::AccountScope};
use tokio::sync::oneshot;

use super::{
    ThumbnailCancelToken, ThumbnailService, normalize_modified_at, prepare::wait_for_prepare,
    tokens::TokenCleanup,
};
use crate::{
    drive::LIST_OPERATION,
    thumbnails::{THUMBNAIL_ORIGINAL_FALLBACK_MAX_BYTES, ThumbnailSize, mem_cache::CacheKey},
};

impl ThumbnailService {
    /// Session-fenced variant of `fetch_thumbnail` for desktop protocol handlers.
    pub async fn fetch_thumbnail_for_session(
        &self,
        expected_session_id: &str,
        entry_id: &EntryId,
        modified_at: Option<&str>,
        external_cancel: Option<&ThumbnailCancelToken>,
        size: ThumbnailSize,
    ) -> Result<Vec<u8>, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(AccountScope::from(account))
                })?;
        self.fetch_thumbnail_sized(&account, entry_id, modified_at, external_cancel, size)
            .await
    }

    /// Fetches thumbnail bytes from memory LRU, disk LRU, or the provider CDN
    /// (bounded to `THUMBNAIL_CONCURRENCY = 32` concurrent fetches).
    pub async fn fetch_thumbnail(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        modified_at: Option<&str>,
        external_cancel: Option<&ThumbnailCancelToken>,
    ) -> Result<Vec<u8>, DomainError> {
        self.fetch_thumbnail_sized(
            account,
            entry_id,
            modified_at,
            external_cancel,
            ThumbnailSize::Grid,
        )
        .await
    }

    /// COL-3g-4: fetch for one explicit rendition size.
    // reuse-ignore: moved unchanged; one image, prepare_batch_sized warms a batch
    pub async fn fetch_thumbnail_sized(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        modified_at: Option<&str>,
        external_cancel: Option<&ThumbnailCancelToken>,
        size: ThumbnailSize,
    ) -> Result<Vec<u8>, DomainError> {
        if entry_id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        self.capability.require_enabled(LIST_OPERATION)?;
        if external_cancel.is_some_and(ThumbnailCancelToken::is_cancelled) {
            return Err(DomainError::Cancelled);
        }
        let modified_key = normalize_modified_at(modified_at);
        let key = CacheKey {
            account_id: account.clone(),
            entry_id: entry_id.0.clone(),
            modified_at: modified_key.clone(),
            size,
        };
        if let Some(hit) = crate::shared::sync::lock(&self.mem_cache).get(&key) {
            return Ok(hit.as_ref().to_vec());
        }
        // THC-B09a: reading the disk cache is blocking file I/O, so it runs on a
        // blocking worker with the caller's cancellation checked on both sides of
        // the hand-off; a failed probe is only a cache miss.
        if let Some(disk) = self.disk_cache.as_ref().map(Arc::clone) {
            if external_cancel.is_some_and(ThumbnailCancelToken::is_cancelled) {
                return Err(DomainError::Cancelled);
            }
            let account_id = account.clone();
            let entry = entry_id.0.clone();
            let modified = modified_key.clone();
            let stored: Option<Vec<u8>> = crate::tasks::spawn_blocking(move || {
                disk.get(&account_id, &entry, modified.as_deref(), size)
            })
            .await
            .unwrap_or_default();
            if external_cancel.is_some_and(ThumbnailCancelToken::is_cancelled) {
                return Err(DomainError::Cancelled);
            }
            if let Some(bytes) = stored {
                crate::shared::sync::lock(&self.mem_cache).insert(key, Arc::from(bytes.as_slice()));
                return Ok(bytes);
            }
        }
        let remote = self
            .remote
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;

        let cancel = external_cancel.cloned().unwrap_or_default();
        let registration = self.register_token(account, &entry_id.0, cancel.clone());
        let _guard = TokenCleanup {
            service: self,
            account_id: account.clone(),
            entry_id: entry_id.0.clone(),
            registration,
        };

        // THC-B13 (TL-PR-7): if a background prepare owns this id's link
        // resolution, wait on its ticket — outside the foreground gate and
        // without a concurrency permit. Ids outside the published misses go
        // at once (they self-refresh in the provider if evicted meanwhile);
        // a settled, dropped or 10 s-timed-out prepare also continues.
        let ticket = crate::shared::sync::lock(&self.link_prepares)
            .get(&(account.clone(), entry_id.0.clone(), size))
            .map(|(_, rx)| rx.clone());
        let prepared = crate::shared::clock::monotonic_now();
        if let Some(rx) = ticket
            && wait_for_prepare(rx, entry_id.0.clone(), &cancel).await
        {
            return Err(DomainError::Cancelled);
        }
        let wait_prepare_ms = prepared.elapsed().as_millis();

        // TL-PR-3: the foreground gate is entered only once real fetch work
        // starts, after the prepare wait.
        let _fg = self.foreground_gate.enter();

        // Bounded queue: a request cancelled before it obtains a permit never
        // reaches the CDN (perf_l08), so tiles scrolled past off-screen do not
        // start network work.
        let sem = Arc::clone(&self.semaphore);
        let permitted = crate::shared::clock::monotonic_now();
        let permit = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(DomainError::Cancelled),
            acquired = sem.acquire_owned() => {
                acquired.map_err(|_| DomainError::Cancelled)?
            }
        };
        let permit_wait_ms = permitted.elapsed().as_millis();

        if let Some(hit) = crate::shared::sync::lock(&self.mem_cache).get(&key) {
            return Ok(hit.as_ref().to_vec());
        }

        // THC-B09c (browser-like completion): once the fetch holds a permit it is
        // handed to a detached task that runs to completion and fills both
        // caches even if the requesting caller scrolls away and cancels, so a
        // half-viewed thumbnail is not re-downloaded on return. The caller still
        // returns `Cancelled` at once — only the network work outlives it. This
        // deliberately reverses the old abort-in-flight behaviour while keeping
        // the perf_l08 queued-before-permit skip above.
        let worker_key = key.clone();
        let mem_cache = Arc::clone(&self.mem_cache);
        let disk = self.disk_cache.clone();
        let account = account.clone();
        let entry = entry_id.clone();
        let modified = modified_key.clone();
        let remote_owned = Arc::clone(remote);
        let fallback = self.original_fallback.clone();
        let diag = self.diag.clone();
        let (tx, rx) = oneshot::channel();
        self.tasks.spawn(
            "thumbnails.fetch",
            crate::shared::tasks::TaskScope::Global,
            async move {
            // DIAG-2: the waits are the caller's, the remote leg and its
            // outcome are measured here, so the line appears even when the
            // caller scrolled away and cancelled while the fetch ran.
            let remote_started = crate::shared::clock::monotonic_now();
            let mut result = remote_owned
                .thumbnail_bytes_sized(&account, &entry, size)
                .await;
            // THC-B19: an unreadable rendition (no link, or a non-2xx after the
            // provider's one re-resolve) falls back to the original for the
            // small indexed images the port accepts. Both current renditions
            // (Grid, Large) qualify; the read runs once per key inside this
            // permit, and a refused or failed fallback keeps the original
            // `SourceUnreadable` so no retry loop can form.
            if matches!(result, Err(DomainError::SourceUnreadable))
                && let Some(fallback) = fallback.as_ref()
                && let Ok(bytes) = fallback
                    .original_image(&account, &entry, THUMBNAIL_ORIGINAL_FALLBACK_MAX_BYTES)
                    .await
                && !bytes.is_empty()
            {
                result = Ok(bytes);
            }
            if let Ok(bytes) = &result
                && !bytes.is_empty()
            {
                let shared: Arc<[u8]> = Arc::from(bytes.as_slice());
                crate::shared::sync::lock(&mem_cache)
                    .insert(worker_key, Arc::clone(&shared));
                if let Some(disk) = disk {
                    // THC-B09: disk write is blocking I/O on a worker; the
                    // response never waits for it.
                    let account_id = account.clone();
                    let disk_entry = entry.0.clone();
                    let disk_modified = modified.clone();
                    drop(crate::tasks::spawn_blocking(move || {
                        disk.put(
                            &account_id,
                            &disk_entry,
                            disk_modified.as_deref(),
                            size,
                            &shared,
                        );
                    }));
                }
            }
            if let Some(sink) = &diag {
                sink(format!(
                    "thumb fetch wait_prepare_ms={wait_prepare_ms} permit_wait_ms={permit_wait_ms} remote_ms={} outcome={}",
                    remote_started.elapsed().as_millis(),
                    match &result {
                        Ok(_) => "ok".to_owned(),
                        Err(error) => format!("err:{error:?}"),
                    },
                ));
            }
            drop(permit);
            let _ = tx.send(result);
            },
        );

        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(DomainError::Cancelled),
            settled = rx => settled.map_err(|_| DomainError::Cancelled)?,
        }
    }
}
