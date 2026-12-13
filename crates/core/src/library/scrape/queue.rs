use super::super::{LibraryStore, merge, ports::*};
use mypikpak_domain::{error::DomainError, library::*};
use std::sync::Arc;

pub struct Sources {
    pub primary: Arc<dyn ScrapeSource>,
    pub fallback: Option<Arc<dyn ScrapeSource>>,
    pub covers: Arc<dyn CoverResolver>,
}
fn incomplete(m: &NfoMetadata) -> bool {
    [
        &m.title,
        &m.original_title,
        &m.plot,
        &m.release_date,
        &m.studio,
        &m.label,
        &m.series,
        &m.fanart,
    ]
    .iter()
    .any(|v| v.is_empty())
        || m.runtime_min.is_none()
        || m.rating.is_none()
        || m.actors.is_empty()
        || m.tags.is_empty()
        || m.directors.is_empty()
}
impl Sources {
    pub async fn lookup(
        &self,
        http: &dyn ScrapeHttp,
        code: &str,
    ) -> Result<Vec<ScrapeCandidate>, DomainError> {
        if super::super::cover::cid::parts(code).is_none() {
            return Err(DomainError::InvalidInput);
        }
        let mut matches = self.primary.lookup(http, code).await?;
        if let Some(fallback) = &self.fallback {
            if matches.is_empty() {
                return fallback.lookup(http, code).await;
            }
            if let [hit] = matches.as_mut_slice()
                && incomplete(&hit.metadata)
            {
                let other = match fallback.lookup(http, code).await {
                    Ok(candidates) => candidates,
                    Err(DomainError::RateLimited) => return Err(DomainError::RateLimited),
                    Err(_) => return Ok(matches),
                };
                if let [extra] = other.as_slice() {
                    merge::fill(&mut hit.metadata, &extra.metadata);
                }
            }
        }
        Ok(matches)
    }
    pub async fn preview(
        &self,
        http: &dyn ScrapeHttp,
        store: &dyn LibraryStore,
        account: &str,
        folder: &str,
    ) -> Result<ScrapeOutcome, DomainError> {
        let old = store.work_metadata(account, folder)?;
        let removed = store.list_removed_values(account, folder)?;
        let mut hits = self.lookup(http, &old.code).await?;
        for hit in &mut hits {
            self.covers.resolve(http, store, hit).await?;
            hit.diff = merge::additive(&mut old.clone(), &hit.metadata, &removed);
        }
        Ok(match hits.len() {
            0 => ScrapeOutcome::NotFound,
            1 => ScrapeOutcome::Matched(Box::new(hits.remove(0))),
            _ => ScrapeOutcome::Ambiguous(hits),
        })
    }
}
