use super::*;
use crate::dmm::graphql;
use std::sync::Mutex;

#[derive(Default)]
struct Trace(Mutex<Vec<String>>);
impl ScrapeObserver for Trace {
    fn first_detail(&self, hit: &ScrapeCandidate) {
        assert_eq!(hit.metadata.title, "First");
        assert_eq!(hit.metadata.code, "ABC-123");
        assert_eq!(hit.metadata.actors, ["Performer"]);
        assert_eq!(hit.metadata.release_date, "2026-01-02");
        self.0.lock().unwrap().push("detail".into());
    }
}
impl ScrapeHttp for Trace {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        Box::pin(async move {
            let input = request.json.unwrap();
            let id = input["variables"]["id"].as_str().unwrap_or("search");
            self.0.lock().unwrap().push(format!("start {id}"));
            let body = if id == "search" {
                serde_json::json!({"data":{"legacySearchPPV":{"result":{"contents":[{
                    "id":"abc00123"
                },{"id":"1abc00123"}]}}}})
            } else {
                serde_json::json!({"data":{"ppvContent":{
                    "id":id, "title":"First", "actresses":[{"name":"Performer"}],
                    "makerReleasedAt":"2026-01-02"
                }}})
            };
            self.0.lock().unwrap().push(format!("end {id}"));
            Ok(HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
                location: None,
            })
        })
    }
}

#[tokio::test]
async fn first_usable_dmm_detail_precedes_the_next_request() {
    let trace = Trace::default();
    assert_eq!(
        Dmm.find(&trace, "ABC-123", Some(&trace))
            .await
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        *trace.0.lock().unwrap(),
        [
            "start search",
            "end search",
            "start abc00123",
            "end abc00123",
            "detail",
            "start 1abc00123",
            "end 1abc00123",
        ]
    );
}

/// A shop with fixed search results and `(id, makerContentId)` contents.
#[derive(Default)]
struct Shop {
    search: Vec<&'static str>,
    contents: Vec<(&'static str, &'static str)>,
    sent: Mutex<Vec<serde_json::Value>>,
}
impl Shop {
    fn content(&self, id: &serde_json::Value) -> serde_json::Value {
        self.contents
            .iter()
            .find(|(known, _)| id == known)
            .map_or(serde_json::Value::Null, |(id, number)| {
                serde_json::json!({"id":id, "makerContentId":number, "title":"Plain title"})
            })
    }
    /// What each request asked for: `search`, `known` or the id of a detail.
    fn asked(&self) -> Vec<String> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .map(|input| {
                let variables = &input["variables"];
                match variables["id"].as_str() {
                    Some(id) => id.into(),
                    None if variables["queryWord"].is_string() => "search".into(),
                    None => "known".into(),
                }
            })
            .collect()
    }
}
impl ScrapeHttp for Shop {
    fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        Box::pin(async move {
            let input = request.json.unwrap();
            let variables = input["variables"].as_object().unwrap().clone();
            self.sent.lock().unwrap().push(input);
            let data = if variables.contains_key("queryWord") {
                let found: Vec<_> = self
                    .search
                    .iter()
                    .map(|id| serde_json::json!({"id":id}))
                    .collect();
                serde_json::json!({"legacySearchPPV":{"result":{"contents":found}}})
            } else if let Some(id) = variables.get("id") {
                serde_json::json!({"ppvContent":self.content(id)})
            } else {
                variables
                    .iter()
                    .map(|(name, id)| (name.replacen('i', "a", 1), self.content(id)))
                    .collect::<serde_json::Map<_, _>>()
                    .into()
            };
            Ok(HttpResponse {
                status: 200,
                body: serde_json::json!({"data":data}).to_string().into_bytes(),
                location: None,
            })
        })
    }
}

#[tokio::test]
async fn scr_r3_prefixed_id_is_found_when_the_search_names_none() {
    for search in [vec![], vec!["ekdv00999"]] {
        let shop = Shop {
            search,
            contents: vec![("49ekdv00321", "EKDV-321")],
            ..Default::default()
        };
        let hits = Dmm.find(&shop, "EKDV-321", None).await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].candidate_id, "49ekdv00321");
        assert_eq!(hits[0].metadata.code, "EKDV-321");
        assert_eq!(shop.asked(), ["search", "known", "49ekdv00321"]);
        let query = shop.sent.lock().unwrap()[1]["query"].to_string();
        assert!(!query.contains("ekdv"), "ids go in as variables");
    }
}

#[tokio::test]
async fn scr_r3_bare_id_is_found_the_same_way() {
    let shop = Shop {
        contents: vec![("ekdv00700", "ekdv-700")],
        ..Default::default()
    };
    let hits = Dmm.find(&shop, "EKDV-700", None).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].candidate_id, "ekdv00700");
    assert_eq!(shop.asked(), ["search", "known", "ekdv00700"]);
}

#[tokio::test]
async fn scr_r3_another_number_or_nothing_costs_two_requests() {
    for contents in [
        vec![],
        vec![("49ekdv00321", "OTHER-321"), ("ekdv00321", "")],
    ] {
        let shop = Shop {
            contents,
            ..Default::default()
        };
        assert!(Dmm.find(&shop, "EKDV-321", None).await.unwrap().is_empty());
        assert_eq!(shop.asked(), ["search", "known"]);
    }
}

#[tokio::test]
async fn scr_r3_at_most_two_known_ids_get_a_detail_request() {
    let shop = Shop {
        contents: vec![
            ("ekdv00321", "EKDV-321"),
            ("1ekdv00321", "EKDV-321"),
            ("49ekdv00321", "EKDV-321"),
        ],
        ..Default::default()
    };
    assert_eq!(Dmm.find(&shop, "EKDV-321", None).await.unwrap().len(), 2);
    assert_eq!(shop.asked(), ["search", "known", "ekdv00321", "1ekdv00321"]);
}

#[tokio::test]
async fn scr_r3_a_search_hit_asks_no_further_ids() {
    let shop = Shop {
        search: vec!["ekdv00321"],
        contents: vec![("ekdv00321", "EKDV-321")],
        ..Default::default()
    };
    assert_eq!(Dmm.find(&shop, "EKDV-321", None).await.unwrap().len(), 1);
    assert_eq!(shop.asked(), ["search", "ekdv00321"]);
}

#[tokio::test]
async fn scr_r3_a_search_hit_of_a_longer_label_does_not_hide_the_known_id() {
    let shop = Shop {
        search: vec!["ekdv00321"],
        contents: vec![("ekdv00321", "EKDV-321"), ("1dv00321", "DV-321")],
        ..Default::default()
    };
    let hits = Dmm.find(&shop, "DV-321", None).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].candidate_id, "1dv00321");
    assert_eq!(shop.asked(), ["search", "ekdv00321", "known", "1dv00321"]);
}

#[test]
fn scr_r3_malformed_known_answer_is_an_error() {
    for data in [
        serde_json::json!({}),
        serde_json::json!({"data":null}),
        serde_json::json!({"data":{}}),
        serde_json::json!({"data":{"a0":"ekdv00321"}}),
        serde_json::json!({"data":{"a0":{"makerContentId":"EKDV-321"}}}),
        serde_json::json!({"data":{"a0":{"id":"a b","makerContentId":"EKDV-321"}}}),
        serde_json::json!({"data":{"a0":{"id":"ekdv00321","makerContentId":321}}}),
    ] {
        assert_eq!(
            graphql::known_hits(&data, "EKDV-321", 1),
            Err(DomainError::DriveInvalidResponse),
            "{data}"
        );
    }
}
