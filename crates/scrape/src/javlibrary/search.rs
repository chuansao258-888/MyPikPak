use crate::dom::{selector, text};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub url: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Work,
    Hits(Vec<Hit>),
    Nothing,
}

pub fn parse(html: &str, code: &str) -> Found {
    let doc = scraper::Html::parse_document(html);
    let (Ok(work_marker), Ok(list), Ok(number), Ok(title), Ok(link)) = (
        selector("#video_id"),
        selector(".videothumblist .video"),
        selector(".id"),
        selector(".title"),
        selector("a[href]"),
    ) else {
        return Found::Nothing;
    };
    if doc.select(&work_marker).next().is_some() {
        return Found::Work;
    }
    let mut matches = Vec::new();
    for video in doc.select(&list) {
        let Some(found) = video.select(&number).next().map(text) else {
            continue;
        };
        if !found.eq_ignore_ascii_case(code) {
            continue;
        }
        let Some(title) = video.select(&title).next().map(text) else {
            continue;
        };
        let Some(url) = video
            .select(&link)
            .find_map(|a| a.attr("href").and_then(work_url))
        else {
            continue;
        };
        matches.push(Hit { url, title });
    }
    if matches.is_empty() {
        return Found::Nothing;
    }
    let mut regular = Vec::new();
    let mut blu_ray = Vec::new();
    for hit in matches {
        if is_blu_ray(&hit.title) {
            blu_ray.push(hit);
        } else {
            regular.push(hit);
        }
    }
    let mut hits = if regular.is_empty() { blu_ray } else { regular };
    hits.truncate(3);
    Found::Hits(hits)
}

fn work_url(href: &str) -> Option<String> {
    // The list writes the address relative; the same page may also stand there in full.
    let href = href.trim();
    let name = ["./", "/ja/", "https://www.javlibrary.com/ja/"]
        .iter()
        .find_map(|front| href.strip_prefix(front))
        .unwrap_or(href);
    let id = name.strip_prefix("jav")?.strip_suffix(".html")?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(format!("https://www.javlibrary.com/ja/{name}"))
}

fn is_blu_ray(title: &str) -> bool {
    title.contains("ブルーレイ") || title.to_ascii_lowercase().contains("blu-ray")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(hits: &[(&str, &str, &str)]) -> String {
        let videos = hits
            .iter()
            .map(|(number, title, href)| {
                format!(
                    r#"<div class="video"><a href="{href}"><span class="id">{number}</span><span class="title">{title}</span></a></div>"#
                )
            })
            .collect::<String>();
        format!(r#"<div class="videothumblist">{videos}</div>"#)
    }

    #[test]
    fn sbr_r9_neighbour_number_is_no_hit() {
        let html = page(&[
            ("KV-1160", "Longer number", "./javlonger.html"),
            ("AKV-116", "Prefixed number", "./javprefix.html"),
            ("KV-117", "Neighbour", "./javneighbour.html"),
        ]);
        assert_eq!(parse(&html, "KV-116"), Found::Nothing);
    }

    #[test]
    fn sbr_r9_one_hit_is_the_page_of_the_work() {
        let html = r#"<div id="video_id"><span class="text">KV-116</span></div>"#;
        assert_eq!(parse(html, "KV-116"), Found::Work);
    }

    #[test]
    fn sbr_r9_blu_ray_twin_is_left_out() {
        let html = page(&[
            ("KV-116", "KV-116 ブルーレイ", "./javblurayjp.html"),
            ("KV-116", "KV-116 Blu-ray", "./javblurayen.html"),
            ("KV-116", "KV-116 Regular", "./javregular.html"),
        ]);
        assert_eq!(
            parse(&html, "KV-116"),
            Found::Hits(vec![Hit {
                url: "https://www.javlibrary.com/ja/javregular.html".into(),
                title: "KV-116 Regular".into(),
            }])
        );

        let only = page(&[("KV-116", "KV-116 Blu-ray", "./javonly.html")]);
        assert_eq!(
            parse(&only, "KV-116"),
            Found::Hits(vec![Hit {
                url: "https://www.javlibrary.com/ja/javonly.html".into(),
                title: "KV-116 Blu-ray".into(),
            }])
        );
    }

    #[test]
    fn sbr_r9_at_most_three_hits() {
        let html = page(&[
            ("KV-116", "First", "./javfirst.html"),
            ("KV-116", "Second", "./javsecond.html"),
            ("KV-116", "Third", "./javthird.html"),
            ("KV-116", "Fourth", "./javfourth.html"),
        ]);
        let Found::Hits(hits) = parse(&html, "KV-116") else {
            panic!("expected hits");
        };
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[2].title, "Third");
    }
}
