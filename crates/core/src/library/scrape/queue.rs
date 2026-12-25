use super::{
    ScrapeLookup, admission::Primary, budget::ItemBudget, lookup::with_fallback,
    memory::AnswerMemory, throttle::ThrottledHttp,
};
use crate::library::{CodeKind, LibraryStore, ScrapeStage, classify, merge, ports::*};
use mypikpak_domain::{error::DomainError, library::*};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};

pub use super::router::ScrapeRouter;

pub struct Sources {
    pub primary: Arc<dyn ScrapeSource>,
    pub fallback: Option<Arc<dyn ScrapeSource>>,
    pub covers: Arc<dyn CoverResolver>,
}

pub(crate) struct FolderLookup {
    pub(crate) code: String,
    pub(crate) kind: Option<CodeKind>,
}
impl FolderLookup {
    pub(crate) fn read(
        store: &dyn LibraryStore,
        account: &str,
        folder: &str,
    ) -> Result<Self, DomainError> {
        let code = store.work_metadata(account, folder)?.code;
        let kind = store
            .work_code_kind(account, folder)?
            .as_deref()
            .and_then(CodeKind::decode);
        Ok(Self { code, kind })
    }

    fn effective_kind(&self) -> CodeKind {
        self.kind.unwrap_or_else(|| classify(&self.code))
    }
}

struct StageObserver<'a> {
    send: &'a (dyn Fn(ScrapeStage, Option<&ScrapeCandidate>) + Send + Sync),
    first_seen: AtomicBool,
    primary: Primary,
}

impl StageObserver<'_> {
    fn cover(&self, hit: Option<&ScrapeCandidate>) {
        if !self.first_seen.swap(true, Relaxed) {
            (self.send)(ScrapeStage::Cover, hit);
        }
    }
}

impl ScrapeObserver for StageObserver<'_> {
    fn first_detail(&self, hit: &ScrapeCandidate) {
        self.cover(Some(hit));
    }

    fn primary_done(&self) {
        self.primary.done();
    }
}

struct ItemHttp<'a>(&'a ThrottledHttp, &'a ItemBudget);
impl ScrapeHttp for ItemHttp<'_> {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        self.0.send_with_budget(request, Some(self.1))
    }

    fn cover_budget<'a>(&'a self, work: LibraryFuture<'a, ()>) -> LibraryFuture<'a, ()> {
        Box::pin(async move { self.1.cover(work).await.unwrap_or(Ok(())) })
    }
}

pub(crate) struct FolderPreview<'a> {
    pub(crate) store: &'a dyn LibraryStore,
    pub(crate) account: &'a str,
    pub(crate) folder: &'a str,
    pub(crate) lookup: FolderLookup,
}

impl Sources {
    pub(crate) fn route(&self, work: &FolderLookup) -> Option<Site> {
        self.primary.admission_route(work.effective_kind())
    }

    pub fn refusing_source(&self) -> Option<ScrapeSourceKind> {
        self.primary
            .refusing_source()
            .or_else(|| self.fallback.as_ref()?.refusing_source())
    }

    pub async fn lookup(
        &self,
        http: &dyn ScrapeHttp,
        code: &str,
    ) -> Result<Vec<ScrapeCandidate>, DomainError> {
        self.lookup_kind(http, code, None).await
    }

    pub async fn lookup_kind(
        &self,
        http: &dyn ScrapeHttp,
        code: &str,
        kind: Option<CodeKind>,
    ) -> Result<Vec<ScrapeCandidate>, DomainError> {
        self.lookup_observed(ScrapeLookup::plain(http, code, kind))
            .await
    }

    // reuse-ignore: this names the sites and hands them to with_fallback; the router picks a source.
    async fn lookup_observed(
        &self,
        lookup: ScrapeLookup<'_>,
    ) -> Result<Vec<ScrapeCandidate>, DomainError> {
        lookup.check()?;
        let kind = lookup.kind.unwrap_or_else(|| classify(lookup.code));
        // The router identifies each leaf itself, so its merged result must not become a site answer.
        let primary = self.primary.as_ref();
        with_fallback(
            lookup,
            (primary, primary.answer_site(kind)),
            self.fallback
                .as_deref()
                .map(|source| (source, source.answer_site(kind))),
        )
        .await
    }

    pub async fn preview(
        &self,
        http: &dyn ScrapeHttp,
        store: &dyn LibraryStore,
        account: &str,
        folder: &str,
    ) -> Result<ScrapeOutcome, DomainError> {
        let budget = ItemBudget::new();
        let lookup = FolderLookup::read(store, account, folder)?;
        let work = FolderPreview {
            store,
            account,
            folder,
            lookup,
        };
        let request = ScrapeLookup::plain(http, &work.lookup.code, work.lookup.kind);
        budget
            .run(self.finish(&work, request, None))
            .await
            .unwrap_or_else(timed_out)
    }

    // reuse-ignore: this runs one look-up within its budget; the job worker calls it and owns the events.
    pub(crate) async fn preview_admitted(
        &self,
        http: &ThrottledHttp,
        work: FolderPreview<'_>,
        memory: Option<&AnswerMemory>,
        primary: Primary,
        on_stage: &(dyn Fn(ScrapeStage, Option<&ScrapeCandidate>) + Send + Sync),
    ) -> Result<ScrapeOutcome, DomainError> {
        let budget = ItemBudget::new();
        let http = ItemHttp(http, &budget);
        let observer = StageObserver {
            send: on_stage,
            first_seen: AtomicBool::new(false),
            primary,
        };
        on_stage(ScrapeStage::Metadata, None);
        let request = ScrapeLookup {
            observer: &observer,
            memory,
            ..ScrapeLookup::plain(&http, &work.lookup.code, Some(work.lookup.effective_kind()))
        };
        budget
            .run(self.finish(&work, request, Some(&observer)))
            .await
            .unwrap_or_else(timed_out)
    }

    async fn finish(
        &self,
        work: &FolderPreview<'_>,
        request: ScrapeLookup<'_>,
        stage: Option<&StageObserver<'_>>,
    ) -> Result<ScrapeOutcome, DomainError> {
        let mut hits = self.lookup_observed(request).await?;
        if hits.is_empty() {
            return Ok(ScrapeOutcome::NotFound);
        }
        if let Some(stage) = stage {
            stage.cover(None);
        }
        for hit in &mut hits {
            self.covers.resolve(request.http, work.store, hit).await?;
        }
        let old = work.store.work_metadata(work.account, work.folder)?;
        let removed = work.store.list_removed_values(work.account, work.folder)?;
        for hit in &mut hits {
            hit.diff = merge::additive(&mut old.clone(), &hit.metadata, &removed);
        }
        Ok(if hits.len() == 1 {
            ScrapeOutcome::Matched(Box::new(hits.remove(0)))
        } else {
            ScrapeOutcome::Ambiguous(hits)
        })
    }
}

fn timed_out() -> Result<ScrapeOutcome, DomainError> {
    Ok(ScrapeOutcome::Failed("timeout".into()))
}
