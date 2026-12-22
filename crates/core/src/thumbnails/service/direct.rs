use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use mypikpak_domain::{
    drive::EntryId, error::DomainError, session::AccountScope, settings::SecretText,
};

use super::{DirectChoice, DirectItem, DirectThumbnailUrl, ThumbnailService};
use crate::{drive::LIST_OPERATION, thumbnails::ThumbnailSize};

/// THC-S14 (PR-1): total budget for the bounded local reads of
/// `classify_direct_sized`; ids not classified within it are served by the
/// normal handle path (Remote).
use crate::limits::DIRECT_CLASSIFY_BUDGET_MS;
/// THC-S14 (PR-3b): ≥ 8 retry entries per account within 30 s pause direct
/// load for that account for 5 min.
const DIRECT_BREAKER_THRESHOLD: usize = 8;
const DIRECT_BREAKER_WINDOW: Duration =
    Duration::from_millis(crate::limits::DIRECT_BREAKER_WINDOW_MS);
const DIRECT_BREAKER_PAUSE: Duration =
    Duration::from_millis(crate::limits::DIRECT_BREAKER_PAUSE_MS);

impl ThumbnailService {
    /// THC-S14 (PR-1/PR-3b/PR-9): classify a grid handles request into
    /// Cached (our bytes) / Direct (a known valid CDN link) / Remote (today's
    /// path). Runs only bounded local reads — the memory probe, one batched
    /// disk probe and ONE provider `known_links` (which itself is memory plus
    /// at most one read-pool store load) — inside a total
    /// `DIRECT_CLASSIFY_BUDGET_MS`; ids not classified in time are Remote.
    /// Never DRV-05, never the writer. `retry` entries are always Remote (the
    /// caller reports their issued link dead) and feed the per-account
    /// breaker; while the breaker is paused nothing is classified Direct.
    /// THC-S16: `upgrade` entries are classified like normal ones but are
    /// never answered `Cached` (a locally cached upgrade answers Remote);
    /// they never feed the breaker.
    // reuse-ignore: moved unchanged; picks direct links, prepare fetches bytes
    pub async fn classify_direct_sized(
        &self,
        expected_session_id: &str,
        items: &[DirectItem],
        size: ThumbnailSize,
    ) -> Result<(AccountScope, Vec<DirectChoice>), DomainError> {
        self.capability.require_enabled(LIST_OPERATION)?;
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(AccountScope::from(account))
                })?;
        let started = crate::shared::clock::monotonic_now();
        let deadline = started + Duration::from_millis(DIRECT_CLASSIFY_BUDGET_MS);
        // Every id starts on today's path; each stage can only improve it.
        let mut choices = vec![DirectChoice::Remote; items.len()];
        let paused =
            self.note_direct_retries(&account, items.iter().filter(|item| item.retry).count());
        // PR-9: the probe and the link lookup key by the committed account.
        // Retry entries never probe or go Direct (THC-S14: retry → handle).
        let probe: Vec<(usize, String, Option<String>)> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.retry && !item.entry_id.0.trim().is_empty())
            .map(|(index, item)| (index, item.entry_id.0.clone(), item.modified_at.clone()))
            .collect();
        let pairs: Vec<(String, Option<String>)> = probe
            .iter()
            .map(|(_, entry_id, modified_at)| (entry_id.clone(), modified_at.clone()))
            .collect();
        let mem_misses = Self::probe_memory_misses(&self.mem_cache, &account, &pairs, size);
        let mem_miss_ids: HashSet<&str> = mem_misses.iter().map(|(id, _)| id.as_str()).collect();
        for (index, entry_id, _) in &probe {
            // THC-S16: an upgrade entry is never answered Cached; it stays
            // Remote so the UI keeps its live handle (bytes are local, the
            // handle will paint).
            if !mem_miss_ids.contains(entry_id.as_str()) && !items[*index].upgrade {
                choices[*index] = DirectChoice::Cached;
            }
        }
        let mut disk_misses = mem_misses.clone();
        if !mem_misses.is_empty()
            && let Some(disk) = self.disk_cache.as_ref().map(Arc::clone)
        {
            let remaining = deadline
                .checked_duration_since(crate::shared::clock::monotonic_now())
                .unwrap_or(Duration::ZERO);
            if remaining.is_zero() {
                return Ok((account, choices));
            }
            disk_misses = match tokio::time::timeout(
                remaining,
                Self::probe_disk_misses(disk, account.clone(), mem_misses.clone(), size),
            )
            .await
            {
                Ok(misses) => misses,
                // Over budget: the unclassified ids stay Remote (PR-1).
                Err(_) => return Ok((account, choices)),
            };
        }
        let disk_miss_ids: HashSet<&str> = disk_misses.iter().map(|(id, _)| id.as_str()).collect();
        for (index, entry_id, _) in &probe {
            if mem_miss_ids.contains(entry_id.as_str())
                && !disk_miss_ids.contains(entry_id.as_str())
                && !items[*index].upgrade
            {
                choices[*index] = DirectChoice::Cached;
            }
        }
        // Direct is a grid-rendition path only; a paused breaker never issues
        // one (PR-3b).
        if size != ThumbnailSize::Grid || paused {
            return Ok((account, choices));
        }
        let Some(remote) = self.remote.as_ref().map(Arc::clone) else {
            return Ok((account, choices));
        };
        let rest: Vec<(usize, EntryId)> = probe
            .iter()
            .filter(|(_, entry_id, _)| disk_miss_ids.contains(entry_id.as_str()))
            .map(|(index, entry_id, _)| (*index, EntryId(entry_id.clone())))
            .collect();
        if rest.is_empty() {
            return Ok((account, choices));
        }
        let remaining = deadline
            .checked_duration_since(crate::shared::clock::monotonic_now())
            .unwrap_or(Duration::ZERO);
        if remaining.is_zero() {
            return Ok((account, choices));
        }
        let ids: Vec<EntryId> = rest.iter().map(|(_, id)| id.clone()).collect();
        let known =
            match tokio::time::timeout(remaining, remote.known_links(&account, &ids, size)).await {
                Ok(Ok(known)) => known,
                // Over budget or a failed lookup: the unclassified ids stay
                // Remote (PR-1) — the handle path self-refreshes them.
                _ => return Ok((account, choices)),
            };
        let mut by_id: HashMap<String, DirectThumbnailUrl> = known
            .into_iter()
            .map(|(id, url)| (id.0, DirectThumbnailUrl::new(url)))
            .collect();
        for (index, entry_id) in &rest {
            if let Some(url) = by_id.remove(&entry_id.0) {
                choices[*index] = DirectChoice::Direct(url);
            }
        }
        Ok((account, choices))
    }

    /// THC-S14 (PR-3b): count this send's retry entries for the account and
    /// report whether direct load is currently paused. Crossing the threshold
    /// logs one counters-only diag line (never an id or URL).
    fn note_direct_retries(&self, account: &AccountScope, retries: usize) -> bool {
        let now = crate::shared::clock::monotonic_now();
        let mut paused = false;
        let mut fired: Option<usize> = None;
        {
            let mut breakers = crate::shared::sync::lock(&self.direct_breakers);
            let breaker = breakers.entry(account.clone()).or_default();
            if let Some(until) = breaker.paused_until {
                if now < until {
                    paused = true;
                } else {
                    breaker.paused_until = None;
                    breaker.events.clear();
                }
            }
            if retries > 0 {
                breaker.events.extend(std::iter::repeat_n(now, retries));
                while breaker
                    .events
                    .front()
                    .is_some_and(|at| now.saturating_duration_since(*at) > DIRECT_BREAKER_WINDOW)
                {
                    breaker.events.pop_front();
                }
                if !paused && breaker.events.len() >= DIRECT_BREAKER_THRESHOLD {
                    breaker.paused_until = Some(now + DIRECT_BREAKER_PAUSE);
                    fired = Some(breaker.events.len());
                    paused = true;
                }
            }
        }
        if let Some(failures) = fired
            && let Some(sink) = &self.diag
        {
            sink(format!("thumb direct_paused failures={failures}"));
        }
        paused
    }

    /// THC-S14 (PR-4): hand the provider a direct link the page reported dead
    /// (the tile's one retry): memory link invalidated, persisted row
    /// conditionally retired. The URL is a match key and never logged.
    pub async fn report_dead_link(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        dead_url: SecretText,
    ) -> Result<(), DomainError> {
        match self.remote.as_ref() {
            Some(remote) => remote.report_dead_link(account, entry_id, &dead_url).await,
            None => Ok(()),
        }
    }
}
