//! Tar conversion of drive folders on the `CloudRemote` port (DRV-11,
//! API-I29).
//!
//! `files/pack` is synchronous and in place: the folder id becomes the tar
//! file id and no server task exists. Status is therefore a read-back of the
//! packed ids, found through a bounded process-local `operation -> ids` map.
//! The wire takes no artifact name, so `TarPackRequest::file_name` is never
//! sent; the real name is whatever the server chose.

use std::collections::VecDeque;

use mypikpak_domain::{
    cloud::{TarPackReceipt, TarPackRequest, TarTaskSnapshot, TarTaskState},
    error::DomainError,
    transfers::OperationId,
};
use serde_json::json;

use crate::ops::archive::decompress::ambiguous_as_unknown;
use crate::ops::client::{Client, request};
use crate::ops::operation_map::OPERATION_TASK_CAP;
use crate::transport::{ApiTransport, Sleeper};
use crate::wire::FileWire;

const FILE_KIND: &str = "drive#file";
const FOLDER_KIND: &str = "drive#folder";
const TAR_SUFFIX: &str = ".tar";

/// Bounded `operation -> packed entry ids` map, oldest evicted first. A
/// missing operation proves nothing: it stays `OutcomeUnknown`.
#[derive(Default)]
pub(crate) struct TarOperationMap {
    entries: VecDeque<(String, Vec<String>)>,
}

impl TarOperationMap {
    pub(crate) fn insert(&mut self, operation: String, entry_ids: Vec<String>) {
        self.entries.retain(|(known, _)| *known != operation);
        while self.entries.len() >= OPERATION_TASK_CAP {
            self.entries.pop_front();
        }
        self.entries.push_back((operation, entry_ids));
    }

    pub(crate) fn get(&self, operation: &str) -> Option<&[String]> {
        self.entries
            .iter()
            .find(|(known, _)| known == operation)
            .map(|(_, entry_ids)| entry_ids.as_slice())
    }
}

/// What a pack run leaves behind for later status reads.
pub(crate) struct PackRun {
    pub(crate) result: Result<TarPackReceipt, DomainError>,
    /// Read-back can settle the operation: every id was dispatched and no
    /// answer was a definite rejection.
    pub(crate) traceable: bool,
}

/// One `files/pack` per id, in request order, each sent once; the first
/// non-2xx stops the run. An ambiguous answer is `OutcomeUnknown` (core
/// treats every other error as a definite failure). It stays traceable only
/// on the last id: an unsent folder could never be read back as converted.
pub(crate) async fn pack<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    submit: &TarPackRequest,
) -> PackRun {
    let mut remaining = submit.entry_ids.iter();
    for entry_id in remaining.by_ref() {
        let body = json!({ "folderId": entry_id });
        let sent = client
            .send_write(request("POST", "/drive/v1/files/pack", vec![], Some(body)))
            .await;
        if let Err(error) = sent {
            let error = ambiguous_as_unknown(error);
            return PackRun {
                traceable: error == DomainError::OutcomeUnknown && remaining.len() == 0,
                result: Err(error),
            };
        }
    }
    if submit.entry_ids.is_empty() {
        return PackRun {
            result: Err(DomainError::InvalidInput),
            traceable: false,
        };
    }
    PackRun {
        result: Ok(TarPackReceipt {
            remote_task_id: None,
        }),
        traceable: true,
    }
}

enum Conversion {
    Converted(String),
    StillFolder,
    Unrecognized,
}

/// The detail answer proves conversion by kind plus name suffix;
/// `params.tar_file_unpack` only appears in listings (LIVE) and is ignored.
fn conversion_of(wire: FileWire) -> Conversion {
    match (wire.kind.as_deref(), wire.name) {
        (Some(FILE_KIND), Some(name)) if name.ends_with(TAR_SUFFIX) => Conversion::Converted(name),
        (Some(FOLDER_KIND), _) => Conversion::StillFolder,
        _ => Conversion::Unrecognized,
    }
}

fn snapshot(
    operation: &OperationId,
    state: TarTaskState,
    file_name: Option<String>,
) -> TarTaskSnapshot {
    TarTaskSnapshot {
        operation_id: operation.clone(),
        state,
        file_name,
        origin_label: None,
        error_code: None,
    }
}

/// An operation this process holds no ids for: nothing is read.
pub(crate) fn untracked(operation: &OperationId) -> TarTaskSnapshot {
    snapshot(operation, TarTaskState::OutcomeUnknown, None)
}

/// Reads every packed id back. A failed or unrecognized read makes the whole
/// operation `OutcomeUnknown`; otherwise any remaining folder is `Running`.
/// `Confirmed` carries the server name of the first entry.
pub(crate) async fn status<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    operation: &OperationId,
    entry_ids: &[String],
) -> TarTaskSnapshot {
    let mut first_name = None;
    let mut folder_remains = false;
    for entry_id in entry_ids {
        let Ok(wire) = client.fetch_file(entry_id).await else {
            return untracked(operation);
        };
        match conversion_of(wire) {
            Conversion::Converted(name) => {
                first_name.get_or_insert(name);
            }
            Conversion::StillFolder => folder_remains = true,
            Conversion::Unrecognized => return untracked(operation),
        }
    }
    if folder_remains {
        snapshot(operation, TarTaskState::Running, None)
    } else {
        snapshot(operation, TarTaskState::Confirmed, first_name)
    }
}

#[cfg(test)]
mod tests {
    use super::{OPERATION_TASK_CAP, TarOperationMap};

    #[test]
    fn tar_operation_map_is_bounded() {
        let mut map = TarOperationMap::default();
        for index in 0..=OPERATION_TASK_CAP {
            map.insert(format!("op-{index}"), vec![format!("id-{index}")]);
        }
        assert_eq!(map.entries.len(), OPERATION_TASK_CAP);
        assert_eq!(map.get("op-0"), None);
        assert_eq!(map.get("op-1"), Some(&["id-1".to_owned()][..]));
    }
}
