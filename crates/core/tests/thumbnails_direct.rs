#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! THC-S14: direct-load classification of grid handles requests
//! (plan `thumb-scroll-latency.md` S14, rulings PR-1..PR-9).

mod search_common;

#[path = "support/budget.rs"]
mod budget_support;

use budget_support::budget;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{
    capability::CapabilityService,
    drive::{DriveFuture, ThumbnailContentRemote},
    session::SessionService,
    thumbnails::{DirectChoice, DirectItem, ThumbnailCacheStore, ThumbnailService, ThumbnailSize},
};
use mypikpak_domain::{
    drive::EntryId, error::DomainError, session::AccountScope, settings::SecretText,
};
use search_common::incremental::{Harness, ProgrammableSource};

async fn make_session(account: &str) -> (Arc<CapabilityService>, Arc<SessionService>, String) {
    let h = Harness::new(Arc::new(ProgrammableSource::default()));
    let sid = h.login(account).await;
    (h.capability, h.session, sid)
}

#[derive(Default)]
struct DirectProbe {
    /// entry -> signed URL. The table models the provider contract that only
    /// links valid >= 60 s are answered (the margin itself is provider-tested
    /// in `thl_s14_known_links_skips_empty_and_expiring`).
    links: Mutex<HashMap<String, String>>,
    known_calls: AtomicUsize,
    known_accounts: Mutex<Vec<AccountScope>>,
    known_ids: Mutex<Vec<Vec<String>>>,
    refresh_calls: AtomicUsize,
    refresh_ids: Mutex<HashSet<String>>,
    bytes_calls: AtomicUsize,
    dead: Mutex<Vec<(String, String)>>,
    block_known: AtomicBool,
    release: AtomicBool,
}

impl DirectProbe {
    fn seed_link(&self, entry: &str, valid_secs: u64) -> String {
        let url = format!("https://cdn.invalid/{entry}?sig=x&expire={valid_secs}");
        self.links
            .lock()
            .unwrap()
            .insert(entry.to_owned(), url.clone());
        url
    }
}

impl ThumbnailContentRemote for DirectProbe {
    fn thumbnail_bytes<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.bytes_calls.fetch_add(1, Ordering::SeqCst);
            Ok(format!("png-{}", entry_id.0).into_bytes())
        })
    }

    fn refresh_thumbnail_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_ids: &'a [EntryId],
    ) -> DriveFuture<'a, ()> {
        Box::pin(async move {
            self.refresh_calls.fetch_add(1, Ordering::SeqCst);
            self.refresh_ids
                .lock()
                .unwrap()
                .extend(entry_ids.iter().map(|id| id.0.clone()));
            Ok(())
        })
    }

    fn known_links<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_ids: &'a [EntryId],
        size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, SecretText)>> {
        Box::pin(async move {
            self.known_calls.fetch_add(1, Ordering::SeqCst);
            self.known_accounts.lock().unwrap().push(account.clone());
            self.known_ids
                .lock()
                .unwrap()
                .push(entry_ids.iter().map(|id| id.0.clone()).collect());
            while self.block_known.load(Ordering::SeqCst) && !self.release.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            if size != ThumbnailSize::Grid {
                return Ok(Vec::new());
            }
            let links = self.links.lock().unwrap();
            Ok(entry_ids
                .iter()
                .filter_map(|id| {
                    links
                        .get(&id.0)
                        .map(|url| (id.clone(), SecretText::new(url.clone())))
                })
                .collect())
        })
    }

    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        entry_id: &'a EntryId,
        dead_url: &'a SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async move {
            self.dead
                .lock()
                .unwrap()
                .push((entry_id.0.clone(), dead_url.expose().to_owned()));
            Ok(())
        })
    }
}

type CacheMap = HashMap<(String, String, Option<String>, ThumbnailSize), Vec<u8>>;

#[derive(Default)]
struct MemPersistentStore(Mutex<CacheMap>);

