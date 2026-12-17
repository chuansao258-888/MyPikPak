use mypikpak_domain::library::NfoMetadata;

fn tag(out: &mut String, key: &str, value: &str) {
    let text = value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;");
    let end = key.split_whitespace().next().unwrap_or(key);
    out.push_str(&format!("<{key}>{text}</{end}>\n"));
}
pub fn encode(m: &NfoMetadata) -> Vec<u8> {
    let mut out = String::from("\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<movie>\n");
    for (key, value) in [
        ("title", &m.title),
        ("originaltitle", &m.original_title),
        ("sorttitle", &m.code),
        ("num", &m.code),
        ("premiered", &m.release_date),
        ("plot", &m.plot),
        ("studio", &m.studio),
        ("label", &m.label),
    ] {
        tag(&mut out, key, value);
    }
    if let Some(year) = m.release_date.get(..4) {
        tag(&mut out, "year", year);
    }
    if let Some(t) = m.runtime_min {
        tag(&mut out, "runtime", &t.to_string());
    }
    if let Some(r) = m.rating {
        tag(&mut out, "rating", &r.to_string());
    }
    out.push_str("<set>");
    tag(&mut out, "name", &m.series);
    out.push_str("</set>\n");
    for d in &m.directors {
        tag(&mut out, "director", d);
    }
    for t in &m.tags {
        tag(&mut out, "genre", t);
        tag(&mut out, "tag", t);
    }
    for a in &m.actors {
        out.push_str("<actor>");
        tag(&mut out, "name", a);
        tag(
            &mut out,
            "thumb",
            m.actor_thumbs.get(a).map_or("", String::as_str),
        );
        out.push_str("</actor>\n");
    }
    tag(&mut out, "thumb aspect=\"landscape\"", &m.landscape);
    out.push_str("<fanart>");
    tag(&mut out, "thumb", &m.fanart);
    out.push_str("</fanart>\n");
    tag(&mut out, "uniqueid type=\"javdb\"", &m.javdb_id);
    tag(&mut out, "website", &m.website);
    out.push_str("</movie>\n");
    out.into_bytes()
}
