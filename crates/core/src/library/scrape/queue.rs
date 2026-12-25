use super::super::{CodeKind, D2PassVariant, LibraryStore, classify, merge, ports::*};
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

/// R6 `CodeKind` gate: only an empty identifier is rejected. `Unknown` shapes
/// (manual codes, unrecognised censored ids) still search, with JavDB as their
/// route (R9).
fn gate(code: &str) -> Result<(), DomainError> {
    if code.is_empty() {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

/// Primary lookup with the existing LIB-B12 fallback: fill from the secondary
/// only when the primary is empty or its single hit is incomplete.
async fn with_fallback(
    primary: &dyn ScrapeSource,
    fallback: Option<&dyn ScrapeSource>,
    http: &dyn ScrapeHttp,
    code: &str,
    kind: Option<CodeKind>,
) -> Result<Vec<ScrapeCandidate>, DomainError> {
    let mut matches = primary.lookup_kind(http, code, kind).await?;
    if let Some(fallback) = fallback {
        if matches.is_empty() {
            return fallback.lookup_kind(http, code, kind).await;
        }
        if let [hit] = matches.as_mut_slice()
            && incomplete(&hit.metadata)
        {
            let other = match fallback.lookup_kind(http, code, kind).await {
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

enum ItemCompletion<T> {
    Done(Result<T, DomainError>),
    TimedOut,
}

async fn with_item_budget<T>(
    work: impl std::future::Future<Output = Result<T, DomainError>>,
) -> ItemCompletion<T> {
    match tokio::time::timeout(
        std::time::Duration::from_millis(crate::limits::SCRAPE_ITEM_BUDGET_MS),
        work,
    )
    .await
    {
        Ok(result) => ItemCompletion::Done(result),
        Err(_) => ItemCompletion::TimedOut,
    }
}

impl Sources {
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
        gate(code)?;
        with_fallback(
            self.primary.as_ref(),
            self.fallback.as_deref(),
            http,
            code,
            kind,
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
        self.preview_with_stage(http, store, account, folder, &|_| {})
            .await
    }

    /// FB-05: one item is bounded by `SCRAPE_ITEM_BUDGET_MS`; stage progress is
    /// reported before metadata lookup and before cover matching (1/2 -> 2/2).
    pub async fn preview_with_stage(
        &self,
        http: &dyn ScrapeHttp,
        store: &dyn LibraryStore,
        account: &str,
        folder: &str,
        on_stage: &(dyn Fn(crate::library::ScrapeStage) + Send + Sync),
    ) -> Result<ScrapeOutcome, DomainError> {
        let old = store.work_metadata(account, folder)?;
        let kind = store
            .work_code_kind(account, folder)?
            .as_deref()
            .and_then(CodeKind::decode);
        let removed = store.list_removed_values(account, folder)?;
        let work = async {
            on_stage(crate::library::ScrapeStage::Metadata);
            let mut hits = self.lookup_kind(http, &old.code, kind).await?;
            if !hits.is_empty() {
                on_stage(crate::library::ScrapeStage::Cover);
            }
            for hit in &mut hits {
                self.covers.resolve(http, store, hit).await?;
                hit.diff = merge::additive(&mut old.clone(), &hit.metadata, &removed);
            }
            Ok::<_, DomainError>(hits)
        };
        let mut hits = match with_item_budget(work).await {
            ItemCompletion::Done(Ok(hits)) => hits,
            ItemCompletion::Done(Err(error)) => return Err(error),
            ItemCompletion::TimedOut => return Ok(ScrapeOutcome::Failed("timeout".into())),
        };
        Ok(match hits.len() {
            0 => ScrapeOutcome::NotFound,
            1 => ScrapeOutcome::Matched(Box::new(hits.remove(0))),
            _ => ScrapeOutcome::Ambiguous(hits),
        })
    }
}

/// R9: one `ScrapeSource` that selects the factory by `CodeKind`. Official
/// misses (empty or error) fall back to JavDB; the censored branch keeps the
/// LIB-B12 DMM-first shape.
pub struct ScrapeRouter {
    pub dmm: Arc<dyn ScrapeSource>,
    pub javdb: Arc<dyn ScrapeSource>,
    pub one_pondo: Arc<dyn ScrapeSource>,
    pub ten_musume: Arc<dyn ScrapeSource>,
    pub pacopacomama: Arc<dyn ScrapeSource>,
    pub carib: Arc<dyn ScrapeSource>,
    pub tokyo_hot: Arc<dyn ScrapeSource>,
}

/// Official source, falling back to JavDB on an empty result or any error
/// (R9: only the new routes fall back on `Err`).
async fn official_then_javdb(
    official: &dyn ScrapeSource,
    javdb: &dyn ScrapeSource,
    http: &dyn ScrapeHttp,
    code: &str,
) -> Result<Vec<ScrapeCandidate>, DomainError> {
    match official.lookup(http, code).await {
        Ok(hits) if !hits.is_empty() => Ok(hits),
        _ => javdb.lookup(http, code).await,
    }
}

impl ScrapeRouter {
    async fn route(
        &self,
        http: &dyn ScrapeHttp,
        code: &str,
        kind: CodeKind,
    ) -> Result<Vec<ScrapeCandidate>, DomainError> {
        match kind {
            CodeKind::Censored => {
                with_fallback(
                    self.dmm.as_ref(),
                    Some(self.javdb.as_ref()),
                    http,
                    code,
                    Some(kind),
                )
                .await
            }
            CodeKind::D2Pass(D2PassVariant::OnePondo) => {
                official_then_javdb(self.one_pondo.as_ref(), self.javdb.as_ref(), http, code).await
            }
            CodeKind::D2Pass(D2PassVariant::TenMusume) => {
                official_then_javdb(self.ten_musume.as_ref(), self.javdb.as_ref(), http, code).await
            }
            CodeKind::D2Pass(D2PassVariant::Pacopacomama) => {
                official_then_javdb(self.pacopacomama.as_ref(), self.javdb.as_ref(), http, code)
                    .await
            }
            // R9: ambiguous `MMDDYY_NNN` tries 1pondo, Paco, 10musume, then
            // Carib (CR-1: stored kinds are absent here, so `_` codes that the
            // folder prefix could not resolve still reach their factory).
            CodeKind::D2Pass(D2PassVariant::Ambiguous) => {
                for official in [
                    self.one_pondo.as_ref(),
                    self.pacopacomama.as_ref(),
                    self.ten_musume.as_ref(),
                    self.carib.as_ref(),
                ] {
                    if let Ok(hits) = official.lookup(http, code).await
                        && !hits.is_empty()
                    {
                        return Ok(hits);
                    }
                }
                self.javdb.lookup(http, code).await
            }
            CodeKind::Carib => {
                official_then_javdb(self.carib.as_ref(), self.javdb.as_ref(), http, code).await
            }
            CodeKind::TokyoHot => {
                official_then_javdb(self.tokyo_hot.as_ref(), self.javdb.as_ref(), http, code).await
            }
            // R9: HEYZO official is not wired in phase one; FC2 uses JavDB.
            CodeKind::Heyzo | CodeKind::Fc2 | CodeKind::Unknown => {
                self.javdb.lookup(http, code).await
            }
        }
    }
}

impl ScrapeSource for ScrapeRouter {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            gate(code)?;
            self.route(http, code, classify(code)).await
        })
    }
    fn lookup_kind<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
        kind: Option<CodeKind>,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            gate(code)?;
            self.route(http, code, kind.unwrap_or_else(|| classify(code)))
                .await
        })
    }
    /// Every route asks JavDB last.
    fn refusing_source(&self) -> Option<ScrapeSourceKind> {
        self.javdb.refusing_source()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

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
            (self.id == "javdb").then_some(ScrapeSourceKind::JavDb)
        }
    }

    struct Rig {
        router: ScrapeRouter,
        dmm: Arc<Fake>,
        javdb: Arc<Fake>,
        one: Arc<Fake>,
        ten: Arc<Fake>,
        paco: Arc<Fake>,
        carib: Arc<Fake>,
        tokyo: Arc<Fake>,
    }
    fn rig() -> Rig {
        let dmm = Arc::new(Fake::new("dmm"));
        let javdb = Arc::new(Fake::new("javdb"));
        let one = Arc::new(Fake::new("1pondo"));
        let ten = Arc::new(Fake::new("10musume"));
        let paco = Arc::new(Fake::new("paco"));
        let carib = Arc::new(Fake::new("carib"));
        let tokyo = Arc::new(Fake::new("tokyohot"));
        Rig {
            router: ScrapeRouter {
                dmm: dmm.clone(),
                javdb: javdb.clone(),
                one_pondo: one.clone(),
                ten_musume: ten.clone(),
                pacopacomama: paco.clone(),
                carib: carib.clone(),
                tokyo_hot: tokyo.clone(),
            },
            dmm,
            javdb,
            one,
            ten,
            paco,
            carib,
            tokyo,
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

        // HEYZO has no phase-one official source; FC2 uses JavDB directly.
        let r = rig();
        r.javdb.hits();
        assert_eq!(first_id(&r, "HEYZO-1234").await, "javdb");
        assert_eq!(r.one.calls() + r.carib.calls() + r.tokyo.calls(), 0);

        let r = rig();
        r.javdb.hits();
        assert_eq!(first_id(&r, "FC2-PPV-1234567").await, "javdb");
    }

    #[test]
    fn lc60_the_router_names_the_source_that_can_refuse() {
        let router = rig().router;
        assert_eq!(router.refusing_source(), Some(ScrapeSourceKind::JavDb));
        assert_eq!(router.dmm.refusing_source(), None);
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
    }

    #[tokio::test(start_paused = true)]
    async fn scrape_item_hard_budget_15s() {
        let started = tokio::time::Instant::now();
        let completion = with_item_budget(std::future::pending::<
            Result<Vec<ScrapeCandidate>, DomainError>,
        >())
        .await;
        assert!(matches!(completion, ItemCompletion::TimedOut));
        assert_eq!(
            started.elapsed(),
            std::time::Duration::from_millis(crate::limits::SCRAPE_ITEM_BUDGET_MS),
            "one item stops at the hard 15 s budget instead of hanging in 正在查找"
        );
    }
}