impl ThumbnailCacheStore for MemPersistentStore {
    fn get(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> Option<Vec<u8>> {
        self.0
            .lock()
            .unwrap()
            .get(&(
                account_id.to_owned(),
                entry_id.to_owned(),
                modified_at.map(str::to_owned),
                size,
            ))
            .cloned()
    }
    fn contains(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> bool {
        self.0.lock().unwrap().contains_key(&(
            account_id.to_owned(),
            entry_id.to_owned(),
            modified_at.map(str::to_owned),
            size,
        ))
    }
    fn put(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
        bytes: &[u8],
    ) {
        self.0.lock().unwrap().insert(
            (
                account_id.to_owned(),
                entry_id.to_owned(),
                modified_at.map(str::to_owned),
                size,
            ),
            bytes.to_vec(),
        );
    }
    fn clear_account(&self, account_id: &str) -> Result<u64, DomainError> {
        let mut map = self.0.lock().unwrap();
        let mut freed = 0u64;
        map.retain(|(acct, _, _, _), v| {
            if acct == account_id {
                freed += v.len() as u64;
                false
            } else {
                true
            }
        });
        Ok(freed)
    }
    fn account_bytes(&self, account_id: &str) -> u64 {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|((acct, _, _, _), _)| acct == account_id)
            .map(|(_, v)| v.len() as u64)
            .sum()
    }
}

fn direct_item(id: &str) -> DirectItem {
    DirectItem {
        entry_id: EntryId(id.to_owned()),
        modified_at: None,
        retry: false,
        upgrade: false,
    }
}

fn retry_item(id: &str) -> DirectItem {
    DirectItem {
        entry_id: EntryId(id.to_owned()),
        modified_at: None,
        retry: true,
        upgrade: false,
    }
}

fn upgrade_item(id: &str) -> DirectItem {
    DirectItem {
        entry_id: EntryId(id.to_owned()),
        modified_at: None,
        retry: false,
        upgrade: true,
    }
}

/// THC-S14 order per entry: our memory/disk bytes -> Cached (handle); else a
/// known valid link -> Direct; else Remote (today's path).
#[tokio::test]
async fn thc_s14_classify_prefers_cache_then_link_then_remote() {
    let (cap, session, sid) = make_session("acct-1").await;
    let disk = Arc::new(MemPersistentStore::default());
    disk.0.lock().unwrap().insert(
        (
            "acct-1".to_owned(),
            "disk-hit".to_owned(),
            None,
            ThumbnailSize::Grid,
        ),
        b"png-disk-hit".to_vec(),
    );
    let remote = Arc::new(DirectProbe::default());
    let url = remote.seed_link("link-id", 600);
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), Some(disk));
    let items = vec![
        direct_item("disk-hit"),
        direct_item("link-id"),
        direct_item("plain-id"),
    ];
    let (account, choices) = svc
        .classify_direct_sized(&sid, &items, ThumbnailSize::Grid)
        .await
        .unwrap();
    assert_eq!(account, AccountScope::from("acct-1"));
    assert_eq!(
        choices[0],
        DirectChoice::Cached,
        "disk bytes stay on the handle path"
    );
    assert!(
        matches!(&choices[1], DirectChoice::Direct(direct) if direct.expose() == url),
        "a known link goes direct: {choices:?}"
    );
    assert_eq!(
        choices[2],
        DirectChoice::Remote,
        "an unknown id keeps today's path"
    );
    assert_eq!(remote.refresh_calls.load(Ordering::SeqCst), 0);
    assert_eq!(remote.bytes_calls.load(Ordering::SeqCst), 0);
    assert_eq!(remote.known_calls.load(Ordering::SeqCst), 1);
    // PR-5: the Debug rendering never carries the signed URL.
    let rendered = format!("{choices:?}");
    assert!(
        !rendered.contains("cdn.invalid"),
        "Debug leaked a URL: {rendered}"
    );
    assert!(rendered.contains("<redacted>"), "got {rendered}");
    // The disk hit never costs a link lookup: only the two misses were asked.
    let asked = remote.known_ids.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0], vec!["link-id".to_owned(), "plain-id".to_owned()]);
}

