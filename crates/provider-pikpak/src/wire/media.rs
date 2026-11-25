use serde_json::Value;

use mypikpak_core::playback::ports::MediaDescriptor;
use mypikpak_domain::{
    drive::EntryCategory,
    error::DomainError,
    playback::{MediaVariant, VariantLabel},
};

use super::links::is_downloadable;
use crate::transport::SecretText;

use super::flex::number_opt;

#[derive(Clone)]
pub struct MediaLink {
    pub variant_id: String,
    pub label: VariantLabel,
    pub selectable: bool,
    pub url: SecretText,
}

impl std::fmt::Debug for MediaLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaLink")
            .field("variant_id", &self.variant_id)
            .field("label", &self.label)
            .field("selectable", &self.selectable)
            .field(
                "url",
                &if self.url.expose().is_empty() {
                    "None"
                } else {
                    "[REDACTED]"
                },
            )
            .finish()
    }
}

pub fn decode_media(
    value: &Value,
    category: EntryCategory,
) -> Result<(MediaDescriptor, Vec<MediaLink>), DomainError> {
    let medias = value.get("medias").and_then(Value::as_array);
    let duration = medias
        .and_then(|items| {
            items
                .iter()
                .find(|item| item.get("is_origin").and_then(Value::as_bool) == Some(true))
        })
        .and_then(|item| item.get("video").and_then(|video| video.get("duration")))
        .and_then(number_opt)
        .or_else(|| {
            medias.and_then(|items| {
                items.iter().find_map(|item| {
                    item.get("video")
                        .and_then(|video| video.get("duration"))
                        .and_then(number_opt)
                })
            })
        })
        .or_else(|| {
            value
                .get("params")
                .and_then(|v| v.get("duration"))
                .and_then(number_opt)
        })
        .unwrap_or(0);
    if category == EntryCategory::Image {
        return Ok((
            MediaDescriptor {
                duration_ms: duration.saturating_mul(1_000),
                variants: Vec::new(),
            },
            Vec::new(),
        ));
    }
    let mut variants = Vec::new();
    let mut links = Vec::new();
    for media in value
        .get("medias")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if media.get("is_visible").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(variant_id) = media
            .get("media_id")
            .or_else(|| media.get("media_name"))
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
        else {
            continue;
        };
        let label = if media.get("is_origin").and_then(Value::as_bool) == Some(true) {
            VariantLabel::Original
        } else {
            match media
                .get("video")
                .and_then(|v| v.get("height"))
                .and_then(number_opt)
            {
                Some(720) => VariantLabel::P720,
                Some(480) => VariantLabel::P480,
                _ => continue,
            }
        };
        let selectable = media.get("need_more_quota").and_then(Value::as_bool) != Some(true)
            && media
                .get("vip_types")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty);
        let Some(url) = media
            .get("link")
            .and_then(|v| v.get("url"))
            .and_then(Value::as_str)
            .filter(|v| is_downloadable(v))
        else {
            continue;
        };
        variants.push(MediaVariant {
            variant_id: variant_id.to_owned(),
            label,
            selectable,
        });
        links.push(MediaLink {
            variant_id: variant_id.to_owned(),
            label,
            selectable,
            url: SecretText::new(url),
        });
    }
    if links.is_empty() {
        return Err(DomainError::SourceUnreadable);
    }
    Ok((
        MediaDescriptor {
            duration_ms: duration.saturating_mul(1_000),
            variants,
        },
        links,
    ))
}
