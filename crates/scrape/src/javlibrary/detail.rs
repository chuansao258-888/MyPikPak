use crate::dom::{first_text, selector, text};
use mypikpak_core::library::ports::Site;
use mypikpak_domain::{error::DomainError, library::*};

fn clean(value: String) -> String {
    let value = value.trim();
    if value == "----" {
        String::new()
    } else {
        value.to_owned()
    }
}

fn attribute(doc: &scraper::Html, css: &str, name: &str) -> Result<String, DomainError> {
    let selector = selector(css)?;
    Ok(doc
        .select(&selector)
        .next()
        .and_then(|node| node.attr(name))
        .map(str::trim)
        .unwrap_or_default()
        .to_owned())
}

fn links(doc: &scraper::Html, css: &str) -> Result<Vec<String>, DomainError> {
    let selector = selector(css)?;
    Ok(doc
        .select(&selector)
        .filter_map(|link| {
            let value = clean(text(link));
            (!value.is_empty()).then_some(value)
        })
        .collect())
}

fn first_link(doc: &scraper::Html, css: &str) -> Result<String, DomainError> {
    let selector = selector(css)?;
    Ok(doc
        .select(&selector)
        .next()
        .map(text)
        .map(clean)
        .unwrap_or_default())
}

fn is_alias(link: scraper::ElementRef<'_>) -> bool {
    link.value().classes().any(|class| class == "alias")
        || link
            .ancestors()
            .filter_map(scraper::ElementRef::wrap)
            .any(|node| node.value().classes().any(|class| class == "alias"))
}

fn cast(doc: &scraper::Html) -> Result<Vec<String>, DomainError> {
    let stars = selector("#video_cast .star a")?;
    Ok(doc
        .select(&stars)
        .filter(|link| !is_alias(*link))
        .filter_map(|link| {
            let value = clean(text(link));
            (!value.is_empty()).then_some(value)
        })
        .collect())
}

fn title_without_number(value: String, number: &str) -> String {
    let title = clean(value);
    if title.eq_ignore_ascii_case(number) {
        return String::new();
    }
    if title.len() > number.len()
        && title.is_char_boundary(number.len())
        && title[..number.len()].eq_ignore_ascii_case(number)
        && title[number.len()..]
            .chars()
            .next()
            .is_some_and(char::is_whitespace)
    {
        return clean(title[number.len()..].trim_start().to_owned());
    }
    title
}

fn runtime(value: &str) -> Option<u32> {
    let value = clean(value.to_owned());
    let digits = value
        .split(|c: char| !c.is_ascii_digit())
        .find(|part| !part.is_empty())?;
    digits.parse().ok()
}

fn rating(value: &str) -> Option<f64> {
    let value = clean(value.to_owned());
    let value = value.strip_prefix('(').unwrap_or(&value);
    let value = value.strip_suffix(')').unwrap_or(value).trim();
    let score: f64 = value.parse().ok()?;
    score.is_finite().then_some(score / 2.0)
}

fn jacket(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return String::new();
    }
    let url = if raw.starts_with("//") {
        format!("https:{raw}")
    } else if let Some(rest) = raw.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        raw.to_owned()
    };
    if crate::http::allowed(Site::Dmm, &url) {
        url
    } else {
        String::new()
    }
}

fn page_name(url: &str) -> Result<String, DomainError> {
    let parsed = reqwest::Url::parse(url).map_err(|_| DomainError::DriveInvalidResponse)?;
    let name = parsed
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .and_then(|name| name.strip_suffix(".html"))
        .filter(|name| !name.is_empty())
        .ok_or(DomainError::DriveInvalidResponse)?;
    Ok(name.to_owned())
}