/// THC-S14: a Direct id gets no prepare ticket, no background refresh and no
/// byte fetch; only Remote ids enter the prepare (PR-3b keeps DRV-05 chunked).
#[tokio::test]
async fn thc_s14_direct_ids_get_no_ticket_and_no_refresh() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(DirectProbe::default());
    remote.seed_link("link-id", 600);
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), None);
    let account = AccountScope::from("acct-1");
    let items = vec![direct_item("link-id"), direct_item("plain-id")];
    let (_, choices) = svc
        .classify_direct_sized(&sid, &items, ThumbnailSize::Grid)
        .await
        .unwrap();
    assert!(matches!(&choices[0], DirectChoice::Direct(_)));
    assert!(matches!(&choices[1], DirectChoice::Remote));
    assert!(!svc.has_prepare_ticket_for_test(&account, "link-id", ThumbnailSize::Grid));
    assert_eq!(remote.refresh_calls.load(Ordering::SeqCst), 0);

    // The desktop call shape: the prepare runs only for the Remote items.
    svc.prepare_batch_sized(
        &sid,
        &[(EntryId("plain-id".into()), None)],
        ThumbnailSize::Grid,
    )
    .await
    .unwrap();
    assert!(svc.has_prepare_ticket_for_test(&account, "plain-id", ThumbnailSize::Grid));
    assert!(!svc.has_prepare_ticket_for_test(&account, "link-id", ThumbnailSize::Grid));
    svc.wait_prepares_idle_for_test()
        .await
        .expect("thumbnail prepares must settle");
    let refreshed = remote.refresh_ids.lock().unwrap();
    assert!(refreshed.contains("plain-id"));
    assert!(
        !refreshed.contains("link-id"),
        "a direct id never enters the DRV-05 batch"
    );
    assert_eq!(remote.bytes_calls.load(Ordering::SeqCst), 0);
}

/// THC-S14 (PR-2): an entry whose link is inside the 60 s validity margin is
/// not answered by `known_links`, so it classifies Remote (handle path), never
/// Direct. The margin itself is the provider's rule, tested by
/// `thl_s14_known_links_skips_empty_and_expiring`; here the classification
/// consumes the contract as the desktop does.
#[tokio::test]
async fn thc_s14_link_expiring_within_margin_is_remote() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(DirectProbe::default());
    remote.seed_link("far-id", 3_600);
    // "soon-id" exists at the CDN but is within the margin, so per the
    // contract the provider omits it from the answer.
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), None);
    let items = vec![direct_item("far-id"), direct_item("soon-id")];
    let (_, choices) = svc
        .classify_direct_sized(&sid, &items, ThumbnailSize::Grid)
        .await
        .unwrap();
    assert!(matches!(&choices[0], DirectChoice::Direct(_)));
    assert_eq!(
        choices[1],
        DirectChoice::Remote,
        "a link expiring within the margin is served by the handle path"
    );
    let asked = remote.known_ids.lock().unwrap();
    assert!(asked[0].contains(&"soon-id".to_owned()));
}

/// THC-S14 (PR-1): with the store load parked, `classify_direct_sized` still
/// returns inside the 30 ms budget and every unclassified id is Remote.
#[tokio::test]
async fn thc_s14_classify_budget_degrades_to_remote() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(DirectProbe::default());
    remote.seed_link("link-id", 600);
    remote.block_known.store(true, Ordering::SeqCst);
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), None);
    let items: Vec<DirectItem> = (0..10).map(|i| direct_item(&format!("b-{i}"))).collect();
    let started = tokio::time::Instant::now();
    let (_, choices) = tokio::time::timeout(
        Duration::from_secs(5),
        svc.classify_direct_sized(&sid, &items, ThumbnailSize::Grid),
    )
    .await
    .expect("classify must not await a parked store load")
    .unwrap();
    let elapsed = started.elapsed();
    eprintln!("thc_s14_classify_budget_degrades_to_remote elapsed={elapsed:?}");
    assert!(
        elapsed < budget(Duration::from_millis(200)),
        "classify must respect the 30 ms budget, took {elapsed:?}"
    );
    assert!(
        choices.iter().all(|choice| choice == &DirectChoice::Remote),
        "parked store load => every id Remote: {choices:?}"
    );
    remote.release.store(true, Ordering::SeqCst);
}

