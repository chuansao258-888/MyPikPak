use DomainError::SourceUnreadable as Invalid;
use mypikpak_domain::{error::DomainError, library::NfoMetadata};

fn decode(mut s: &str) -> Result<String, DomainError> {
    let mut text = String::new();
    while let Some((before, tail)) = s.split_once('&') {
        text.push_str(before);
        let (entity, after) = tail.split_once(';').ok_or(Invalid)?;
        text.push(match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "apos" => '\'',
            "quot" => '"',
            _ => {
                let n = if let Some(hex) = entity.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16)
                } else {
                    entity.strip_prefix('#').ok_or(Invalid)?.parse()
                };
                char::from_u32(n.map_err(|_| Invalid)?).ok_or(Invalid)?
            }
        });
        s = after;
    }
    text.push_str(s);
    Ok(text)
}

#[derive(Default)]
struct Reader {
    m: NfoMetadata,
    actor: String,
    thumb: String,
    year: String,
}
impl Reader {
    fn field(&mut self, path: &[&str], value: String) {
        let m = &mut self.m;
        match path {
            ["movie", "title"] => m.title = value,
            ["movie", "originaltitle"] => m.original_title = value,
            ["movie", "num"] => m.code = value,
            ["movie", "sorttitle"] if m.code.is_empty() => m.code = value,
            ["movie", "year"] => self.year = value,
            ["movie", "premiered"] => m.release_date = value,
            ["movie", "runtime"] => m.runtime_min = value.parse().ok(),
            ["movie", "rating"] => m.rating = value.parse::<f64>().ok().filter(|v| v.is_finite()),
            ["movie", "plot"] => m.plot = value,
            ["movie", "studio"] => m.studio = value,
            ["movie", "label"] => m.label = value,
            ["movie", "set", "name"] => m.series = value,
            ["movie", "director"] if !value.is_empty() => m.directors.push(value),
            ["movie", "genre" | "tag"] if !value.is_empty() && !m.tags.contains(&value) => {
                m.tags.push(value)
            }
            ["movie", "actor", "name"] => self.actor = value,
            ["movie", "actor", "thumb"] => self.thumb = value,
            ["movie", "actor"] => {
                let actor = std::mem::take(&mut self.actor);
                let thumb = std::mem::take(&mut self.thumb);
                if !actor.is_empty() {
                    if !thumb.is_empty() {
                        m.actor_thumbs.insert(actor.clone(), thumb);
                    }
                    m.actors.push(actor);
                }
            }
            ["movie", "thumb"] => m.landscape = value,
            ["movie", "fanart", "thumb"] => m.fanart = value,
            ["movie", "uniqueid"] => m.javdb_id = value,
            ["movie", "website"]
                if (value.starts_with("https://javdb.com/v/")
                    || value.starts_with("https://video.dmm.co.jp/av/content/?id="))
                    && !value.contains(['&', '#', '@']) =>
            {
                m.website = value
            }
            _ => {}
        }
    }
}

/// Only built-in escapes and numeric character references are recognized.
/// No DTD, external resource resolution, recursive expansion or unbounded depth.
pub fn parse(input: &str) -> Result<NfoMetadata, DomainError> {
    let mut s = input.trim_start_matches('\u{feff}').trim();
    let mut reader = Reader::default();
    let mut stack = Vec::new();
    let mut seen = false;
    let mut text = String::new();
    while !s.is_empty() {
        if let Some(comment) = s.strip_prefix("<!--") {
            s = comment.split_once("-->").ok_or(Invalid)?.1;
            continue;
        }
        if let Some(cdata) = s.strip_prefix("<![CDATA[") {
            let (raw, rest) = cdata.split_once("]]>").ok_or(Invalid)?;
            text.push_str(raw);
            s = rest;
            continue;
        }
        if !seen && s.starts_with("<?xml ") {
            s = s.split_once("?>").ok_or(Invalid)?.1.trim_start();
            continue;
        }
        if !s.starts_with('<') {
            let i = s.find('<').unwrap_or(s.len());
            if stack.is_empty() && !s[..i].trim().is_empty() {
                return Err(Invalid);
            }
            text.push_str(&decode(&s[..i])?);
            s = &s[i..];
            continue;
        }
        let (tag, rest) = s[1..].split_once('>').ok_or(Invalid)?;
        s = rest;
        if let Some(end) = tag.strip_prefix('/') {
            if stack.last() != Some(&end.trim()) {
                return Err(Invalid);
            }
            reader.field(&stack, text.trim().to_owned());
            stack.pop();
        } else {
            let name = tag
                .trim_end_matches('/')
                .split_whitespace()
                .next()
                .ok_or(Invalid)?;
            if name.starts_with(['!', '?']) || stack.len() >= 64 {
                return Err(Invalid);
            }
            if stack.is_empty() {
                if seen || name != "movie" {
                    return Err(Invalid);
                }
                seen = true;
            }
            if !tag.ends_with('/') {
                stack.push(name);
            }
        }
        text.clear();
    }
    if !seen || !stack.is_empty() {
        return Err(Invalid);
    }
    if reader.m.release_date.is_empty() {
        reader.m.release_date = reader.year;
    }
    Ok(reader.m)
}
