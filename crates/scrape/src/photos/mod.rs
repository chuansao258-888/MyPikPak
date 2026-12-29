//! APH-R4/R5 / LC-98 R1: public-site actor photo lookup and fetch.
//!
//! Core sees only the `PhotoSources` port; JavDB addresses never enter
//! `NfoMetadata.actor_thumbs` or the NFO writer. DMM name lookups can.

pub mod gate;

use std::sync::Arc;

use mypikpak_core::library::ports::{
    HttpRequest, HttpResponse, LibraryFuture, PhotoActor, PhotoSources, ScrapeHttp, Site,
    WorkPhotos,
};
use mypikpak_core::library::{CodeKind, SCRAPE_ACTOR_PHOTO_SEARCH_MAX_CHARS, photos::name_matches};
use mypikpak_domain::{error::DomainError, limits::ACTOR_PHOTO_MAX_BODY_BYTES};

use crate::dmm::{self, graphql};
use crate::http::photo_status;
use crate::javdb::{actors, door::JavDbDoor};

pub struct ScrapePhotoSources {
    http: Arc<dyn ScrapeHttp>,
    door: Arc<JavDbDoor>,
}

impl ScrapePhotoSources {
    pub fn new(http: Arc<dyn ScrapeHttp>, door: Arc<JavDbDoor>) -> Self {
        Self { http, door }
    }
}

fn search_name(name: &str) -> Result<&str, DomainError> {
    let name = name.trim();
    let word = name
        .find(['（', '('])
        .map_or(name, |cut| &name[..cut])
        .trim();
    if word.is_empty()
        || word.chars().count() > SCRAPE_ACTOR_PHOTO_SEARCH_MAX_CHARS
        || word.chars().any(char::is_control)
    {
        return Err(DomainError::InvalidInput);
    }
    Ok(word)
}

async fn dmm_photo_of(
    http: &dyn ScrapeHttp,
    name: &str,
) -> Result<Option<PhotoActor>, DomainError> {
    let word = search_name(name)?;
    let search = dmm::post_once(http, graphql::search(word)).await?;
    let ids = graphql::ids(&search)?;
    if ids.is_empty() {
        return Ok(None);
    }
    let data = dmm::post_once(http, graphql::performers_of(&ids)).await?;
    let actors = graphql::performers(&data, ids.len())?;
    Ok(actors.into_iter().find(|actor| {
        name_matches(name, &actor.name) && gate::photo_request(&actor.photo) == Some(Site::Dmm)
    }))
}