// reuse-ignore: the page of a work of JavLibrary; NfoMetadata is what it fills.
pub fn parse(html: &str, code: &str, url: &str) -> Result<Option<ScrapeCandidate>, DomainError> {
    let doc = scraper::Html::parse_document(html);
    let number = clean(first_text(&doc, "#video_id .text")?);
    if number.is_empty() {
        return Err(DomainError::DriveInvalidResponse);
    }
    if !number.eq_ignore_ascii_case(code) {
        return Ok(None);
    }
    let title = title_without_number(first_text(&doc, "#video_title a")?, &number);
    let metadata = NfoMetadata {
        code: code.into(),
        title,
        release_date: clean(first_text(&doc, "#video_date .text")?),
        runtime_min: runtime(&first_text(&doc, "#video_length .text")?),
        rating: rating(&first_text(&doc, "#video_review .score")?),
        studio: first_link(&doc, "#video_maker .maker a")?,
        label: first_link(&doc, "#video_label .label a")?,
        directors: links(&doc, "#video_director .director a")?,
        tags: links(&doc, "#video_genres .genre a")?,
        actors: cast(&doc)?,
        landscape: jacket(&attribute(&doc, "#video_jacket_img", "src")?),
        website: url.into(),
        ..Default::default()
    };
    Ok(Some(ScrapeCandidate {
        candidate_id: page_name(url)?,
        metadata,
        source: ScrapeSourceKind::JavLibrary,
        cover: CoverSource::NoOfficialCover,
        diff: Default::default(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://www.javlibrary.com/ja/javkv116.html";

    #[test]
    fn sbr_r7_every_field_is_read() {
        let html = r#"
            <div id="video_id"><span class="text">KV-116</span></div>
            <div id="video_title"><a href="./javkv116.html">KV-116 Sample title</a></div>
            <div id="video_date"><span class="text">2024-01-31</span></div>
            <div id="video_length"><span class="text">128</span></div>
            <div id="video_director">
                <span class="director"><a href="/director/1">Director One</a></span>
                <span class="director"><a href="/director/2">Director Two</a></span>
            </div>
            <div id="video_maker"><span class="maker"><a href="/maker/1">Maker One</a></span></div>
            <div id="video_label"><span class="label"><a href="/label/1">Label One</a></span></div>
            <div id="video_genres">
                <span class="genre"><a href="/genre/1">Tag One</a></span>
                <span class="genre"><a href="/genre/2">Tag Two</a></span>
            </div>
            <div id="video_cast">
                <span class="star"><a href="/star/a">Actor One</a><a class="alias" href="/star/x">Alias ignored</a></span>
                <span class="star"><a href="/star/b">Actor Two</a></span>
            </div>
            <div id="video_review"><span class="score">(8.50)</span></div>
            <img id="video_jacket_img" src="//pics.dmm.co.jp/mono/movie/adult/118kv116/118kv116pl.jpg">
        "#;
        let candidate = parse(html, "KV-116", URL).unwrap().unwrap();
        let m = &candidate.metadata;
        assert_eq!(candidate.candidate_id, "javkv116");
        assert_eq!(candidate.source, ScrapeSourceKind::JavLibrary);
        assert_eq!(candidate.cover, CoverSource::NoOfficialCover);
        assert_eq!(m.code, "KV-116");
        assert_eq!(m.title, "Sample title");
        assert_eq!(m.release_date, "2024-01-31");
        assert_eq!(m.runtime_min, Some(128));
        assert_eq!(m.rating, Some(4.25));
        assert_eq!(m.studio, "Maker One");
        assert_eq!(m.label, "Label One");
        assert_eq!(m.directors, ["Director One", "Director Two"]);
        assert_eq!(m.tags, ["Tag One", "Tag Two"]);
        assert_eq!(m.actors, ["Actor One", "Actor Two"]);
        assert_eq!(
            m.landscape,
            "https://pics.dmm.co.jp/mono/movie/adult/118kv116/118kv116pl.jpg"
        );
        assert_eq!(m.website, URL);
    }

    #[test]
    fn sbr_r7_missing_fields_stay_empty() {
        let html = r#"
            <div id="video_id"><span class="text">KV-116</span></div>
            <div id="video_title"><a href="./javkv116.html">KV-116 ----</a></div>
            <div id="video_date"><span class="text">----</span></div>
            <div id="video_length"><span class="text">----</span></div>
            <div id="video_director"><span class="director">----</span></div>
            <div id="video_maker"><span class="maker">----</span></div>
            <div id="video_label"><span class="label">----</span></div>
            <div id="video_genres"><span class="genre">----</span></div>
            <div id="video_cast"><span class="star">----</span></div>
            <div id="video_review"><span class="score">----</span></div>
            <img id="video_jacket_img" src="https://evil.example/jacket.jpg">
        "#;
        let candidate = parse(html, "KV-116", URL).unwrap().unwrap();
        let m = &candidate.metadata;
        assert!(m.title.is_empty());
        assert!(m.release_date.is_empty());
        assert_eq!(m.runtime_min, None);
        assert_eq!(m.rating, None);
        assert!(m.studio.is_empty() && m.label.is_empty());
        assert!(m.directors.is_empty() && m.tags.is_empty() && m.actors.is_empty());
        assert!(m.landscape.is_empty());
    }

    #[test]
    fn sbr_r7_another_number_is_not_this_candidate() {
        let html = r#"<div id="video_id"><span class="text">KV-117</span></div>"#;
        assert!(parse(html, "KV-116", URL).unwrap().is_none());
    }
}
