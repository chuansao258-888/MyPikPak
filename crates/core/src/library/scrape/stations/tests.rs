use super::*;
use crate::library::scrape::{
    budget::ItemBudget,
    lookup::IgnoreLookup,
    memory::AnswerMemory,
    queue::{ItemHttp, ScrapeRouter},
    throttle::{Diagnostics, ThrottledHttp},
};
use mypikpak_domain::library::{CoverSource, ScrapeDiff, ScrapeSourceKind};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

type Log = Arc<Mutex<Vec<&'static str>>>;

#[derive(Clone)]
enum Answer {
    Hit(Box<NfoMetadata>),
    Nothing,
    Fails(DomainError),
    Silent,
}

/// One station with a fixed answer; it writes its name into the common log.
struct Station(&'static str, Answer, Log);

impl ScrapeSource for Station {
    fn lookup<'a>(
        &'a self,
        _: &'a dyn ScrapeHttp,
        _: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            self.2.lock().unwrap().push(self.0);
            match &self.1 {
                Answer::Hit(metadata) => Ok(vec![ScrapeCandidate {
                    candidate_id: self.0.into(),
                    source: ScrapeSourceKind::Dmm,
                    metadata: metadata.as_ref().clone(),
                    cover: CoverSource::NoOfficialCover,
                    diff: ScrapeDiff::default(),
                }]),
                Answer::Nothing => Ok(vec![]),
                Answer::Fails(error) => Err(*error),
                Answer::Silent => std::future::pending().await,
            }
        })
    }
    fn serves(&self, code: &str) -> bool {
        code.starts_with("KV-")
    }
}

struct NoNetwork;
impl ScrapeHttp for NoNetwork {
    fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        Box::pin(async { Err(DomainError::NetworkFailed) })
    }
}
impl Diagnostics for NoNetwork {
    fn record(&self, _: Site, _: u16, _: Duration) {}
}

struct Rig {
    router: ScrapeRouter,
    log: Log,
    code: &'static str,
}

impl Rig {
    fn new(dmm: Answer, maker: Answer, javdb: Answer) -> Self {
        let log = Log::default();
        let station = |name, answer| Arc::new(Station(name, answer, log.clone()));
        let other = station("other", Answer::Nothing);
        Self {
            router: ScrapeRouter {
                dmm: station("dmm", dmm),
                maker: station("maker", maker),
                javdb: station("javdb", javdb),
                one_pondo: other.clone(),
                ten_musume: other.clone(),
                pacopacomama: other.clone(),
                carib: other.clone(),
                tokyo_hot: other,
            },
            log,
            code: "KV-116",
        }
    }

    fn asked(&self) -> Vec<&'static str> {
        self.log.lock().unwrap().clone()
    }

    /// The look-up as a job runs it, within the time of one work.
    async fn look_up(&self) -> Option<Result<Vec<ScrapeCandidate>, DomainError>> {
        self.remembering(None).await
    }

    async fn remembering(
        &self,
        memory: Option<&AnswerMemory>,
    ) -> Option<Result<Vec<ScrapeCandidate>, DomainError>> {
        self.observed(memory, &IgnoreLookup).await
    }

    async fn observed(
        &self,
        memory: Option<&AnswerMemory>,
        observer: &dyn ScrapeObserver,
    ) -> Option<Result<Vec<ScrapeCandidate>, DomainError>> {
        let http = ThrottledHttp::new(Arc::new(NoNetwork), Arc::new(NoNetwork));
        let budget = ItemBudget::new();
        let http = ItemHttp(&http, &budget);
        let lookup = ScrapeLookup {
            memory,
            observer,
            ..ScrapeLookup::plain(&http, self.code, None)
        };
        budget.run(self.router.lookup_observed(lookup)).await
    }

    /// Whether the look-up ends `ms` after its start (3 ms for the grain of the timers).
    async fn ends_at(&self, ms: u64) -> bool {
        let started = crate::shared::clock::monotonic_now();
        self.look_up().await.expect("in time").unwrap();
        let end = Duration::from_millis(ms);
        (end..=end + Duration::from_millis(3)).contains(&started.elapsed())
    }
}

fn hit(fields: impl FnOnce(&mut NfoMetadata)) -> Answer {
    let mut metadata = NfoMetadata {
        code: "KV-116".into(),
        ..Default::default()
    };
    fields(&mut metadata);
    Answer::Hit(Box::new(metadata))
}

/// What the page of a maker gives.
fn maker_page(m: &mut NfoMetadata) {
    m.title = "maker title".into();
    m.studio = "maker studio".into();
    m.label = "maker label".into();
    m.release_date = "2017-10-01".into();
    m.fanart = "maker jacket".into();
    m.runtime_min = Some(128);
    m.actors = vec!["performer".into()];
}

fn javdb_page(m: &mut NfoMetadata) {
    m.title = "javdb title".into();
    m.original_title = "original".into();
    m.plot = "plot".into();
    m.series = "series".into();
    m.rating = Some(4.);
    m.tags = vec!["tag".into()];
    m.directors = vec!["director".into()];
}

