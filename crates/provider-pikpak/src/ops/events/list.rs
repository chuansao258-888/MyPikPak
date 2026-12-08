use mypikpak_core::playback::ports::PinFuture;
use mypikpak_domain::{error::DomainError, playback::ServerPlayPage};
use serde_json::Value;

use crate::{
    ops::{
        client::{Client, add_query, request},
        events::event,
    },
    transport::{ApiTransport, Sleeper},
};

pub(crate) fn list<'a, T: ApiTransport, S: Sleeper>(
    client: &'a Client<T, S>,
    token: Option<&'a str>,
) -> PinFuture<'a, Result<ServerPlayPage, DomainError>> {
    Box::pin(async move {
        let filters = serde_json::json!({"type":{"in":"TYPE_PLAY"}}).to_string();
        let mut query = Vec::new();
        add_query(&mut query, "limit", "50");
        add_query(&mut query, "thumbnail_size", "SIZE_SMALL");
        add_query(&mut query, "filters", filters);
        if let Some(token) = token {
            add_query(&mut query, "page_token", token);
        }
        let response = client
            .read(request("GET", "/drive/v1/events", query, None))
            .await?;
        let events = match response.body.get("events") {
            Some(Value::Array(items)) => items.as_slice(),
            Some(Value::Null) | None if response.body.is_object() => &[],
            _ => return Err(DomainError::DriveInvalidResponse),
        };
        Ok(ServerPlayPage {
            events: events
                .iter()
                .filter_map(|wire| {
                    let event = event(wire)?;
                    let mime_audio = wire
                        .get("mime_type")
                        .and_then(Value::as_str)
                        .is_some_and(|mime| mime.to_ascii_lowercase().starts_with("audio/"));
                    (!mime_audio
                        && event.entry.as_ref().is_none_or(|entry| {
                            entry.category != mypikpak_domain::playback::MediaCategory::Audio
                        }))
                    .then_some(event)
                })
                .collect(),
            next_page_token: response
                .body
                .get("next_page_token")
                .and_then(Value::as_str)
                .filter(|token| !token.is_empty())
                .map(str::to_owned),
        })
    })
}
