//! FC2 official article pages (UTF-8).
use super::shared::{clock_minutes, own_site};
use crate::dom::{first_text, selector, text};
use crate::http::allowed;
use mypikpak_core::library::ports::*;
use mypikpak_core::library::{CodeKind, extract_code, tag_names};
use mypikpak_domain::{error::DomainError, library::*};
use scraper::{ElementRef, Html, node::Node};
use serde_json::Value;

pub const HOST: &str = "adult.contents.fc2.com";

own_site!(Fc2);

pub fn parse(body: &[u8], code: &str) -> Result<Option<ScrapeCandidate>, DomainError> {
    let number = number(code).ok_or(DomainError::InvalidInput)?;
    let html = std::str::from_utf8(body).map_err(|_| DomainError::DriveInvalidResponse)?;
    let canonical = format!("FC2-PPV-{number}");
    parse_html(html, &canonical)
}

// reuse-ignore: reads the page of this site; encode writes a nfo file.
pub fn parse_html(html: &str, code: &str) -> Result<Option<ScrapeCandidate>, DomainError> {
    let number = number(code).ok_or(DomainError::InvalidInput)?;
    let doc = Html::parse_document(html);
    let header_selector = selector(".items_article_headerInfo")?;
    let Some(header) = doc.select(&header_selector).next() else {
        return Ok(None);
    };
    let Some(product) = product(&doc, &number)? else {
        return Ok(None);
    };
    let heading_selector = selector("h3")?;
    let title = header
        .select(&heading_selector)
        .next()
        .map(header_title)
        .unwrap_or_default();
    let runtime_min = clock_minutes(&first_text(
        &doc,
        ".items_article_MainitemThumb .items_article_info",
    )?);
    let tag_selector = selector(".items_article_TagArea a.tagTag")?;
    let tags = doc
        .select(&tag_selector)
        .map(text)
        .filter(|tag| tag_names::is_known_tag(tag))
        .collect();
    let fanart = doc
        .select(&selector("meta[property='og:image']")?)
        .filter_map(|meta| meta.attr("content"))
        .find(|url| url.ends_with(".jpg") && allowed(Site::Fc2, url))
        .unwrap_or_default()
        .to_owned();
    let cover = if fanart.is_empty() {
        CoverSource::NoOfficialCover
    } else {
        CoverSource::OfficialSite
    };
    Ok(Some(ScrapeCandidate {
        candidate_id: number.clone(),
        metadata: NfoMetadata {
            code: format!("FC2-PPV-{number}"),
            title,
            release_date: release_date(&doc)?,
            runtime_min,
            rating: rating(&product),
            studio: seller(&product, header)?,
            tags,
            fanart,
            ..Default::default()
        },
        source: ScrapeSourceKind::Fc2,
        cover,
        diff: Default::default(),
    }))
}

fn number(code: &str) -> Option<String> {
    let extracted = extract_code(code.trim(), &[])?;
    if extracted.kind != CodeKind::Fc2 {
        return None;
    }
    let number = extracted.value.strip_prefix("FC2-PPV-")?;
    ((6..=8).contains(&number.len()) && number.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| number.to_owned())
}

fn header_title(heading: ElementRef<'_>) -> String {
    let mut title = String::new();
    for node in heading.descendants() {
        let Some(text) = node.value().as_text() else {
            continue;
        };
        let mut parent = node.parent();
        let mut keep = true;
        while let Some(ancestor) = parent {
            if ancestor.id() == heading.id() {
                break;
            }
            if let Node::Element(element) = ancestor.value() {
                if element
                    .classes()
                    .any(|class| class == "items_article_saleTag")
                {
                    keep = false;
                    break;
                }
                if element.name() == "span" {
                    if element.attr("style").is_some() {
                        keep = false;
                        break;
                    }
                } else {
                    keep = false;
                    break;
                }
            }
            parent = ancestor.parent();
        }
        if keep {
            title.push_str(text);
        }
    }
    let mut clean = String::new();
    let mut separator = false;
    for ch in title.chars() {
        if ch.is_whitespace() {
            separator = !clean.is_empty();
        } else {
            if separator {
                clean.push(' ');
                separator = false;
            }
            clean.push(ch);
        }
    }
    clean
}

fn product(doc: &Html, number: &str) -> Result<Option<Value>, DomainError> {
    let scripts = selector("script[type='application/ld+json']")?;
    for script in doc.select(&scripts) {
        let raw = script.text().collect::<String>();
        let Ok(value) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if value.get("@type").and_then(Value::as_str) != Some("Product") {
            continue;
        }
        let product_id = match value.get("productID") {
            Some(Value::String(id)) => Some(id.as_str()),
            Some(Value::Number(id)) => return Ok((id.to_string() == number).then_some(value)),
            _ => None,
        };
        let matches = product_id.is_some_and(|id| id == number);
        return Ok(matches.then_some(value));
    }
    Ok(None)
}

fn offer(product: &Value) -> Option<&Value> {
    match product.get("offers")? {
        Value::Array(offers) => offers.first(),
        offer => Some(offer),
    }
}

