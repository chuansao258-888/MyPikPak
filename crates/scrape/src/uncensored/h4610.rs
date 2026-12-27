//! H4610, C0930 and H0930 official movie pages (EUC-JP).
use super::shared::{decode_euc_jp, iso_duration_minutes, movie_page, own_site};
use crate::dom::{first_text, selector, text};
use mypikpak_core::library::ports::*;
use mypikpak_core::library::{CodeKind, extract_code};
use mypikpak_domain::{error::DomainError, library::*};
use scraper::{ElementRef, Html};
use serde_json::Value;

own_site!(H4610);

struct Location {
    code: String,
    site: &'static str,
    host: &'static str,
    page: String,
}

pub fn parse(body: &[u8], code: &str) -> Result<ScrapeCandidate, DomainError> {
    let location = locate(code).ok_or(DomainError::InvalidInput)?;
    let html = decode_euc_jp(body);
    parse_page(&html, &location)
}

pub fn parse_html(html: &str, code: &str) -> Result<ScrapeCandidate, DomainError> {
    let location = locate(code).ok_or(DomainError::InvalidInput)?;
    parse_page(html, &location)
}

// reuse-ignore: the page of a work of these sites; NfoMetadata is what it fills.
fn parse_page(html: &str, location: &Location) -> Result<ScrapeCandidate, DomainError> {
    let doc = Html::parse_document(html);
    let movie = movie_json(&doc)?;
    let title = first_text(&doc, ".moviePlay_title h1")?;
    if title.is_empty() {
        return Err(DomainError::DriveInvalidResponse);
    }
    let fanart = format!(
        "https://{}/moviepages/{}/images/movie.jpg",
        location.host, location.page
    );
    Ok(ScrapeCandidate {
        candidate_id: location.page.clone(),
        metadata: NfoMetadata {
            code: location.code.clone(),
            title,
            original_title: string(&movie, "name").to_owned(),
            release_date: string(&movie, "dateCreated").chars().take(10).collect(),
            runtime_min: iso_duration_minutes(string(&movie, "duration")),
            plot: string(&movie, "description").to_owned(),
            studio: location.site.to_owned(),
            actors: actors(&movie),
            tags: play_tags(&doc)?,
            fanart,
            ..Default::default()
        },
        source: ScrapeSourceKind::H4610,
        cover: CoverSource::OfficialSite,
        diff: Default::default(),
    })
}

fn movie_json(doc: &Html) -> Result<Value, DomainError> {
    let scripts = selector("script[type='application/ld+json']")?;
    for script in doc.select(&scripts) {
        let raw = script.text().collect::<String>();
        let clean = raw
            .chars()
            .map(|ch| if ch.is_control() { ' ' } else { ch })
            .collect::<String>();
        let Ok(value) = serde_json::from_str::<Value>(&clean) else {
            continue;
        };
        if value.get("@type").and_then(Value::as_str) == Some("Movie") {
            return Ok(value);
        }
    }
    Err(DomainError::DriveInvalidResponse)
}

fn string<'a>(value: &'a Value, key: &str) -> &'a str {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
}

fn actors(movie: &Value) -> Vec<String> {
    let mut names = vec![];
    let Some(actor) = movie.get("actor") else {
        return names;
    };
    let actors = match actor {
        Value::Array(actors) => actors.iter().collect::<Vec<_>>(),
        actor => vec![actor],
    };
    for actor in actors {
        let name = string(actor, "name");
        if !name.is_empty() {
            names.push(name.to_owned());
        }
    }
    names
}

fn play_tags(doc: &Html) -> Result<Vec<String>, DomainError> {
    let term_selector = selector("dt")?;
    for term in doc.select(&term_selector) {
        if text(term) != "プレイ内容" {
            continue;
        }
        let definition = term
            .next_siblings()
            .filter_map(ElementRef::wrap)
            .find(|node| matches!(node.value().name(), "dd" | "dt"));
        let Some(definition) = definition.filter(|node| node.value().name() == "dd") else {
            return Ok(vec![]);
        };
        return Ok(text(definition)
            .split(|ch: char| ch.is_whitespace() || matches!(ch, '、' | '／'))
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_owned)
            .collect());
    }
    Ok(vec![])
}