impl PhotoSources for ScrapePhotoSources {
    fn work_photos<'a>(
        &'a self,
        code: &'a str,
        _kind: Option<CodeKind>,
    ) -> LibraryFuture<'a, WorkPhotos> {
        Box::pin(async move {
            let mut javdb_closed = self.door.is_closed();
            let mut actors = Vec::new();
            let javdb_skipped = !javdb_closed && !self.door.take_photo_work();
            if !javdb_closed && !javdb_skipped {
                match actors::work_actors(self.http.as_ref(), &self.door, code).await {
                    Ok(found) => actors = found,
                    Err(DomainError::ScrapeSourceUnavailable) => javdb_closed = true,
                    Err(error) => return Err(error),
                }
            }
            Ok(WorkPhotos {
                actors,
                javdb_closed,
                javdb_skipped,
            })
        })
    }

    fn dmm_photo_of<'a>(&'a self, name: &'a str) -> LibraryFuture<'a, Option<PhotoActor>> {
        Box::pin(async move { dmm_photo_of(self.http.as_ref(), name).await })
    }

    // reuse-ignore: APH-R5 PhotoSources::fetch implementation; unrelated to the server subtitle link reader
    fn fetch<'a>(&'a self, photo: &'a str) -> LibraryFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let site = gate::photo_request(photo).ok_or(DomainError::InvalidInput)?;
            if site == Site::JavDb && self.door.is_closed() {
                return Err(DomainError::ScrapeSourceUnavailable);
            }
            let response: HttpResponse = match self
                .http
                .send(HttpRequest {
                    site,
                    url: photo.to_owned(),
                    json: None,
                    no_redirect: true,
                    retry: false,
                    max_bytes: Some(ACTOR_PHOTO_MAX_BODY_BYTES),
                })
                .await
            {
                // F-09: the transport's body-cap refusal is an unreadable
                // picture, not a network failure.
                Err(DomainError::DriveInvalidResponse) => {
                    return Err(DomainError::SourceUnreadable);
                }
                Err(error) => return Err(error),
                Ok(response) => response,
            };
            // F-06: the picture hosts answer without a JavDB session and never
            // close the javdb.com door.
            photo_status(response.status)?;
            if response.body.len() > ACTOR_PHOTO_MAX_BODY_BYTES {
                return Err(DomainError::SourceUnreadable);
            }
            gate::validate_image(&response.body)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_core::library::ports::ScrapeClock;
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };

    struct FixedClock;

    impl ScrapeClock for FixedClock {
        fn now_ms(&self) -> u64 {
            1_000
        }
    }

    struct Stub {
        requests: Mutex<Vec<HttpRequest>>,
        replies: Mutex<VecDeque<(u16, Vec<u8>)>>,
    }

    impl Stub {
        fn new(replies: Vec<(u16, Vec<u8>)>) -> Arc<Self> {
            Arc::new(Self {
                requests: Mutex::new(Vec::new()),
                replies: Mutex::new(replies.into()),
            })
        }
    }

    impl ScrapeHttp for Stub {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            self.requests.lock().unwrap().push(request);
            let (status, body) = self
                .replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or((404, Vec::new()));
            Box::pin(async move {
                Ok(HttpResponse {
                    status,
                    body,
                    location: None,
                })
            })
        }
    }

    fn sources(http: Arc<Stub>) -> ScrapePhotoSources {
        sources_for(http)
    }

    fn sources_for(http: Arc<dyn ScrapeHttp>) -> ScrapePhotoSources {
        ScrapePhotoSources::new(http, Arc::new(JavDbDoor::new(Arc::new(FixedClock))))
    }

    struct ManualPhotoClock(std::sync::atomic::AtomicU64);
    impl ScrapeClock for ManualPhotoClock {
        fn now_ms(&self) -> u64 {
            self.0.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[tokio::test]
    async fn lc89_r2_two_works_an_hour() {
        let clock = Arc::new(ManualPhotoClock(std::sync::atomic::AtomicU64::new(1000)));
        let door = Arc::new(JavDbDoor::new(clock.clone()));
        let http = Stub::new(vec![(200, vec![]), (200, vec![]), (200, vec![])]);
        let source = ScrapePhotoSources::new(http.clone(), door);
        assert!(
            !source
                .work_photos("TEST-001", None)
                .await
                .unwrap()
                .javdb_skipped
        );
        assert!(
            !source
                .work_photos("TEST-002", None)
                .await
                .unwrap()
                .javdb_skipped
        );
        assert!(
            source
                .work_photos("TEST-003", None)
                .await
                .unwrap()
                .javdb_skipped
        );
        assert_eq!(http.requests.lock().unwrap().len(), 2);
        clock.0.store(
            1000 + crate::javdb::door::JAVDB_DOOR_MS,
            std::sync::atomic::Ordering::SeqCst,
        );
        assert!(
            !source
                .work_photos("TEST-004", None)
                .await
                .unwrap()
                .javdb_skipped
        );
        assert_eq!(http.requests.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn lc89_r2_none_while_a_look_up_is_open() {
        let door = Arc::new(JavDbDoor::new(Arc::new(FixedClock)));
        let guard = door.begin_lookup();
        let http = Stub::new(vec![]);
        let source = ScrapePhotoSources::new(http.clone(), door);
        assert!(
            source
                .work_photos("TEST-001", None)
                .await
                .unwrap()
                .javdb_skipped
        );
        assert!(http.requests.lock().unwrap().is_empty());
        drop(guard);
    }

    #[tokio::test]
    async fn aph_r5_fetch_refuses_unlisted_hosts_without_a_request() {
        let http = Stub::new(Vec::new());
        let error = sources(http.clone())
            .fetch("https://evil.example/avatars/a5/A5yq.jpg")
            .await
            .unwrap_err();
        assert_eq!(error, DomainError::InvalidInput);
        assert!(http.requests.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn aph_r5_fetch_sets_no_redirect_retry_and_body_cap() {
        let http = Stub::new(vec![(302, Vec::new())]);
        let error = sources(http.clone())
            .fetch("https://c0.jdbstatic.com/avatars/a5/A5yq.jpg")
            .await
            .unwrap_err();
        assert_eq!(error, DomainError::ScrapeSourceUnavailable);
        {
            let requests = http.requests.lock().unwrap();
            assert_eq!(requests.len(), 1);
            let request = &requests[0];
            assert_eq!(request.site, Site::JavDb);
            assert!(request.no_redirect);
            assert!(!request.retry);
            assert_eq!(request.max_bytes, Some(ACTOR_PHOTO_MAX_BODY_BYTES));
        }

        let oversized = vec![0_u8; ACTOR_PHOTO_MAX_BODY_BYTES + 1];
        let http = Stub::new(vec![(200, oversized)]);
        let error = sources(http)
            .fetch("https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/aoi.jpg")
            .await
            .unwrap_err();
        assert_eq!(error, DomainError::SourceUnreadable);
    }

    struct FailHttp(DomainError);

    impl ScrapeHttp for FailHttp {
        fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            let error = self.0;
            Box::pin(async move { Err(error) })
        }
    }

    const JAVDB_SEARCH_HTML: &str = r#"<div class="movie-list"><a class="box" href="/v/TeSt1"><span class="video-title"><strong>TEST-001</strong></span></a></div>"#;
    const JAVDB_DETAIL_HTML: &str = r#"<h2 class="title"><strong>TEST-001</strong></h2>
<div class="current-title">Neutral Title</div>
<div class="origin-title">Neutral Original</div>
<img class="video-cover" src="https://c0.jdbstatic.com/covers/te/TEST001.jpg">
<a class="actor-female" href="/actors/Ts01">Test Actor</a>"#;

    fn dmm_search_body(id: &str) -> Vec<u8> {
        format!(r#"{{"data":{{"legacySearchPPV":{{"result":{{"contents":[{{"id":"{id}"}}]}}}}}}}}"#)
            .into_bytes()
    }

    fn dmm_performers_body(works: &[(&str, &[(&str, &str)])]) -> Vec<u8> {
        let mut answers = serde_json::Map::new();
        for (i, (id, actors)) in works.iter().enumerate() {
            let actresses: Vec<_> = actors
                .iter()
                .map(|(name, photo)| serde_json::json!({"name": name, "imageUrl": photo}))
                .collect();
            answers.insert(
                format!("a{i}"),
                serde_json::json!({"id": id, "actresses": actresses}),
            );
        }
        serde_json::json!({"data": answers})
            .to_string()
            .into_bytes()
    }

    fn dmm_empty_search_body() -> Vec<u8> {
        br#"{"data":{"legacySearchPPV":{"result":{"contents":[]}}}}"#.to_vec()
    }

    #[tokio::test]
    async fn lc98_dmm_finds_a_photo_by_the_name() {
        let http = Stub::new(vec![
            (
                200,
                br#"{"data":{"legacySearchPPV":{"result":{"contents":[{"id":"work00001"},{"id":"work00002"}]}}}}"#
                    .to_vec(),
            ),
            (
                200,
                dmm_performers_body(&[
                    (
                        "work00001",
                        &[
                            ("葵つかさ", "https://evil.example/avatar.jpg"),
                            (
                                "Other Actor",
                                "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/other.jpg",
                            ),
                        ],
                    ),
                    (
                        "work00002",
                        &[(
                            "葵つかさ",
                            "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/aoi.jpg",
                        )],
                    ),
                ]),
            ),
        ]);
        let found = sources(http.clone())
            .dmm_photo_of("葵つかさ")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.name, "葵つかさ");
        assert_eq!(
            found.photo,
            "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/aoi.jpg"
        );
        let requests = http.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|r| r.site == Site::Dmm && !r.retry));
        assert_eq!(
            requests[0].json.as_ref().unwrap()["variables"]["queryWord"],
            "葵つかさ"
        );
        let cast = requests[1].json.as_ref().unwrap();
        assert!(
            cast["query"]
                .as_str()
                .unwrap()
                .contains("a0: ppvContent(id: $i0) { id actresses { name imageUrl } }"),
            "{cast}"
        );
        assert_eq!(cast["variables"]["i0"], "work00001");
        assert_eq!(cast["variables"]["i1"], "work00002");
    }

    #[tokio::test]
    async fn lc98_a_work_that_only_mentions_the_name_gives_no_photo() {
        let http = Stub::new(vec![
            (200, dmm_search_body("work00001")),
            (
                200,
                dmm_performers_body(&[(
                    "work00001",
                    &[(
                        "Other Actor",
                        "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/other.jpg",
                    )],
                )]),
            ),
        ]);
        assert_eq!(
            sources(http.clone())
                .dmm_photo_of("Only Mentioned")
                .await
                .unwrap(),
            None
        );
        assert_eq!(http.requests.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn lc98_name_with_brackets_is_searched_without_them() {
        for (name, expected) in [("葵つかさ（葵）", "葵つかさ"), (" Actor (Alias) ", "Actor")]
        {
            let http = Stub::new(vec![(200, dmm_empty_search_body())]);
            assert_eq!(
                sources(http.clone()).dmm_photo_of(name).await.unwrap(),
                None
            );
            let requests = http.requests.lock().unwrap();
            assert_eq!(requests.len(), 1);
            assert_eq!(
                requests[0].json.as_ref().unwrap()["variables"]["queryWord"],
                expected
            );
        }
        let longest = "あ".repeat(SCRAPE_ACTOR_PHOTO_SEARCH_MAX_CHARS);
        let http = Stub::new(vec![(200, dmm_empty_search_body())]);
        assert_eq!(sources(http).dmm_photo_of(&longest).await.unwrap(), None);
        for invalid in [
            String::new(),
            "   ".into(),
            "（葵）".into(),
            "bad\nname".into(),
            "a".repeat(SCRAPE_ACTOR_PHOTO_SEARCH_MAX_CHARS + 1),
        ] {
            let http = Stub::new(Vec::new());
            assert_eq!(
                sources(http.clone())
                    .dmm_photo_of(&invalid)
                    .await
                    .unwrap_err(),
                DomainError::InvalidInput,
                "{invalid:?}"
            );
            assert!(http.requests.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn aph_r4_fetch_classifies_picture_host_answers() {
        let cases = [
            (301, DomainError::ScrapeSourceUnavailable),
            (302, DomainError::ScrapeSourceUnavailable),
            (403, DomainError::ScrapeSourceUnavailable),
            (429, DomainError::ScrapeSourceUnavailable),
            (404, DomainError::SourceUnreadable),
            (500, DomainError::NetworkFailed),
            (503, DomainError::NetworkFailed),
        ];
        for (status, expected) in cases {
            let http = Stub::new(vec![(status, Vec::new())]);
            let error = sources(http)
                .fetch("https://c0.jdbstatic.com/avatars/a5/A5yq.jpg")
                .await
                .unwrap_err();
            assert_eq!(error, expected, "status {status}");
        }
    }

    #[tokio::test]
    async fn aph_r6_a_picture_host_answer_never_closes_the_door() {
        for status in [200, 301, 302, 403, 404, 429, 503] {
            let door = Arc::new(JavDbDoor::new(Arc::new(FixedClock)));
            let http = Stub::new(vec![(status, Vec::new())]);
            let _ = ScrapePhotoSources::new(http.clone(), door.clone())
                .fetch("https://c0.jdbstatic.com/avatars/a5/A5yq.jpg")
                .await;
            assert_eq!(http.requests.lock().unwrap().len(), 1);
            assert!(!door.is_closed(), "status {status}");
        }
    }

    #[tokio::test]
    async fn aph_r5_fetch_body_cap_is_unreadable_not_a_network_failure() {
        let http = Arc::new(FailHttp(DomainError::DriveInvalidResponse));
        let error = sources_for(http)
            .fetch("https://c0.jdbstatic.com/avatars/a5/A5yq.jpg")
            .await
            .unwrap_err();
        assert_eq!(error, DomainError::SourceUnreadable);
    }

    #[tokio::test]
    async fn aph_r4_photo_page_gets_are_sent_once_without_retries() {
        let http = Stub::new(vec![
            (200, JAVDB_SEARCH_HTML.as_bytes().to_vec()),
            (200, JAVDB_DETAIL_HTML.as_bytes().to_vec()),
        ]);
        let found = sources(http.clone())
            .work_photos("TEST-001", Some(CodeKind::Censored))
            .await
            .unwrap();
        assert_eq!(found.actors.len(), 1);
        assert_eq!(found.actors[0].name, "Test Actor");
        let requests = http.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|r| r.site == Site::JavDb));
        assert!(
            requests.iter().all(|r| !r.retry),
            "photo-run page GETs must be single attempts"
        );
    }

    #[tokio::test]
    async fn aph_r6_closed_door_asks_nothing_and_dmm_serves_the_rest() {
        let door = Arc::new(JavDbDoor::new(Arc::new(FixedClock)));
        door.close();
        let id = "1test00001";
        let http = Stub::new(vec![
            (200, dmm_search_body(id)),
            (
                200,
                dmm_performers_body(&[(
                    id,
                    &[(
                        "Test Actor",
                        "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/test_actor.jpg",
                    )],
                )]),
            ),
        ]);
        let photos = ScrapePhotoSources::new(http.clone(), door);
        let lookup = photos
            .work_photos("TEST-001", Some(CodeKind::Censored))
            .await
            .unwrap();
        assert!(lookup.javdb_closed);
        assert!(lookup.actors.is_empty());
        assert!(
            http.requests.lock().unwrap().is_empty(),
            "a closed door must not send any JavDB request"
        );
        let actor = photos.dmm_photo_of("Test Actor").await.unwrap().unwrap();
        assert_eq!(actor.name, "Test Actor");
        let requests = http.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|r| r.site == Site::Dmm));
        assert!(
            requests.iter().all(|r| !r.retry),
            "the photo run asks DMM once too, the run itself counts the failures"
        );
    }
}
