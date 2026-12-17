use mypikpak_domain::error::DomainError;
use scraper::{ElementRef, Html, Selector};

pub(crate) fn selector(css: &str) -> Result<Selector, DomainError> {
    Selector::parse(css).map_err(|_| DomainError::DriveInvalidResponse)
}

pub(crate) fn text(node: ElementRef<'_>) -> String {
    node.text().collect::<String>().trim().to_owned()
}

pub(crate) fn first_text(doc: &Html, css: &str) -> Result<String, DomainError> {
    Ok(doc
        .select(&selector(css)?)
        .next()
        .map(text)
        .unwrap_or_default())
}