/// The site often leaves the name in its product data empty; the heading links the seller too.
fn seller(product: &Value, header: ElementRef<'_>) -> Result<String, DomainError> {
    let named = offer(product)
        .and_then(|offer| offer.pointer("/seller/name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty());
    if let Some(name) = named {
        return Ok(name.to_owned());
    }
    let link = selector("a[href*='/users/']")?;
    Ok(header
        .select(&link)
        .map(text)
        .find(|name| !name.is_empty())
        .unwrap_or_default())
}

fn rating(product: &Value) -> Option<f64> {
    let value = product.pointer("/aggregateRating/ratingValue")?;
    let rating = value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse::<f64>().ok())?;
    rating.is_finite().then_some(rating)
}

fn release_date(doc: &Html) -> Result<String, DomainError> {
    let paragraphs = selector(".items_article_softDevice p")?;
    for paragraph in doc.select(&paragraphs) {
        let value = text(paragraph);
        let Some((_, after)) = value.split_once("販売日") else {
            continue;
        };
        let after =
            after.trim_start_matches(|ch: char| ch.is_whitespace() || matches!(ch, ':' | '：'));
        let date = after.split_whitespace().next().unwrap_or_default();
        if !date.is_empty() {
            return Ok(date.replace('/', "-"));
        }
    }
    Ok(String::new())
}

async fn lookup(http: &dyn ScrapeHttp, code: &str) -> Result<Vec<ScrapeCandidate>, DomainError> {
    let number = number(code).ok_or(DomainError::InvalidInput)?;
    let url = format!("https://{HOST}/article/{number}/");
    let response = crate::http::get_checked(http, Site::Fc2, url, true).await?;
    let canonical = format!("FC2-PPV-{number}");
    Ok(parse(&response.body, &canonical)?.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(number: &str) -> String {
        format!(
            r#"<html><head>
            <meta property="og:image" content="https://storage17.contents.fc2.com/cover/sample.jpg">
            </head><body>
            <div class="items_article_headerInfo">
                <h3>Sample <span class="items_article_saleTag">Sale decoy</span>
                    <span>Title</span><span style="zoom:0.01">Visual decoy</span>
                    <span style="color:red">Styled decoy</span> Tail</h3>
            </div>
            <div class="items_article_softDevice"><p>販売日：2024/01/31</p></div>
            <div class="items_article_MainitemThumb">
                <span class="items_article_info">00:55:03</span>
            </div>
            <div class="items_article_TagArea">
                <a class="tagTag">単体作品</a>
                <a class="tagTag">巨乳</a>
                <a class="tagTag">ハイビジョン</a>
                <a class="tagTag">seller-made-junk</a>
            </div>
            <script type="application/ld+json">{{
                "@type":"Product",
                "productID":"{number}",
                "offers":{{"seller":{{"name":"Sample Seller"}}}},
                "aggregateRating":{{"ratingValue":"4.25"}}
            }}</script>
            </body></html>"#
        )
    }

    #[test]
    fn sbr_r15_fc2_reads_every_field() {
        let hit = parse(page("1234567").as_bytes(), "FC2-PPV-1234567")
            .unwrap()
            .unwrap();
        assert_eq!(hit.metadata.code, "FC2-PPV-1234567");
        assert_eq!(hit.metadata.title, "Sample Title Tail");
        assert_eq!(hit.metadata.release_date, "2024-01-31");
        assert_eq!(hit.metadata.runtime_min, Some(55));
        assert_eq!(hit.metadata.rating, Some(4.25));
        assert_eq!(hit.metadata.studio, "Sample Seller");
        assert!(hit.metadata.actors.is_empty());
        assert_eq!(hit.metadata.tags, ["単体作品", "巨乳"]);
        assert_eq!(
            hit.metadata.fanart,
            "https://storage17.contents.fc2.com/cover/sample.jpg"
        );
        assert_eq!(hit.source, ScrapeSourceKind::Fc2);
        assert_eq!(hit.cover, CoverSource::OfficialSite);
    }

    #[test]
    fn sbr_r15_fc2_leaves_the_decoy_out() {
        let hit = parse(page("1234567").as_bytes(), "FC2-PPV-1234567")
            .unwrap()
            .unwrap();
        assert_eq!(hit.metadata.title, "Sample Title Tail");
        for decoy in ["Sale decoy", "Visual decoy", "Styled decoy"] {
            assert!(!hit.metadata.title.contains(decoy), "{decoy}");
        }
    }

    #[test]
    fn sbr_r15_fc2_a_page_of_another_number_is_no_hit() {
        let hit = parse(page("7654321").as_bytes(), "FC2-PPV-1234567").unwrap();
        assert!(hit.is_none());
        assert!(
            parse(b"<main>No header</main>", "FC2-PPV-1234567")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn sbr_r17_fc2_seller_is_the_maker_and_own_tags_stay_out() {
        let hit = parse(page("1234567").as_bytes(), "FC2-PPV-1234567")
            .unwrap()
            .unwrap();
        assert_eq!(hit.metadata.studio, "Sample Seller");
        let unnamed = page("1234567")
            .replace(r#""name":"Sample Seller""#, r#""name":null"#)
            .replace(
                "</h3>",
                r#"</h3><ul><li><a href="https://adult.contents.fc2.com/users/sample/">Linked Seller</a></li></ul>"#,
            );
        let linked = parse(unnamed.as_bytes(), "FC2-PPV-1234567")
            .unwrap()
            .unwrap();
        assert_eq!(linked.metadata.studio, "Linked Seller");
        assert_eq!(hit.metadata.tags, ["単体作品", "巨乳"]);
        assert!(
            !hit.metadata
                .tags
                .iter()
                .any(|tag| tag == "seller-made-junk")
        );
    }
}
