use super::*;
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
