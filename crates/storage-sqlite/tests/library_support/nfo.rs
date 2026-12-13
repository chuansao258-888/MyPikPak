use super::*;
use mypikpak_core::{
    library::nfo_read::MediaNfoReader,
    playback::{MediaBytes, MediaContent, PinFuture, TextBytes},
};
use mypikpak_domain::playback::{EntryId, StreamGrant};

#[derive(Default)]
struct Reader {
    calls: AtomicUsize,
    active: AtomicUsize,
    peak: AtomicUsize,
    invalid: AtomicBool,
}
impl MediaContent for Reader {
    fn image<'a>(
        &'a self,
        _: &'a str,
        _: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        panic!("image")
    }
    fn thumbnail<'a>(
        &'a self,
        _: &'a str,
        _: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        panic!("thumbnail")
    }
    fn text_with_grant<'a>(
        &'a self,
        account: &'a str,
        _: &'a EntryId,
        grant: Option<&'a StreamGrant>,
    ) -> PinFuture<'a, Result<TextBytes, DomainError>> {
        assert_eq!(account, "a");
        assert!(grant.is_none());
        Box::pin(async move {
            self.calls.fetch_add(1, SeqCst);
            self.peak
                .fetch_max(self.active.fetch_add(1, SeqCst) + 1, SeqCst);
            tokio::task::yield_now().await;
            self.active.fetch_sub(1, SeqCst);
            let text = if self.invalid.load(SeqCst) {
                "<!DOCTYPE movie><movie/>"
            } else {
                "<movie><title>imported</title><genre>Tag</genre></movie>"
            };
            Ok(TextBytes {
                bytes: text.as_bytes().to_vec(),
                truncated: false,
            })
        })
    }
}
const ADD_NFO_SQL: &str = "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,modified_at) VALUES('a',1,'n','w','a.nfo','a.nfo','file','other',100,1)";
const CHANGE_SQL: &str = "UPDATE search_index_entries SET modified_at=2 WHERE entry_id='n'";
async fn setup() -> (Harness, Arc<Reader>) {
    let h = Harness::new().await;
    h.sql(ADD_NFO_SQL);
    (h, Arc::new(Reader::default()))
}
async fn import(h: &Harness, r: &Arc<Reader>) -> usize {
    bounded(h.service.nfo_import(&h.sid, &MediaNfoReader(r.clone())))
        .await
        .unwrap()
}
fn state(h: &Harness) -> String {
    rusqlite::Connection::open(h.path())
        .unwrap()
        .query_row(
            "SELECT state FROM library_works WHERE folder_id='w'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}
#[tokio::test]
async fn lib_b10_import_only_changed_nfo() {
    let (h, r) = setup().await;
    assert_eq!(import(&h, &r).await, 1);
    assert_eq!(import(&h, &r).await, 0);
    h.sql(CHANGE_SQL);
    assert_eq!(import(&h, &r).await, 1);
    assert_eq!(r.calls.load(SeqCst), 2);
}
#[tokio::test]
async fn lib_b10_invalid_nfo_keeps_metadata() {
    let (h, r) = setup().await;
    import(&h, &r).await;
    r.invalid.store(true, SeqCst);
    h.sql(CHANGE_SQL);
    import(&h, &r).await;
    assert_eq!(state(&h), "nfo_invalid");
    assert_eq!(h.metadata().title, "imported");
    assert_eq!(h.metadata().tags, ["Tag"]);
    assert_eq!(import(&h, &r).await, 0);
}
#[tokio::test]
async fn lib_b10_queue_stops_when_idle() {
    let (h, r) = setup().await;
    h.sql("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,modified_at) VALUES('a',1,'n2','z','movie.nfo','movie.nfo','file','other',100,1)");
    assert_eq!(import(&h, &r).await, 2);
    assert_eq!(r.peak.load(SeqCst), 2);
    assert_eq!(r.active.load(SeqCst), 0);
    assert!(h.store.pending_nfos("a").unwrap().is_empty());
}
#[tokio::test]
async fn lib_b10_reads_text_without_play_queue() {
    let (h, r) = setup().await;
    import(&h, &r).await;
    assert_eq!(state(&h), "nfo");
    assert_eq!(r.calls.load(SeqCst), 1);
}
#[tokio::test]
async fn lib_b10_oversize_is_invalid() {
    let (h, r) = setup().await;
    h.sql("UPDATE search_index_entries SET size_bytes=2097153 WHERE entry_id='n'");
    import(&h, &r).await;
    assert_eq!(state(&h), "nfo_invalid");
    assert_eq!(r.calls.load(SeqCst), 0);
}