/// THC-S14 (PR-3b): >= 8 retry entries within 30 s pause Direct for the
/// account for 5 min; the pause logs one counters-only diag line.
#[tokio::test]
async fn thc_s14_direct_breaker_pauses_direct() {
    let (cap, session, sid) = make_session("acct-1").await;
    let remote = Arc::new(DirectProbe::default());
    remote.seed_link("link-a", 600);
    remote.seed_link("link-b", 600);
    let diag: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink: Arc<dyn Fn(String) + Send + Sync> = {
        let diag = diag.clone();
        Arc::new(move |line| diag.lock().unwrap().push(line))
    };
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), None).with_diag(sink);
    // Below the threshold the direct path still works.
    let (_, choices) = svc
        .classify_direct_sized(&sid, &[direct_item("link-a")], ThumbnailSize::Grid)
        .await
        .unwrap();
    assert!(matches!(&choices[0], DirectChoice::Direct(_)));
    // Seven retries: still under 8.
    let retries: Vec<DirectItem> = (0..7).map(|i| retry_item(&format!("r-{i}"))).collect();
    let (_, choices) = svc
        .classify_direct_sized(&sid, &retries, ThumbnailSize::Grid)
        .await
        .unwrap();
    assert!(choices.iter().all(|c| c == &DirectChoice::Remote));
    let (_, choices) = svc
        .classify_direct_sized(&sid, &[direct_item("link-b")], ThumbnailSize::Grid)
        .await
        .unwrap();
    assert!(
        matches!(&choices[0], DirectChoice::Direct(_)),
        "7 retries must not trip the breaker"
    );
    // The eighth retry lands inside the window: the breaker fires.
    let (_, choices) = svc
        .classify_direct_sized(&sid, &[retry_item("r-8")], ThumbnailSize::Grid)
        .await
        .unwrap();
    assert_eq!(choices, vec![DirectChoice::Remote]);
    // Direct load is now paused for the account: a good link stays Remote.
    let (_, choices) = svc
        .classify_direct_sized(&sid, &[direct_item("link-a")], ThumbnailSize::Grid)
        .await
        .unwrap();
    assert_eq!(
        choices,
        vec![DirectChoice::Remote],
        "the breaker pause must suppress Direct"
    );
    // known_links was never consulted while paused.
    let accounts = remote.known_accounts.lock().unwrap();
    assert_eq!(
        accounts.len(),
        2,
        "only the two pre-pause calls consulted the links"
    );
    let lines = diag.lock().unwrap();
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("thumb direct_paused") && line.contains("failures=8")),
        "missing direct_paused line: {lines:?}"
    );
    for line in lines.iter() {
        assert!(!line.contains("http"), "diag line leaked a URL: {line}");
    }
}

/// THC-S14 (PR-9): the direct link lookup keys by the COMMITTED account
/// scope, not the session id (the S7 bug class, `cd1270cd`).
#[tokio::test]
async fn thc_s14_direct_links_are_account_scoped() {
    let (cap, session, sid) = make_session("acct-scope").await;
    assert_ne!(
        sid, "acct-scope",
        "the test must distinguish sid from scope"
    );
    let remote = Arc::new(DirectProbe::default());
    remote.seed_link("link-id", 600);
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), None);
    let (_, choices) = svc
        .classify_direct_sized(&sid, &[direct_item("link-id")], ThumbnailSize::Grid)
        .await
        .unwrap();
    assert!(matches!(&choices[0], DirectChoice::Direct(_)));
    let accounts = remote.known_accounts.lock().unwrap();
    assert_eq!(
        accounts.as_slice(),
        &[AccountScope::from("acct-scope")],
        "known_links ran under the committed account, never the session id"
    );
}

