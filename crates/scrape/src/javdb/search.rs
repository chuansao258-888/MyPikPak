use super::{selector, text};
pub fn parse(html: &str, code: &str) -> Vec<String> {
    let doc = scraper::Html::parse_document(html);
    let title = selector(".video-title strong");
    doc.select(&selector(".movie-list a.box"))
        .filter_map(|a| {
            let id = a.attr("href")?.strip_prefix("/v/")?;
            (text(a.select(&title).next()?).eq_ignore_ascii_case(code)
                && !id.is_empty()
                && id.bytes().all(|b| b.is_ascii_alphanumeric()))
            .then(|| id.to_owned())
        })
        .take(5)
        .collect()
}
