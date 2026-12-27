#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PageKind {
    Check,
    Page,
    Other,
}

pub(super) fn page_kind(html: &str) -> PageKind {
    let lower = html.to_ascii_lowercase();
    if lower.contains("cf-chl")
        || lower.contains("cf_chl_opt")
        || lower.contains("<title>just a moment")
    {
        return PageKind::Check;
    }
    if lower.contains(r#"id="searchbox""#)
        || lower.contains(r#"id="menu""#)
        || lower.contains(r#"class="menulist""#)
        || lower.contains("vl_newrelease.php")
    {
        return PageKind::Page;
    }
    PageKind::Other
}

pub(super) fn allowed(url: &tauri::Url) -> bool {
    if url.as_str() == "about:blank" {
        return true;
    }
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some("www.javlibrary.com" | "javlibrary.com" | "challenges.cloudflare.com")
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sbr_r8_kinds_of_a_page() {
        for html in [
            "<script src='cf-chl-widget'></script>",
            "<script>window.CF_CHL_OPT={}</script>",
            "<HTML><HEAD><TITLE>Just A Moment</TITLE>",
        ] {
            assert_eq!(page_kind(html), PageKind::Check, "{html}");
        }
        for html in [
            r#"<input id="searchbox">"#,
            r#"<div id="menu"></div>"#,
            r#"<ul class="menulist"></ul>"#,
            r#"<a href="vl_newrelease.php?page=2">new</a>"#,
        ] {
            assert_eq!(page_kind(html), PageKind::Page, "{html}");
        }
        assert_eq!(
            page_kind(r#"<title>Just A Moment</title><input id="searchbox">"#),
            PageKind::Check,
            "a check wins over page markers"
        );
        assert_eq!(
            page_kind("<html><body>plain</body></html>"),
            PageKind::Other
        );
    }

    #[test]
    fn sbr_r8_only_the_hosts_of_the_site() {
        for url in [
            "https://www.javlibrary.com/ja/",
            "https://javlibrary.com/ja/",
            "https://challenges.cloudflare.com/turnstile/v0/api.js",
            "about:blank",
        ] {
            assert!(allowed(&url.parse().unwrap()), "{url}");
        }
        for url in [
            "http://www.javlibrary.com/ja/",
            "https://www.javlibrary.com:444/ja/",
            "https://javlibrary.com.example/ja/",
            "https://evil.javlibrary.com/ja/",
            "https://example.com/ja/",
            "about:blank#fragment",
        ] {
            assert!(!allowed(&url.parse().unwrap()), "{url}");
        }
        let mut named: tauri::Url = "https://www.javlibrary.com/ja/".parse().unwrap();
        named.set_username("someone").unwrap();
        assert!(!allowed(&named));
    }
}
