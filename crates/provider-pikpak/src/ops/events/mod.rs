mod delete;
mod list;
mod report;

use crate::{
    ops::playback::PikPakPlayback,
    transport::{ApiTransport, Sleeper},
};
use mypikpak_core::playback::{PlayHistoryRemote, ports::PinFuture};
use mypikpak_domain::error::DomainError;

use mypikpak_domain::{
    drive::EntryCategory,
    playback::{MediaCategory, MediaEntryRef, ServerPlayEvent, ServerPlayPage},
};
use serde_json::Value;

use crate::wire::{FileWire, decode_entry};

pub(crate) fn progress(params: Option<&Value>, field: &str) -> u64 {
    params
        .and_then(|value| value.get(field))
        .and_then(|value| {
            value
                .as_str()
                .and_then(|s| s.parse().ok())
                .or_else(|| value.as_u64())
        })
        .unwrap_or(0)
}

pub(crate) fn event(value: &Value) -> Option<ServerPlayEvent> {
    let event_id = value.get("id")?.as_str()?.to_owned();
    let reference = value.get("reference_resource").and_then(|resource| {
        let wire: FileWire = serde_json::from_value(resource.clone()).ok()?;
        let decoded = decode_entry(&wire).ok()?;
        let parent_id = wire.parent_id.clone().map(mypikpak_domain::drive::EntryId);
        let category = match decoded.category {
            EntryCategory::Video => MediaCategory::Video,
            EntryCategory::Image => MediaCategory::Image,
            EntryCategory::Audio => MediaCategory::Audio,
            _ => MediaCategory::Text,
        };
        Some((
            wire,
            MediaEntryRef {
                width: decoded.width,
                height: decoded.height,
                entry_id: decoded.id,
                entry_name: decoded.name,
                category,
                parent_id,
                size_bytes: decoded.size_bytes,
                modified_at: decoded.modified_at,
            },
        ))
    });
    let params = value.get("params");
    let unavailable = reference.is_none()
        || value
            .get("reference_resource")
            .and_then(|resource| resource.get("trashed"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
    Some(ServerPlayEvent {
        event_id,
        file_id: value
            .get("file_id")
            .and_then(Value::as_str)
            .or_else(|| {
                reference
                    .as_ref()
                    .map(|(_, entry)| entry.entry_id.0.as_str())
            })
            .unwrap_or_default()
            .to_owned(),
        entry: reference.as_ref().map(|(_, entry)| entry.clone()),
        play_seconds: progress(params, "play_seconds"),
        play_duration: progress(params, "play_duration"),
        updated_time: value
            .get("updated_time")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        thumbnail: reference.and_then(|(wire, _)| wire.thumbnail_link),
        unavailable,
    })
}

impl<T: ApiTransport, S: Sleeper> PlayHistoryRemote for PikPakPlayback<T, S> {
    fn list_play<'a>(
        &'a self,
        page_token: Option<&'a str>,
    ) -> PinFuture<'a, Result<ServerPlayPage, DomainError>> {
        list::list(&self.client, page_token)
    }
    fn report_play<'a>(
        &'a self,
        file_id: &'a str,
        duration_s: u64,
        position_s: u64,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        report::report(&self.client, file_id, duration_s, position_s)
    }
    fn delete_play<'a>(&'a self, ids: &'a [String]) -> PinFuture<'a, Result<(), DomainError>> {
        delete::delete(&self.client, ids)
    }
    fn clear_play<'a>(&'a self) -> PinFuture<'a, Result<(), DomainError>> {
        delete::clear(&self.client)
    }
}
