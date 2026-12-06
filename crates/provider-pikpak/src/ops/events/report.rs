use mypikpak_core::playback::ports::PinFuture;
use mypikpak_domain::error::DomainError;
use serde_json::json;

use crate::{
    ops::client::{Client, request},
    transport::{ApiTransport, Sleeper},
};

pub(crate) fn report<'a, T: ApiTransport, S: Sleeper>(
    client: &'a Client<T, S>,
    file_id: &'a str,
    duration_s: u64,
    position_s: u64,
) -> PinFuture<'a, Result<(), DomainError>> {
    Box::pin(async move {
        let body = json!({"event":{"type":"TYPE_PLAY","file_id":file_id,"params":{
            "play_duration":duration_s.to_string(),"play_seconds":position_s.to_string()
        }}});
        client
            .send_write(request("POST", "/drive/v1/events", vec![], Some(body)))
            .await?;
        Ok(())
    })
}
