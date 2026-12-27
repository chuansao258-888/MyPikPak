use super::{
    super::{CodeKind, ports::*},
    memory::AnswerMemory,
};
use mypikpak_domain::{error::DomainError, library::ScrapeCandidate};

#[derive(Clone, Copy)]
pub struct ScrapeLookup<'a> {
    pub http: &'a dyn ScrapeHttp,
    pub code: &'a str,
    pub kind: Option<CodeKind>,
    pub observer: &'a dyn ScrapeObserver,
    pub(super) memory: Option<&'a AnswerMemory>,
    pub(super) reuse_memory: bool,
    pub(super) primary: bool,
}

pub(super) struct IgnoreLookup;
impl ScrapeObserver for IgnoreLookup {}

impl<'a> ScrapeLookup<'a> {
    pub(super) fn plain(http: &'a dyn ScrapeHttp, code: &'a str, kind: Option<CodeKind>) -> Self {
        Self {
            http,
            code,
            kind,
            observer: &IgnoreLookup,
            memory: None,
            reuse_memory: true,
            primary: true,
        }
    }

    pub(super) fn check(&self) -> Result<(), DomainError> {
        if self.code.is_empty() {
            return Err(DomainError::InvalidInput);
        }
        Ok(())
    }

    pub(super) fn secondary(self) -> Self {
        Self {
            primary: false,
            ..self
        }
    }

    pub(super) async fn site(
        self,
        source: &dyn ScrapeSource,
        site: Option<Site>,
    ) -> Result<Vec<ScrapeCandidate>, DomainError> {
        self.site_with_fill(source, site, None).await
    }

    // reuse-ignore: this site cache wraps ScrapeSource; the NFO port reads drive files.
    pub(super) async fn site_with_fill(
        self,
        source: &dyn ScrapeSource,
        site: Option<Site>,
        fill_site: Option<Site>,
    ) -> Result<Vec<ScrapeCandidate>, DomainError> {
        let cache_key = self.cache_key(site);
        let result = if let Some(((memory, site), kind)) = cache_key
            && self.reuse_memory
            && let Some(answer) = memory.get(self.code, kind, site)
            && answer
                .fill
                .as_ref()
                .is_none_or(|(site, _)| Some(*site) == fill_site)
        {
            let mut hit = answer.hit;
            if !hit.metadata.title.is_empty() {
                self.observer.first_detail(&hit);
            }
            if let Some((_, fill)) = answer.fill {
                super::super::merge::fill(
                    &mut hit.metadata,
                    &fill.metadata,
                    hit.cover.has_picture(),
                );
            }
            Ok(vec![hit])
        } else {
            let result = source.lookup_observed(self).await;
            if let (Some(((memory, site), kind)), Ok(hits)) = (cache_key, &result) {
                memory.remember(self.code, kind, site, hits);
            }
            result
        };
        self.end_primary();
        result
    }

    /// The lane of the first source is free for the next work.
    pub(super) fn end_primary(self) {
        if self.primary {
            self.observer.primary_done();
        }
    }

    /// SRC-M1: the answer of one station within its time; one that does not
    /// answer in time has failed like a network.
    pub(super) async fn station(
        self,
        time: StepTime,
        ask: impl Future<Output = Result<Vec<ScrapeCandidate>, DomainError>> + Send,
    ) -> Result<Vec<ScrapeCandidate>, DomainError> {
        let mut answer = Err(DomainError::NetworkFailed);
        self.http
            .step(
                time,
                Box::pin(async {
                    answer = ask.await;
                    Ok(())
                }),
            )
            .await?;
        answer
    }

    /// Fills the empty fields of `hit`, the answer of `hit_site`, from the one
    /// answer of `fill_site`. Without a `hit_site` nothing is remembered.
    // reuse-ignore: merges two answers for with_fallback and in_order; remember stores one.
    pub(super) fn fill_hit(
        self,
        hit: &mut ScrapeCandidate,
        hit_site: Option<Site>,
        other: &[ScrapeCandidate],
        fill_site: Option<Site>,
    ) {
        let [extra] = other else { return };
        let key = self.cache_key(hit_site);
        let raw = key.map(|_| hit.clone());
        let has_cover = hit.cover.has_picture();
        super::super::merge::fill(&mut hit.metadata, &extra.metadata, has_cover);
        if let (Some(((memory, hit_site), kind)), Some(raw), Some(fill_site)) =
            (key, raw, fill_site)
            && !super::memory::incomplete(&hit.metadata)
        {
            // Preserve the two site answers so a hit can replay the same fill.
            memory.remember_fill(self.code, kind, hit_site, raw, (fill_site, extra.clone()));
        }
    }

    fn cache_key(self, site: Option<Site>) -> Option<((&'a AnswerMemory, Site), CodeKind)> {
        self.memory.zip(site).zip(self.kind)
    }
}

pub(super) type Source<'a> = (&'a dyn ScrapeSource, Option<Site>);

// reuse-ignore: this asks two sites in turn; remember only stores what they answered.
pub(super) async fn with_fallback(
    lookup: ScrapeLookup<'_>,
    primary: Source<'_>,
    fallback: Option<Source<'_>>,
) -> Result<Vec<ScrapeCandidate>, DomainError> {
    let mut hits = lookup
        .site_with_fill(primary.0, primary.1, fallback.and_then(|(_, site)| site))
        .await?;
    let Some((fallback, site)) = fallback else {
        return Ok(hits);
    };
    let lookup = lookup.secondary();
    if hits.is_empty() {
        return lookup.site(fallback, site).await;
    }
    if let [hit] = hits.as_mut_slice()
        && super::memory::incomplete(&hit.metadata)
    {
        match lookup.site(fallback, site).await {
            Ok(other) => lookup.fill_hit(hit, primary.1, &other, site),
            Err(DomainError::RateLimited) | Err(DomainError::RateLimitedFor(_)) => {
                return Err(DomainError::RateLimited);
            }
            Err(_) => {}
        }
    }
    Ok(hits)
}
