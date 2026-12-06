use mypikpak_core::playback::ports::PinFuture;
use mypikpak_domain::error::DomainError;
use serde_json::json;

use crate::{
    ops::client::{Client, request},
    transport::{ApiTransport, Sleeper},
};

pub(crate) fn delete<'a, T: ApiTransport, S: Sleeper>(
    client: &'a Client<T, S>,
    ids: &'a [String],
) -> PinFuture<'a, Result<(), DomainError>> {
    Box::pin(async move {
        if ids.is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let body = json!({"ids":ids});
        client
            .send_write(request(
                "POST",
                "/drive/v1/events:delete",
                vec![],
                Some(body),
            ))
            .await?;
        Ok(())
    })
}

pub(crate) fn clear<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
) -> PinFuture<'_, Result<(), DomainError>> {
    Box::pin(async move {
        let body = json!({"types":["TYPE_PLAY"]});
        client
            .send_write(request(
                "POST",
                "/drive/v1/events:clear",
                vec![],
                Some(body),
            ))
            .await?;
        Ok(())
    })
}