fn locate(code: &str) -> Option<Location> {
    let extracted = extract_code(code.trim(), &[])?;
    if extracted.kind != CodeKind::H4610 {
        return None;
    }
    let (site, page) = extracted.value.split_once('-')?;
    let (site, host) = match site {
        "H4610" => ("H4610", "www.h4610.com"),
        "C0930" => ("C0930", "www.c0930.com"),
        "H0930" => ("H0930", "www.h0930.com"),
        _ => return None,
    };
    let page = page.to_ascii_lowercase();
    Some(Location {
        code: extracted.value,
        site,
        host,
        page,
    })
}

async fn lookup(http: &dyn ScrapeHttp, code: &str) -> Result<Vec<ScrapeCandidate>, DomainError> {
    let location = locate(code).ok_or(DomainError::InvalidInput)?;
    let response = movie_page(http, Site::H4610, location.host, &location.page).await?;
    Ok(vec![parse_page(&decode_euc_jp(&response.body), &location)?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn page() -> &'static str {
        r#"<script type="application/ld+json">
{"@type":"Movie","name":"Sample
Movie","actor":{"name":"Sample	Performer"},"description":"Made-up description","duration":"PT00H55M03S","dateCreated":"2024-01-31T12:00:00+09:00"}
</script>
<div class="moviePlay_title"><h1>見本タイトル</h1></div>
<dl><dt>プレイ内容</dt><dd>見本一　見本二、見本三／見本四</dd></dl>"#
    }

    #[test]
    fn sbr_r15_h4610_reads_a_page_with_line_breaks_in_json() {
        let (body, _, _) = encoding_rs::EUC_JP.encode(page());
        let hit = parse(body.as_ref(), "H4610-ORI1234").unwrap();
        assert_eq!(hit.metadata.code, "H4610-ORI1234");
        assert_eq!(hit.metadata.title, "見本タイトル");
        assert_eq!(hit.metadata.original_title, "Sample Movie");
        assert_eq!(hit.metadata.actors, ["Sample Performer"]);
        assert_eq!(hit.metadata.plot, "Made-up description");
        assert_eq!(hit.metadata.runtime_min, Some(55));
        assert_eq!(hit.metadata.release_date, "2024-01-31");
        assert_eq!(hit.metadata.studio, "H4610");
        assert_eq!(hit.metadata.tags, ["見本一", "見本二", "見本三", "見本四"]);
        assert_eq!(
            hit.metadata.fanart,
            "https://www.h4610.com/moviepages/ori1234/images/movie.jpg"
        );
        assert_eq!(hit.source, ScrapeSourceKind::H4610);
        assert_eq!(hit.cover, CoverSource::OfficialSite);
    }

    struct Pages {
        requests: Mutex<Vec<HttpRequest>>,
        body: Vec<u8>,
    }

    impl ScrapeHttp for Pages {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            self.requests.lock().unwrap().push(request);
            let body = self.body.clone();
            Box::pin(async move {
                Ok(HttpResponse {
                    status: 200,
                    body,
                    location: None,
                })
            })
        }
    }

    #[tokio::test]
    async fn sbr_r15_h4610_takes_the_site_from_the_number() {
        let (body, _, _) = encoding_rs::EUC_JP.encode(page());
        let http = Pages {
            requests: Mutex::new(vec![]),
            body: body.into_owned(),
        };
        for (code, host, page, studio) in [
            ("H4610-ORI1234", "www.h4610.com", "ori1234", "H4610"),
            ("C0930-KI220101", "www.c0930.com", "ki220101", "C0930"),
            ("H0930-ORI1000", "www.h0930.com", "ori1000", "H0930"),
        ] {
            let hits = H4610.lookup(&http, code).await.unwrap();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].metadata.code, code);
            assert_eq!(hits[0].metadata.studio, studio);
            assert_eq!(
                hits[0].metadata.fanart,
                format!("https://{host}/moviepages/{page}/images/movie.jpg")
            );
        }
        let urls = http
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|request| request.url.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            urls,
            [
                "https://www.h4610.com/moviepages/ori1234/index.html",
                "https://www.c0930.com/moviepages/ki220101/index.html",
                "https://www.h0930.com/moviepages/ori1000/index.html",
            ]
        );
    }
}
