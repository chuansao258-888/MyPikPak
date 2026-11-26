//! Scriptable server subtitle query and fetcher.

use std::sync::{Arc, Mutex};

use mypikpak_core::playback::{PickedSubtitle, PinFuture, ServerSubtitleFetcher};
use mypikpak_domain::{error::DomainError, playback::ServerSubtitleMatch};

use super::Latch;

#[derive(Default)]
pub struct SubtitleRecorder {
    pub matches: Mutex<Vec<ServerSubtitleMatch>>,
    pub query_error: Mutex<Option<DomainError>>,
    pub query_gate: Mutex<Option<Arc<Latch>>>,
    pub queries: Mutex<Vec<(String, String, u64)>>,
    pub fetched: Mutex<Vec<String>>,
    pub fetch_bytes: Mutex<Vec<u8>>,
}

impl SubtitleRecorder {
    pub async fn query(
        &self,
        gcid: &str,
        name: &str,
        duration_ms: u64,
    ) -> Result<Vec<ServerSubtitleMatch>, DomainError> {
        self.queries
            .lock()
            .unwrap()
            .push((gcid.to_owned(), name.to_owned(), duration_ms));
        let gate = self.query_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.park().await;
        }
        match *self.query_error.lock().unwrap() {
            Some(error) => Err(error),
            None => Ok(self.matches.lock().unwrap().clone()),
        }
    }
}

pub fn server_match(name: &str, ext: &str) -> ServerSubtitleMatch {
    ServerSubtitleMatch {
        gcid: "sub-gcid".into(),
        cid: "sub-gcid".into(),
        url: format!("https://subtitle.invalid/{name}.{ext}"),
        ext: ext.into(),
        name: name.into(),
        duration: Some(1),
        languages: vec![String::new()],
        source: Some(1),
        score: Some(1.0),
        fingerprintf_score: Some(0.0),
    }
}

impl ServerSubtitleFetcher for SubtitleRecorder {
    fn fetch<'a>(
        &'a self,
        subtitle: &'a ServerSubtitleMatch,
    ) -> PinFuture<'a, Result<PickedSubtitle, DomainError>> {
        self.fetched.lock().unwrap().push(subtitle.name.clone());
        let bytes = self.fetch_bytes.lock().unwrap().clone();
        Box::pin(async move {
            Ok(PickedSubtitle {
                file_name: "ignored".into(),
                bytes,
            })
        })
    }
}
