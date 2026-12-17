use crate::dom::{selector, text};
pub fn parse(html: &str, code: &str) -> Vec<String> {
    let Ok(title) = selector(".video-title strong") else {
        return Vec::new();
    };
    let Ok(list) = selector(".movie-list a.box") else {
        return Vec::new();
    };
    let doc = scraper::Html::parse_document(html);
    doc.select(&list)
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