fn complete(m: &mut NfoMetadata) {
    maker_page(m);
    javdb_page(m);
}

#[tokio::test(start_paused = true)]
async fn src_m1_a_the_maker_is_asked_before_javdb() {
    for dmm in [Answer::Nothing, Answer::Fails(DomainError::NetworkFailed)] {
        let rig = Rig::new(dmm, hit(maker_page), hit(javdb_page));
        let hits = rig.look_up().await.unwrap().unwrap();
        assert_eq!(hits[0].candidate_id, "maker");
        assert_eq!(rig.asked(), ["dmm", "maker", "javdb"]);
    }
    for maker in [Answer::Nothing, Answer::Fails(DomainError::NetworkFailed)] {
        let rig = Rig::new(Answer::Nothing, maker, hit(javdb_page));
        let hits = rig.look_up().await.unwrap().unwrap();
        assert_eq!(hits[0].candidate_id, "javdb");
        assert_eq!(rig.asked(), ["dmm", "maker", "javdb"]);
    }
}

#[tokio::test(start_paused = true)]
async fn src_m1_d_javdb_fills_only_the_empty_fields_of_a_maker_hit() {
    let rig = Rig::new(Answer::Nothing, hit(maker_page), hit(javdb_page));
    let hits = rig.look_up().await.unwrap().unwrap();
    let m = &hits[0].metadata;
    assert_eq!((m.title.as_str(), m.plot.as_str()), ("maker title", "plot"));
    assert_eq!(m.tags, ["tag"]);
    assert_eq!(m.studio, "maker studio");
}

#[tokio::test(start_paused = true)]
async fn src_m1_d_a_hit_survives_a_javdb_that_refuses_or_is_silent() {
    for javdb in [
        Answer::Fails(DomainError::ScrapeSourceUnavailable),
        Answer::Fails(DomainError::RateLimited),
        Answer::Silent,
    ] {
        for (dmm, id) in [(Answer::Nothing, "maker"), (hit(|_| {}), "dmm")] {
            let rig = Rig::new(dmm, hit(maker_page), javdb.clone());
            let started = crate::shared::clock::monotonic_now();
            let hits = rig.look_up().await.expect("in time").unwrap();
            assert_eq!(hits[0].candidate_id, id);
            // The maker fills a hit of DMM too.
            assert_eq!(hits[0].metadata.title, "maker title");
            // The cover still has its time (1 ms for the grain of the timer).
            let end = crate::limits::SCRAPE_ITEM_BUDGET_MS - limits::SCRAPE_FILL_LEAVES_MS + 1;
            assert!(started.elapsed() <= Duration::from_millis(end));
        }
    }
}

/// R6-1: the order and the safety of a hit hold for a label without a maker too.
#[tokio::test(start_paused = true)]
async fn src_m1_r6_1_a_label_without_a_maker_follows_the_same_order() {
    let ask = |dmm, javdb| Rig {
        code: "SSIS-001",
        ..Rig::new(dmm, hit(maker_page), javdb)
    };
    for javdb in [
        Answer::Fails(DomainError::ScrapeSourceUnavailable),
        Answer::Fails(DomainError::RateLimited),
        Answer::Silent,
    ] {
        let rig = ask(hit(maker_page), javdb);
        let hits = rig.look_up().await.expect("in time").unwrap();
        assert_eq!(hits[0].candidate_id, "dmm");
        assert_eq!(rig.asked(), ["dmm", "javdb"]);
    }
    for dmm in [
        Answer::Nothing,
        Answer::Fails(DomainError::NetworkFailed),
        Answer::Silent,
    ] {
        let rig = ask(dmm, hit(javdb_page));
        let hits = rig.look_up().await.expect("in time").unwrap();
        assert_eq!(hits[0].candidate_id, "javdb");
        assert_eq!(rig.asked(), ["dmm", "javdb"]);
    }
}

#[tokio::test(start_paused = true)]
async fn src_m1_d_a_complete_hit_of_dmm_does_not_ask_the_maker() {
    let rig = Rig::new(hit(maker_page), hit(maker_page), hit(javdb_page));
    let hits = rig.look_up().await.unwrap().unwrap();
    assert_eq!(hits[0].metadata.plot, "plot");
    assert_eq!(rig.asked(), ["dmm", "javdb"]);
}

#[tokio::test(start_paused = true)]
async fn src_m1_a_silent_stations_leave_time_for_the_next_one() {
    let rig = Rig::new(Answer::Silent, Answer::Silent, hit(javdb_page));
    let hits = rig.look_up().await.expect("in time").unwrap();
    assert_eq!(hits[0].candidate_id, "javdb");
    assert_eq!(rig.asked(), ["dmm", "maker", "javdb"]);
}