/// THC-S14: a retry entry never probes local bytes and never goes Direct; it
/// classifies Remote so the handle path (prepare + expiry fallback) re-resolves.
#[tokio::test]
async fn thc_s14_retry_entries_are_always_remote() {
    let (cap, session, sid) = make_session("acct-1").await;
    let disk = Arc::new(MemPersistentStore::default());
    disk.0.lock().unwrap().insert(
        (
            "acct-1".to_owned(),
            "cached".to_owned(),
            None,
            ThumbnailSize::Grid,
        ),
        b"png".to_vec(),
    );
    let remote = Arc::new(DirectProbe::default());
    remote.seed_link("cached", 600);
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), Some(disk));
    let (_, choices) = svc
        .classify_direct_sized(&sid, &[retry_item("cached")], ThumbnailSize::Grid)
        .await
        .unwrap();
    assert_eq!(
        choices,
        vec![DirectChoice::Remote],
        "a retry entry skips the cached/direct stages"
    );
    {
        let asked = remote.known_ids.lock().unwrap();
        assert!(asked.is_empty(), "retries never consult the link store");
    }
    // The service pass-through reaches the port with the host's remembered
    // URL (the desktop wiring asserts the full retry flow).
    svc.report_dead_link(
        &AccountScope::from("acct-1"),
        &EntryId("cached".into()),
        SecretText::new("https://cdn.invalid/cached?sig=x"),
    )
    .await
    .unwrap();
    assert_eq!(
        remote.dead.lock().unwrap().as_slice(),
        &[(
            "cached".to_owned(),
            "https://cdn.invalid/cached?sig=x".to_owned()
        )],
    );
}

/// THC-S16: an upgrade entry is never answered Cached — a locally cached
/// upgrade answers Remote (the UI keeps its live handle) — and upgrade entries
/// never feed the retry breaker.
#[tokio::test]
async fn thc_s16_upgrade_never_cached_and_never_breaker() {
    let (cap, session, sid) = make_session("acct-1").await;
    let disk = Arc::new(MemPersistentStore::default());
    for id in ["disk-hit", "mem-hit"] {
        disk.0.lock().unwrap().insert(
            (
                "acct-1".to_owned(),
                id.to_owned(),
                None,
                ThumbnailSize::Grid,
            ),
            b"png".to_vec(),
        );
    }
    let remote = Arc::new(DirectProbe::default());
    remote.seed_link("link-id", 600);
    let svc = ThumbnailService::new(cap, session, Some(remote.clone()), Some(disk));
    // Put "mem-hit" into the memory LRU through a real fetch.
    svc.fetch_thumbnail(
        &AccountScope::from("acct-1"),
        &EntryId("mem-hit".into()),
        None,
        None,
    )
    .await
    .unwrap();

    let items = vec![
        upgrade_item("mem-hit"),
        upgrade_item("disk-hit"),
        upgrade_item("link-id"),
        upgrade_item("plain-id"),
    ];
    let (_, choices) = svc
        .classify_direct_sized(&sid, &items, ThumbnailSize::Grid)
        .await
        .unwrap();
    assert_eq!(
        choices[0],
        DirectChoice::Remote,
        "a memory-cached upgrade is never Cached"
    );
    assert_eq!(
        choices[1],
        DirectChoice::Remote,
        "a disk-cached upgrade is never Cached"
    );
    assert!(
        matches!(&choices[2], DirectChoice::Direct(_)),
        "an upgrade with a known link may go Direct: {choices:?}"
    );
    assert_eq!(choices[3], DirectChoice::Remote);
    assert_eq!(
        remote.dead.lock().unwrap().len(),
        0,
        "an upgrade never reports a dead link"
    );
    // Never Cached, whatever else happens.
    for _ in 0..3 {
        let (_, choices) = svc
            .classify_direct_sized(&sid, &items, ThumbnailSize::Grid)
            .await
            .unwrap();
        assert!(
            !choices.iter().any(|choice| choice == &DirectChoice::Cached),
            "upgrade entries must never be Cached: {choices:?}"
        );
    }
    // Many upgrades do not trip the breaker: a following direct entry still
    // goes Direct (only retries count).
    let many: Vec<DirectItem> = (0..20).map(|i| upgrade_item(&format!("u-{i}"))).collect();
    let (_, _) = svc
        .classify_direct_sized(&sid, &many, ThumbnailSize::Grid)
        .await
        .unwrap();
    let (_, choices) = svc
        .classify_direct_sized(&sid, &[direct_item("link-id")], ThumbnailSize::Grid)
        .await
        .unwrap();
    assert!(
        matches!(&choices[0], DirectChoice::Direct(_)),
        "upgrade entries never feed the retry breaker"
    );
}
