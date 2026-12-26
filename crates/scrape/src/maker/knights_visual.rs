//! SRC-M1 b/c: Knights Visual. The search page names the page of the work, and
//! that page has one table with the data. The sales text and the comments of
//! readers below it are never read.
use super::picture::{self, Shape};
use crate::{
    dom::{first_text, selector, text},
    http::allowed,
};
use mypikpak_core::library::ports::*;
use mypikpak_domain::{error::DomainError, library::*, time::CalendarDate};
use reqwest::Url;
use scraper::{ElementRef, Html};

const HOME: &str = "https://www.knights-visual.com";
const STUDIO: &str = "Knights Visual";

pub(super) async fn work(
    http: &dyn ScrapeHttp,
    code: &str,
) -> Result<Option<ScrapeCandidate>, DomainError> {
    let number = code.to_ascii_lowercase();
    let search = format!("{HOME}/?s={number}");
    let Some(html) = page(http, &search).await? else {
        return Ok(None);
    };
    let Some(address) = work_address(&html, &search, &number)? else {
        return Ok(None);
    };
    match page(http, &address).await? {
        Some(html) => parse(&html, code, &address),
        None => Ok(None),
    }
}

/// `None` when the site has no such page.
async fn page(http: &dyn ScrapeHttp, url: &str) -> Result<Option<String>, DomainError> {
    let response = super::ask(http, url).await?;
    Ok(crate::http::usable(response.status)?
        .then(|| String::from_utf8_lossy(&response.body).into_owned()))
}

/// The page `/works/…/<number>/` that the search page links. A link to the
/// comments of a page has a fragment, which `allowed` refuses.
fn work_address(html: &str, search: &str, number: &str) -> Result<Option<String>, DomainError> {
    let base = Url::parse(search).map_err(|_| DomainError::DriveInvalidResponse)?;
    let link = selector("a[href]")?;
    Ok(Html::parse_document(html)
        .select(&link)
        .filter_map(|a| base.join(a.attr("href")?).ok())
        .find(|url| {
            allowed(Site::KnightsVisual, url.as_str())
                && url
                    .path()
                    .strip_prefix("/works/")
                    .and_then(|path| path.strip_suffix('/'))
                    .and_then(|path| path.rsplit('/').next())
                    == Some(number)
        })
        .map(String::from))
}

/// `None` when the page does not state the number of `code`.
// reuse-ignore: reads the page of this site; incomplete only looks for empty fields.
fn parse(html: &str, code: &str, page: &str) -> Result<Option<ScrapeCandidate>, DomainError> {
    let doc = Html::parse_document(html);
    let rows = selector(".kvp_goods_info_table tr")?;
    let (names, values) = (selector("td.label")?, selector("td.data")?);
    let mut m = NfoMetadata {
        code: code.into(),
        studio: STUDIO.into(),
        ..Default::default()
    };
    let mut states_number = false;
    for row in doc.select(&rows) {
        let (Some(name), Some(cell)) = (row.select(&names).next(), row.select(&values).next())
        else {
            continue;
        };
        let value = text(cell);
        match text(name).as_str() {
            "商品番号" => states_number = value.eq_ignore_ascii_case(code),
            "レーベル" => m.label = value,
            "出演者" => m.actors = performers(cell, &value)?,
            "収録時間" => {
                m.runtime_min = value.split('分').next().and_then(|v| v.trim().parse().ok());
            }
            "発売日" => m.release_date = release_date(&value),
            _ => {}
        }
    }
    if !states_number {
        return Ok(None);
    }
    let number = code.to_ascii_lowercase();
    m.title = without_number(&first_text(&doc, "h1.entry-title")?, &number);
    m.fanart = cover_address(&doc, page, &number)?;
    let cover = if m.fanart.is_empty() {
        CoverSource::NoOfficialCover
    } else {
        CoverSource::OfficialSite
    };
    Ok(Some(ScrapeCandidate {
        candidate_id: number,
        metadata: m,
        source: ScrapeSourceKind::KnightsVisual,
        cover,
        diff: Default::default(),
    }))
}

/// The links of the cell when it has them, else its text, separated by a comma
/// or a slash. A name may contain a space or a middle dot.
fn performers(cell: ElementRef<'_>, value: &str) -> Result<Vec<String>, DomainError> {
    let link = selector("a")?;
    let mut names: Vec<String> = cell.select(&link).map(text).collect();
    names.retain(|name| !name.is_empty());
    if names.is_empty() {
        names = value
            .split(['、', ',', '，', '/'])
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .collect();
    }
    Ok(names)
}

