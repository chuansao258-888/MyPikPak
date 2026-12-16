//! MED-01 server subtitle matching. The subtitle bytes themselves are not an
//! API call: they are a plain GET of the returned link on the content plane.

use mypikpak_domain::{error::DomainError, playback::ServerSubtitleMatch};

use crate::{
    ops::client::{Client, request},
    transport::{ApiTransport, Sleeper, classify},
    wire::subtitle::decode_subtitles,
};

const SUBTITLE_PATH: &str = "/oracle/subtitle";

/// All three parameters are mandatory; `name` includes the file extension and
/// `duration_ms` is the video's. Errors use the drive gateway envelope
/// (API-I16), including a failure answered with HTTP 200.
pub(crate) async fn query<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    gcid: &str,
    name: &str,
    duration_ms: u64,
) -> Result<Vec<ServerSubtitleMatch>, DomainError> {
    if gcid.is_empty() || name.is_empty() || duration_ms == 0 {
        return Err(DomainError::InvalidInput);
    }
    let query = vec![
        ("gcid".to_owned(), gcid.to_owned()),
        ("name".to_owned(), name.to_owned()),
        ("duration".to_owned(), duration_ms.to_string()),
    ];
    let response = client
        .read(request("GET", SUBTITLE_PATH, query, None))
        .await?;
    let signal = classify::signal_from_body(response.status, &response.body);
    decode_subtitles(&response.body).map_err(|_| {
        classify::map_signal(&signal, false, classify::ErrorPolicy::Api)
    })
}