#[tokio::test(start_paused = true)]
async fn src_m1_a_without_a_hit_the_answer_is_the_one_of_javdb() {
    for maker in [Answer::Nothing, Answer::Fails(DomainError::NetworkFailed)] {
        let refused = Answer::Fails(DomainError::ScrapeSourceUnavailable);
        let rig = Rig::new(Answer::Nothing, maker.clone(), refused);
        assert_eq!(
            rig.look_up().await.unwrap().err(),
            Some(DomainError::ScrapeSourceUnavailable)
        );
        let rig = Rig::new(Answer::Nothing, maker, Answer::Nothing);
        assert!(rig.look_up().await.unwrap().unwrap().is_empty());
    }
    // A JavDB that does not answer ends as the time-out of the work, as before.
    let rig = Rig::new(Answer::Nothing, Answer::Nothing, Answer::Silent);
    assert!(rig.look_up().await.is_none());
    // An empty JavDB does not hide that DMM failed.
    let failed = Answer::Fails(DomainError::DriveInvalidResponse);
    let rig = Rig::new(failed, Answer::Nothing, Answer::Nothing);
    assert_eq!(
        rig.look_up().await.unwrap().err(),
        Some(DomainError::DriveInvalidResponse)
    );
}

#[tokio::test(start_paused = true)]
async fn src_m1_the_memory_never_keeps_an_answer_of_the_maker() {
    let memory = AnswerMemory::default();
    // The maker has everything: nothing of it is stored for DMM or JavDB.
    let rig = Rig::new(Answer::Nothing, hit(complete), Answer::Nothing);
    rig.remembering(Some(&memory)).await.unwrap().unwrap();
    // DMM, filled by the maker and by JavDB, is complete but a mixture.
    let mixed = Rig::new(hit(|_| {}), hit(maker_page), hit(javdb_page));
    let hits = mixed.remembering(Some(&memory)).await.unwrap().unwrap();
    assert!(!incomplete(&hits[0].metadata));
    let kind = crate::library::CodeKind::Censored;
    for site in [Site::Dmm, Site::JavDb, Site::KnightsVisual] {
        assert!(memory.get("KV-116", kind, site).is_none(), "{site:?}");
    }
    // Without the maker the two answers are kept as before.
    let rig = Rig::new(hit(maker_page), Answer::Nothing, hit(javdb_page));
    rig.remembering(Some(&memory)).await.unwrap().unwrap();
    rig.remembering(Some(&memory)).await.unwrap().unwrap();
    assert_eq!(rig.asked(), ["dmm", "javdb"]);
}

#[tokio::test(start_paused = true)]
async fn src_m1_r6_5_a_silent_maker_has_five_seconds_of_its_own() {
    let rig = Rig::new(Answer::Nothing, Answer::Silent, hit(javdb_page));
    assert!(rig.ends_at(5_000).await);
    assert_eq!(rig.asked(), ["dmm", "maker", "javdb"]);
}

#[tokio::test(start_paused = true)]
async fn src_m1_r6_9_dmm_ends_at_seven_seconds_and_the_maker_at_ten() {
    let rig = Rig {
        code: "SSIS-001",
        ..Rig::new(Answer::Silent, Answer::Silent, hit(javdb_page))
    };
    assert!(rig.ends_at(7_000).await);
    // Three of the five seconds of the maker are left after a silent DMM.
    let rig = Rig::new(Answer::Silent, Answer::Silent, hit(javdb_page));
    assert!(rig.ends_at(10_000).await);
}

#[tokio::test(start_paused = true)]
async fn src_m1_r6_6_a_maker_without_an_answer_is_asked_again() {
    let kind = crate::library::CodeKind::Censored;
    for (maker, kept) in [
        (Answer::Nothing, true),
        (Answer::Fails(DomainError::NetworkFailed), false),
        (Answer::Silent, false),
    ] {
        let dmm = hit(|m| {
            maker_page(m);
            m.label.clear();
        });
        let javdb = hit(|m| {
            javdb_page(m);
            m.label = "javdb label".into();
        });
        let memory = AnswerMemory::default();
        let rig = Rig::new(dmm, maker, javdb);
        for _ in 0..2 {
            let hits = rig.remembering(Some(&memory)).await.unwrap().unwrap();
            assert!(!incomplete(&hits[0].metadata));
            assert_eq!(memory.get("KV-116", kind, Site::Dmm).is_some(), kept);
        }
        let asked = rig.asked().iter().filter(|name| **name == "maker").count();
        assert_eq!(asked, if kept { 1 } else { 2 });
    }
}

#[tokio::test(start_paused = true)]
async fn src_m1_r6_9_a_cut_off_dmm_frees_its_lane_and_is_not_remembered() {
    struct Lane(Log);
    impl ScrapeObserver for Lane {
        fn primary_done(&self) {
            self.0.lock().unwrap().push("lane free");
        }
    }
    let memory = AnswerMemory::default();
    let rig = Rig::new(Answer::Silent, Answer::Nothing, hit(complete));
    let hits = rig.observed(Some(&memory), &Lane(rig.log.clone())).await;
    assert_eq!(hits.unwrap().unwrap()[0].candidate_id, "javdb");
    assert_eq!(rig.asked(), ["dmm", "lane free", "maker", "javdb"]);
    let kind = crate::library::CodeKind::Censored;
    assert!(memory.get("KV-116", kind, Site::Dmm).is_none());
    assert!(memory.get("KV-116", kind, Site::JavDb).is_some());
}