/// `2017年10月1日`, `2017/10/01` or `2017-10-01` as `2017-10-01`; anything else
/// leaves the field empty.
fn release_date(value: &str) -> String {
    let parts: Vec<&str> = if let Some(value) = value.strip_suffix('日') {
        value
            .split_once('年')
            .and_then(|(year, rest)| rest.split_once('月').map(|(month, day)| [year, month, day]))
            .into_iter()
            .flatten()
            .collect()
    } else {
        let separator = if value.contains('/') { '/' } else { '-' };
        value.split(separator).collect()
    };
    let [year, month, day] = parts.as_slice() else {
        return String::new();
    };
    let (4, Ok(year), Ok(month), Ok(day)) = (
        year.len(),
        year.parse::<i32>(),
        month.trim().parse::<u8>(),
        day.trim().parse::<u8>(),
    ) else {
        return String::new();
    };
    if !CalendarDate::new(year, month, day).is_valid() {
        return String::new();
    }
    format!("{year:04}-{month:02}-{day:02}")
}

/// The heading without the number that stands before or behind it, bare or in
/// brackets. `number` is in lower case.
fn without_number(title: &str, number: &str) -> String {
    const FRAMES: [(&str, &str); 5] =
        [("【", "】"), ("[", "]"), ("（", "）"), ("(", ")"), ("", "")];
    let separator = |c: char| c.is_whitespace() || matches!(c, '-' | ':' | '：' | '|' | '｜');
    // Lower case of ASCII letters only: every byte keeps its place.
    let lower = title.to_ascii_lowercase();
    for (open, close) in FRAMES {
        let framed = format!("{open}{number}{close}");
        if let Some(rest) = lower.strip_prefix(&framed)
            && !rest.starts_with(|c: char| c.is_ascii_digit())
        {
            return title[framed.len()..]
                .trim_start_matches(separator)
                .to_owned();
        }
        if let Some(rest) = lower.strip_suffix(&framed)
            && !rest.ends_with(|c: char| c.is_ascii_alphanumeric())
        {
            return title[..rest.len()].trim_end_matches(separator).to_owned();
        }
    }
    title.to_owned()
}

/// The jacket that the page links around its picture, else the front.
fn cover_address(doc: &Html, page: &str, number: &str) -> Result<String, DomainError> {
    let base = Url::parse(page).map_err(|_| DomainError::DriveInvalidResponse)?;
    let (link, image) = (selector("a[href]")?, selector("img[src]")?);
    let shown = |address: Option<&str>, shape: Shape| {
        let url = String::from(base.join(address?).ok()?);
        picture::shows(&url, number, shape).then_some(url)
    };
    let jacket = doc
        .select(&link)
        .filter(|a| a.select(&image).next().is_some())
        .find_map(|a| shown(a.attr("href"), Shape::Jacket));
    Ok(jacket
        .or_else(|| {
            doc.select(&image)
                .find_map(|img| shown(img.attr("src"), Shape::Front))
        })
        .or_else(|| {
            doc.select(&link)
                .find_map(|a| shown(a.attr("href"), Shape::Front))
        })
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn src_m1_c_the_heading_loses_its_number_only() {
        for (title, want) in [
            ("KV-116 作品の名前", "作品の名前"),
            ("【KV-116】作品の名前（総集編）", "作品の名前（総集編）"),
            ("作品の名前 [kv-116]", "作品の名前"),
            ("作品の名前（KV-116）", "作品の名前"),
            ("作品の名前", "作品の名前"),
            ("KV-1160 作品の名前", "KV-1160 作品の名前"),
            ("KV-116", ""),
        ] {
            assert_eq!(without_number(title, "kv-116"), want, "{title}");
        }
    }

    #[test]
    fn src_m1_c_three_forms_of_a_date_are_read() {
        for (value, want) in [
            ("2017年10月1日", "2017-10-01"),
            ("2017/10/01", "2017-10-01"),
            ("2017-10-01", "2017-10-01"),
            ("2017年10月", ""),
            ("2017年2月30日", ""),
            ("17/10/01", ""),
            ("10月1日", ""),
            ("近日発売", ""),
            ("", ""),
        ] {
            assert_eq!(release_date(value), want, "{value}");
        }
    }
}
