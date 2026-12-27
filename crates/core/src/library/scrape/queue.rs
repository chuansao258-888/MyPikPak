use super::{
    ScrapeLookup, admission::Primary, budget::ItemBudget, lookup::with_fallback,
    memory::AnswerMemory, throttle::ThrottledHttp,
};
use crate::library::{CodeKind, LibraryStore, ScrapeStage, classify, merge, ports::*, tag_names};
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

pub(super) struct ItemHttp<'a>(pub(super) &'a ThrottledHttp, pub(super) &'a ItemBudget);
impl ScrapeHttp for ItemHttp<'_> {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        self.0.send_with_budget(request, Some(self.1))
    }

    fn ready(&self, site: Site) -> LibraryFuture<'_, ()> {
        self.0.ready(site)
    }

    fn cover_budget<'a>(&'a self, work: LibraryFuture<'a, ()>) -> LibraryFuture<'a, ()> {
        Box::pin(async move { self.1.cover(work).await.unwrap_or(Ok(())) })
    }

    fn step<'a>(&'a self, time: StepTime, work: LibraryFuture<'a, ()>) -> LibraryFuture<'a, ()> {
        Box::pin(async move { self.1.step(time, work).await.unwrap_or(Ok(())) })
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
        let mut hits = with_fallback(
            lookup,
            (primary, primary.answer_site(kind)),
            self.fallback
                .as_deref()
                .map(|source| (source, source.answer_site(kind))),
        )
        .await?;
        for hit in &mut hits {
            tag_names::unify(&mut hit.metadata.tags);
        }
        Ok(hits)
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
        reuse_memory: bool,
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
            reuse_memory,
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::library::D2PassVariant;
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    };
    use std::time::Duration;

    struct NoHttp;
    impl ScrapeHttp for NoHttp {
        fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            Box::pin(async { Err(DomainError::NetworkFailed) })
        }
    }

    struct Fake {
        id: &'static str,
        hit: AtomicBool,
        err: AtomicBool,
        calls: AtomicUsize,
    }
    impl Fake {
        fn new(id: &'static str) -> Self {
            Self {
                id,
                hit: AtomicBool::new(false),
                err: AtomicBool::new(false),
                calls: AtomicUsize::new(0),
            }
        }
        fn hits(&self) {
            self.hit.store(true, SeqCst);
        }
        fn fails(&self) {
            self.err.store(true, SeqCst);
        }
        fn calls(&self) -> usize {
            self.calls.load(SeqCst)
        }
    }
    impl ScrapeSource for Fake {
        fn lookup<'a>(
            &'a self,
            _: &'a dyn ScrapeHttp,
            _: &'a str,
        ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
            Box::pin(async move {
                self.calls.fetch_add(1, SeqCst);
                if self.err.load(SeqCst) {
                    return Err(DomainError::NetworkFailed);
                }
                if !self.hit.load(SeqCst) {
                    return Ok(vec![]);
                }
                Ok(vec![ScrapeCandidate {
                    candidate_id: self.id.into(),
                    source: ScrapeSourceKind::JavDb,
                    metadata: NfoMetadata::default(),
                    cover: CoverSource::NoOfficialCover,
                    diff: ScrapeDiff::default(),
                }])
            })
        }
        fn refusing_source(&self) -> Option<ScrapeSourceKind> {
            match self.id {
                "javdb" => Some(ScrapeSourceKind::JavDb),
                "javlibrary" => Some(ScrapeSourceKind::JavLibrary),
                _ => None,
            }
        }
        fn serves(&self, code: &str) -> bool {
            self.id != "maker" || code.starts_with("KV-")
        }
    }

    struct Rig {
        router: ScrapeRouter,
        dmm: Arc<Fake>,
        javlibrary: Arc<Fake>,
        javdb: Arc<Fake>,
        one: Arc<Fake>,
        ten: Arc<Fake>,
        paco: Arc<Fake>,
        carib: Arc<Fake>,
        carib_pr: Arc<Fake>,
        tokyo: Arc<Fake>,
        fc2: Arc<Fake>,
        h4610: Arc<Fake>,
        maker: Arc<Fake>,
    }
    fn rig() -> Rig {
        let dmm = Arc::new(Fake::new("dmm"));
        let javlibrary = Arc::new(Fake::new("javlibrary"));
        let javdb = Arc::new(Fake::new("javdb"));
        let one = Arc::new(Fake::new("1pondo"));
        let ten = Arc::new(Fake::new("10musume"));
        let paco = Arc::new(Fake::new("paco"));
        let carib = Arc::new(Fake::new("carib"));
        let carib_pr = Arc::new(Fake::new("caribpr"));
        let tokyo = Arc::new(Fake::new("tokyohot"));
        let fc2 = Arc::new(Fake::new("fc2"));
        let h4610 = Arc::new(Fake::new("h4610"));
        let maker = Arc::new(Fake::new("maker"));
        Rig {
            router: ScrapeRouter {
                dmm: dmm.clone(),
                javlibrary: javlibrary.clone(),
                javdb: javdb.clone(),
                one_pondo: one.clone(),
                ten_musume: ten.clone(),
                pacopacomama: paco.clone(),
                carib: carib.clone(),
                carib_pr: carib_pr.clone(),
                tokyo_hot: tokyo.clone(),
                fc2: fc2.clone(),
                h4610: h4610.clone(),
                maker: maker.clone(),
            },
            dmm,
            javlibrary,
            javdb,
            one,
            ten,
            paco,
            carib,
            carib_pr,
            tokyo,
            fc2,
            h4610,
            maker,
        }
    }

    async fn first_id(rig: &Rig, code: &str) -> String {
        let hits = rig.router.lookup(&NoHttp, code).await.unwrap();
        hits[0].candidate_id.clone()
    }

    #[tokio::test]
    async fn scrx_router_dispatch_by_kind() {
        let r = rig();
        r.dmm.hits();
        assert_eq!(first_id(&r, "SSIS-001").await, "dmm");
        assert_eq!(r.dmm.calls(), 1);

        let r = rig();
        r.ten.hits();
        assert_eq!(first_id(&r, "010121_01").await, "10musume");
        assert_eq!(r.one.calls(), 0);
        assert_eq!(r.javdb.calls(), 0);

        // Ambiguous order is 1pondo → Paco → 10musume.
        let r = rig();
        r.paco.hits();
        assert_eq!(first_id(&r, "010121_001").await, "paco");
        assert_eq!(r.one.calls(), 1);
        assert_eq!(r.ten.calls(), 0);

        let r = rig();
        r.carib.hits();
        assert_eq!(first_id(&r, "010121-001").await, "carib");

        let r = rig();
        r.tokyo.hits();
        assert_eq!(first_id(&r, "N1500").await, "tokyohot");

        // HEYZO has no phase-one official source; FC2 has its own site first.
        let r = rig();
        r.javdb.hits();
        assert_eq!(first_id(&r, "HEYZO-1234").await, "javdb");
        assert_eq!(r.one.calls() + r.carib.calls() + r.tokyo.calls(), 0);

        let r = rig();
        r.fc2.hits();
        assert_eq!(first_id(&r, "FC2-PPV-1234567").await, "fc2");
        assert_eq!(r.javdb.calls(), 0);
    }

    async fn first_of(rig: &Rig, code: &str, kind: CodeKind) -> String {
        let hits = rig.router.lookup_kind(&NoHttp, code, Some(kind)).await;
        hits.unwrap()[0].candidate_id.clone()
    }

    #[tokio::test]
    async fn sbr_r15_each_site_only_gets_its_own_numbers() {
        let r = rig();
        r.carib_pr.hits();
        let kind = CodeKind::D2Pass(D2PassVariant::CaribPr);
        assert_eq!(first_of(&r, "010121_001", kind).await, "caribpr");
        assert_eq!((r.carib.calls(), r.fc2.calls(), r.h4610.calls()), (0, 0, 0));

        let r = rig();
        r.h4610.hits();
        assert_eq!(first_id(&r, "C0930-KI220101").await, "h4610");
        assert_eq!(
            (r.carib_pr.calls(), r.fc2.calls(), r.carib.calls()),
            (0, 0, 0)
        );
    }

    #[tokio::test]
    async fn sbr_r15_javdb_comes_after_the_own_site() {
        for (code, kind) in [
            ("FC2-PPV-1234567", CodeKind::Fc2),
            ("010121_001", CodeKind::D2Pass(D2PassVariant::CaribPr)),
            ("H0930-ORI1000", CodeKind::H4610),
        ] {
            let r = rig();
            r.javdb.hits();
            assert_eq!(first_of(&r, code, kind).await, "javdb");
            let own = r.fc2.calls() + r.carib_pr.calls() + r.h4610.calls();
            assert_eq!((own, r.javdb.calls()), (1, 1), "{code}");
            assert_eq!(r.javlibrary.calls(), 0, "{code}");
        }
    }

    #[tokio::test]
    async fn src_m1_a_only_a_label_of_the_table_reaches_the_maker() {
        let r = rig();
        r.maker.hits();
        assert_eq!(first_id(&r, "KV-116").await, "maker");
        assert_eq!(r.dmm.calls(), 1);

        // Another label asks DMM, then JavDB, also when DMM fails (R6-1).
        let r = rig();
        r.maker.hits();
        assert!(
            r.router
                .lookup(&NoHttp, "SSIS-001")
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!((r.dmm.calls(), r.javdb.calls(), r.maker.calls()), (1, 1, 0));
        r.dmm.fails();
        assert!(r.router.lookup(&NoHttp, "SSIS-001").await.is_err());
        assert_eq!((r.dmm.calls(), r.javdb.calls(), r.maker.calls()), (2, 2, 0));
        r.javdb.hits();
        assert_eq!(first_id(&r, "SSIS-001").await, "javdb");
        assert_eq!(r.maker.calls(), 0);
    }

    #[test]
    fn lc60_the_router_names_the_source_that_can_refuse() {
        let router = rig().router;
        assert_eq!(router.refusing_source(), Some(ScrapeSourceKind::JavDb));
        assert_eq!(
            router.javlibrary.refusing_source(),
            Some(ScrapeSourceKind::JavLibrary)
        );
        assert_eq!(router.dmm.refusing_source(), None);
    }

    struct Tagged(&'static [&'static str]);
    impl ScrapeSource for Tagged {
        fn lookup<'a>(
            &'a self,
            _: &'a dyn ScrapeHttp,
            _: &'a str,
        ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
            Box::pin(async move {
                Ok(vec![ScrapeCandidate {
                    candidate_id: "tagged".into(),
                    source: ScrapeSourceKind::Dmm,
                    metadata: NfoMetadata {
                        tags: self.0.iter().map(|tag| (*tag).into()).collect(),
                        ..Default::default()
                    },
                    cover: CoverSource::NoOfficialCover,
                    diff: ScrapeDiff::default(),
                }])
            })
        }
    }

    /// Covers that ask nothing: every address gives the same picture and is written down.
    #[derive(Default)]
    pub(crate) struct FixedCovers {
        pub picture: &'static [u8],
        pub asked: Mutex<Vec<String>>,
    }
    impl CoverResolver for FixedCovers {
        fn resolve<'a>(
            &'a self,
            _: &'a dyn ScrapeHttp,
            _: &'a dyn LibraryStore,
            _: &'a mut ScrapeCandidate,
        ) -> LibraryFuture<'a, ()> {
            Box::pin(async { Ok(()) })
        }
        fn image<'a>(&'a self, _: &'a dyn ScrapeHttp, url: &'a str) -> LibraryFuture<'a, Vec<u8>> {
            self.asked.lock().unwrap().push(url.to_owned());
            Box::pin(async { Ok(self.picture.to_vec()) })
        }
    }

    async fn tags_of(source: &'static [&'static str]) -> NfoMetadata {
        let sources = Sources {
            primary: Arc::new(Tagged(source)),
            fallback: None,
            covers: Arc::new(FixedCovers::default()),
        };
        let mut hits = sources.lookup(&NoHttp, "SSIS-001").await.unwrap();
        hits.remove(0).metadata
    }

    #[tokio::test]
    async fn lib_b73_dmm_and_javdb_candidates_of_one_work_give_one_tag() {
        let mut dmm = tags_of(&["単体作品", "ハイビジョン"]).await;
        let javdb = tags_of(&["單體作品"]).await;
        assert_eq!(dmm.tags, ["单体作品"]);
        assert_eq!(javdb.tags, ["单体作品"]);
        assert!(
            merge::additive(&mut dmm, &javdb, &[])
                .additions
                .tags
                .is_empty()
        );
    }

    #[tokio::test]
    async fn scrx_router_err_falls_back_to_javdb() {
        let r = rig();
        r.carib.fails();
        r.javdb.hits();
        assert_eq!(first_id(&r, "010121-001").await, "javdb");
        assert_eq!(r.carib.calls(), 1);
        assert_eq!(r.javdb.calls(), 1);
    }

    #[tokio::test]
    async fn scrx_router_uses_stored_kind() {
        // `010121_001` classifies as Ambiguous; the stored kind must win and
        // skip the 1pondo/Paco guesses.
        let r = rig();
        r.ten.hits();
        let hits = r
            .router
            .lookup_kind(
                &NoHttp,
                "010121_001",
                Some(CodeKind::D2Pass(D2PassVariant::TenMusume)),
            )
            .await
            .unwrap();
        assert_eq!(hits[0].candidate_id, "10musume");
        assert_eq!(r.one.calls(), 0);
        assert_eq!(r.paco.calls(), 0);
    }

    #[tokio::test]
    async fn scrx_router_carib_underscore_routes_to_carib() {
        // A `carib-010121_001` folder stores value `010121_001` + kind Carib;
        // the stored kind must reach Carib instead of the Ambiguous chain.
        let r = rig();
        r.carib.hits();
        let hits = r
            .router
            .lookup_kind(&NoHttp, "010121_001", Some(CodeKind::Carib))
            .await
            .unwrap();
        assert_eq!(hits[0].candidate_id, "carib");
        assert_eq!(r.one.calls(), 0);
        assert_eq!(r.paco.calls(), 0);
        assert_eq!(r.ten.calls(), 0);

        // Without a stored kind the Ambiguous chain still reaches Carib last.
        let r = rig();
        r.carib.hits();
        assert_eq!(first_id(&r, "010121_001").await, "carib");
        assert_eq!(r.one.calls(), 1);
        assert_eq!(r.paco.calls(), 1);
        assert_eq!(r.ten.calls(), 1);
        assert_eq!(r.carib_pr.calls(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn scrape_item_hard_budget_15s() {
        let budget = ItemBudget::new();
        let started = crate::shared::clock::monotonic_now();
        assert_eq!(budget.run(std::future::pending::<()>()).await, None);
        assert_eq!(
            started.elapsed(),
            Duration::from_millis(crate::limits::SCRAPE_ITEM_BUDGET_MS)
        );
    }
}
