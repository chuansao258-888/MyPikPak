use super::{graphql, transport::post};
use mypikpak_core::library::{
    cover::cid::{digital_ids, query_word},
    ports::*,
};
use mypikpak_domain::{
    error::DomainError, library::ScrapeCandidate, limits::SCRAPE_DMM_KNOWN_ID_DETAILS,
};

pub struct Dmm;
impl ScrapeSource for Dmm {
    fn answer_site(&self, _: mypikpak_core::library::CodeKind) -> Option<Site> {
        Some(Site::Dmm)
    }

    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        self.find(http, code, None)
    }

    fn lookup_observed<'a>(
        &'a self,
        lookup: mypikpak_core::library::scrape::ScrapeLookup<'a>,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        self.find(lookup.http, lookup.code, Some(lookup.observer))
    }
}

impl Dmm {
    // reuse-ignore: this is the DMM search and detail sequence shared by both trait entry points.
    fn find<'a>(
        &self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
        observer: Option<&'a dyn ScrapeObserver>,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            let word = query_word(code).ok_or(DomainError::InvalidInput)?;
            let mut ids = graphql::ids(&post(http, graphql::search(&word)).await?)?;
            ids.retain(|id| id.ends_with(&word));
            if ids.is_empty() {
                // SCR-R3: the search does not find ids that carry a maker number in front.
                let asked = digital_ids(code);
                let data = post(http, graphql::known_ids(&asked)).await?;
                ids = graphql::known_hits(&data, code, asked.len())?;
                ids.truncate(SCRAPE_DMM_KNOWN_ID_DETAILS);
            }
            let mut hits = vec![];
            let mut reported = false;
            for id in ids {
                let data = post(http, graphql::detail(&id)).await?;
                if let Some(hit) = graphql::parse(&data, code)?
                    && hit.candidate_id == id
                {
                    if !reported
                        && !hit.metadata.title.is_empty()
                        && let Some(observer) = observer
                    {
                        observer.first_detail(&hit);
                        reported = true;
                    }
                    hits.push(hit);
                }
            }
            Ok(hits)
        })
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
