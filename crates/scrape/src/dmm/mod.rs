pub mod graphql;
use mypikpak_core::library::{cover::cid::query_word, ports::*};
use mypikpak_domain::{error::DomainError, library::ScrapeCandidate};
use serde_json::Value;
pub struct Dmm;
// reuse-ignore: the one DMM GraphQL request behind post and post_once; ScrapeClock is only a clock port
async fn post_with(http: &dyn ScrapeHttp, json: Value, retry: bool) -> Result<Value, DomainError> {
    let r = http
        .send(HttpRequest {
            site: Site::Dmm,
            url: "https://api.video.dmm.co.jp/graphql".into(),
            json: Some(json),
            no_redirect: true,
            retry,
            max_bytes: None,
        })
        .await?;
    if crate::http::status_outcome(r.status) != crate::http::ScrapeStatus::Ok {
        return Err(DomainError::NetworkFailed);
    }
    let data: Value =
        serde_json::from_slice(&r.body).map_err(|_| DomainError::DriveInvalidResponse)?;
    if data["errors"].as_array().is_some_and(|e| !e.is_empty()) {
        return Err(DomainError::DriveInvalidResponse);
    }
    Ok(data)
}
async fn post(http: &dyn ScrapeHttp, json: Value) -> Result<Value, DomainError> {
    post_with(http, json, true).await
}
/// APH-R7: one attempt, for the photo run: it counts the failures itself.
pub(crate) async fn post_once(http: &dyn ScrapeHttp, json: Value) -> Result<Value, DomainError> {
    post_with(http, json, false).await
}
impl ScrapeSource for Dmm {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            let word = query_word(code).ok_or(DomainError::InvalidInput)?;
            let mut ids = graphql::ids(&post(http, graphql::search(&word)).await?)?;
            if ids.is_empty() {
                ids.push(word.clone());
            }
            let mut hits = vec![];
            for id in ids.into_iter().filter(|id| id.ends_with(&word)) {
                let data = post(http, graphql::detail(&id)).await?;
                if let Some(hit) = graphql::parse(&data, code)?
                    && hit.candidate_id == id
                {
                    hits.push(hit);
                }
            }
            Ok(hits)
        })
    }
}
