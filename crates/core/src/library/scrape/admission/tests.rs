use super::*;
use crate::library::ports::*;
use std::{
    future::{Future, poll_fn},
    pin::Pin,
    sync::Mutex,
    task::{Context, Poll},
    time::Duration,
};

#[derive(Default)]
struct Transport(Mutex<Vec<(String, bool)>>);

impl ScrapeHttp for Transport {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        Box::pin(async move {
            self.0.lock().unwrap().push((request.url.clone(), true));
            if request.url == "cover" {
                tokio::time::sleep(Duration::from_secs(20)).await;
            }
            self.0.lock().unwrap().push((request.url, false));
            Ok(HttpResponse {
                status: 200,
                body: vec![],
                location: None,
            })
        })
    }
}

fn request(label: &str) -> HttpRequest {
    HttpRequest {
        site: Site::Dmm,
        url: label.into(),
        json: None,
        no_redirect: true,
        retry: false,
        max_bytes: None,
    }
}

struct Queue<T> {
    pending: Vec<(Option<Site>, T)>,
}

impl<T> Queue<T> {
    fn next(&mut self, busy: &[Option<Site>]) -> Option<(Option<Site>, T)> {
        let index = self
            .pending
            .iter()
            .position(|(route, _)| !busy.iter().any(|busy_route| busy_route == route))?;
        Some(self.pending.remove(index))
    }
}

struct StillPump {
    closed: bool,
}

impl Pump for StillPump {
    fn pump(&mut self, _: &mut Context<'_>) -> bool {
        false
    }

    fn closed(&self) -> bool {
        self.closed
    }
}

struct NeverEnds<'a> {
    polls: &'a std::sync::atomic::AtomicUsize,
}

impl Future for NeverEnds<'_> {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
        let count = self.polls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        assert!(count < 100, "run_pull polled a pending work again");
        Poll::Pending
    }
}

#[tokio::test(start_paused = true)]
async fn lib_b30_look_up_overlaps_the_cover_of_the_last_work() {
    let http = Transport::default();
    let mut queue = Queue {
        pending: vec![(Some(Site::Dmm), "first"), (Some(Site::Dmm), "second")],
    };
    let mut pump = StillPump { closed: true };
    run_pull(
        &mut pump,
        |busy: &[Option<Site>]| queue.next(busy),
        |work, primary| {
            let http = &http;
            async move {
                http.send(request(work)).await.unwrap();
                primary.done();
                if work == "first" {
                    http.send(request("cover")).await.unwrap();
                }
            }
        },
    )
    .await;
    let log = http.0.into_inner().unwrap();
    let index = |label, start| {
        log.iter()
            .position(|(url, edge)| url == label && *edge == start)
            .unwrap()
    };
    assert!(index("first", false) < index("second", true));
    assert!(index("cover", true) < index("second", true));
    assert!(index("second", false) < index("cover", false));
}

#[tokio::test(start_paused = true)]
async fn lib_b30_waiting_for_admission_costs_no_budget() {
    let clock = crate::shared::clock::monotonic_now;
    let before = clock();
    let mut queue = Queue {
        pending: vec![(Some(Site::Dmm), false), (Some(Site::Dmm), true)],
    };
    let mut pump = StillPump { closed: true };
    run_pull(
        &mut pump,
        |busy: &[Option<Site>]| queue.next(busy),
        |second, _| async move {
            if !second {
                tokio::time::sleep(Duration::from_millis(
                    crate::limits::SCRAPE_ITEM_BUDGET_MS + 1,
                ))
                .await;
            } else {
                assert!(
                    clock() - before > Duration::from_millis(crate::limits::SCRAPE_ITEM_BUDGET_MS)
                );
                let budget = crate::library::scrape::budget::ItemBudget::new();
                assert_eq!(
                    budget
                        .run(async {
                            tokio::time::sleep(Duration::from_secs(1)).await;
                            42
                        })
                        .await,
                    Some(42)
                );
            }
        },
    )
    .await;
}

#[tokio::test(start_paused = true)]
async fn lib_b30_at_most_four_works_are_open_across_routes() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let open = AtomicUsize::new(0);
    let high = AtomicUsize::new(0);
    let mut queue = Queue {
        pending: Site::ALL.into_iter().map(|site| (Some(site), ())).collect(),
    };
    let mut pump = StillPump { closed: true };
    run_pull(
        &mut pump,
        |busy: &[Option<Site>]| queue.next(busy),
        |(), _| {
            let (open, high) = (&open, &high);
            async move {
                high.fetch_max(open.fetch_add(1, SeqCst) + 1, SeqCst);
                tokio::time::sleep(Duration::from_secs(1)).await;
                open.fetch_sub(1, SeqCst);
            }
        },
    )
    .await;
    assert_eq!(high.load(SeqCst), 4);
}

#[tokio::test(start_paused = true)]
async fn lib_b30_a_work_that_never_ends_returns_pending_without_spinning() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let polls = AtomicUsize::new(0);
    let mut queue = Queue {
        pending: vec![(Some(Site::Dmm), ())],
    };
    let mut pump = StillPump { closed: false };
    let counter = &polls;
    let run = run_pull(
        &mut pump,
        |busy: &[Option<Site>]| queue.next(busy),
        move |(), _| NeverEnds { polls: counter },
    );
    let mut run = std::pin::pin!(run);
    let state = poll_fn(|cx| Poll::Ready(run.as_mut().poll(cx))).await;
    assert!(state.is_pending());
    assert_eq!(polls.load(SeqCst), 1);
}
