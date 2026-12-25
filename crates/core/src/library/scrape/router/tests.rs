use super::routing::*;
use crate::library::{CodeKind, ports::*};
use mypikpak_domain::{error::DomainError, library::*};
use std::sync::Arc;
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
