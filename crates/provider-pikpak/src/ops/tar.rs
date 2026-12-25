//! Tar conversion of drive folders on the `CloudRemote` port (DRV-11,
//! API-I29).
//!
//! `files/pack` is synchronous and in place: the folder id becomes the tar
//! file id and no server task exists. `files/unpack` is the way back. Status is
//! therefore a read-back of the converted ids, found through a bounded
//! process-local `operation -> ids` map.
//! The wire takes no artifact name, so `TarPackRequest::file_name` is never
//! sent; the real name is whatever the server chose.

use std::collections::VecDeque;

use mypikpak_domain::{
    cloud::{TarAction, TarPackReceipt, TarPackRequest, TarStop, TarTaskSnapshot, TarTaskState},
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

/// The direction of an operation and the ids it was sent for.
pub(crate) type TarTarget = (TarAction, Vec<String>);

/// Bounded `operation -> converted entry ids` map, oldest evicted first. A
/// missing operation proves nothing: it stays `OutcomeUnknown`.
#[derive(Default)]
pub(crate) struct TarOperationMap {
    entries: VecDeque<(String, TarTarget)>,
}

impl TarOperationMap {
    pub(crate) fn insert(&mut self, operation: String, target: TarTarget) {
        self.entries.retain(|(known, _)| *known != operation);
        while self.entries.len() >= OPERATION_TASK_CAP {
            self.entries.pop_front();
        }
        self.entries.push_back((operation, target));
    }

    pub(crate) fn get(&self, operation: &str) -> Option<&TarTarget> {
        self.entries
            .iter()
            .find(|(known, _)| known == operation)
            .map(|(_, target)| target)
    }
}

/// What a run leaves behind for later status reads.
pub(crate) struct TarRun {
    pub(crate) result: Result<TarPackReceipt, DomainError>,
    /// Read-back can settle the operation: every id was dispatched and no
    /// answer was a definite rejection.
    pub(crate) traceable: bool,
}

/// One `files/pack` or `files/unpack` per id, in request order, each sent once;
/// the first non-2xx stops the run. An ambiguous answer is `OutcomeUnknown`
/// (core treats every other error as a definite failure). It stays traceable
/// only on the last id: an unsent entry could never be read back as converted.
// reuse-ignore: the HTTP side of CloudRemote for a pack and an unpack; CloudService::create_tar_pack is its caller
pub(crate) async fn convert<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    submit: &TarPackRequest,
) -> TarRun {
    let path = match submit.action {
        TarAction::Pack => "/drive/v1/files/pack",
        TarAction::Unpack => "/drive/v1/files/unpack",
    };
    for (index, entry_id) in submit.entry_ids.iter().enumerate() {
        let body = json!({ "folderId": entry_id });
        let sent = client
            .send_write(request("POST", path, vec![], Some(body)))
            .await;
        if let Err(error) = sent {
            let error = ambiguous_as_unknown(error);
            return TarRun {
                traceable: error == DomainError::OutcomeUnknown
                    && index + 1 == submit.entry_ids.len(),
                result: Ok(TarPackReceipt {
                    remote_task_id: None,
                    stopped: Some(TarStop {
                        converted: index,
                        error,
                    }),
                }),
            };
        }
    }
    if submit.entry_ids.is_empty() {
        return TarRun {
            result: Err(DomainError::InvalidInput),
            traceable: false,
        };
    }
    TarRun {
        result: Ok(TarPackReceipt::default()),
        traceable: true,
    }
}

enum Conversion {
    Converted(String),
    NotYet,
    Unrecognized,
}

/// The detail answer proves conversion by kind plus name suffix;
/// `params.tar_file_unpack` only appears in listings (LIVE) and is ignored.
fn conversion_of(action: TarAction, wire: FileWire) -> Conversion {
    let name = wire.name.unwrap_or_default();
    let shape = match wire.kind.as_deref() {
        Some(FILE_KIND) if name.ends_with(TAR_SUFFIX) => TarAction::Pack,
        Some(FOLDER_KIND) => TarAction::Unpack,
        _ => return Conversion::Unrecognized,
    };
    if shape == action {
        Conversion::Converted(name)
    } else {
        Conversion::NotYet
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

/// Reads every id back. A failed or unrecognized read makes the whole
/// operation `OutcomeUnknown`; otherwise any unconverted entry is `Running`.
/// `Confirmed` carries the server name of the first entry.
pub(crate) async fn status<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    operation: &OperationId,
    (action, entry_ids): &TarTarget,
) -> TarTaskSnapshot {
    let mut first_name = None;
    let mut one_remains = false;
    for entry_id in entry_ids {
        let Ok(wire) = client.fetch_file(entry_id).await else {
            return untracked(operation);
        };
        match conversion_of(*action, wire) {
            Conversion::Converted(name) => {
                first_name.get_or_insert(name);
            }
            Conversion::NotYet => one_remains = true,
            Conversion::Unrecognized => return untracked(operation),
        }
    }
    if one_remains {
        snapshot(operation, TarTaskState::Running, None)
    } else {
        snapshot(operation, TarTaskState::Confirmed, first_name)
    }
}

#[cfg(test)]
mod tests {
    use super::{OPERATION_TASK_CAP, TarAction, TarOperationMap};

    #[test]
    fn tar_operation_map_is_bounded() {
        let mut map = TarOperationMap::default();
        for index in 0..=OPERATION_TASK_CAP {
            let ids = vec![format!("id-{index}")];
            map.insert(format!("op-{index}"), (TarAction::Pack, ids));
        }
        assert_eq!(map.entries.len(), OPERATION_TASK_CAP);
        assert_eq!(map.get("op-0"), None);
        assert_eq!(
            map.get("op-1"),
            Some(&(TarAction::Pack, vec!["id-1".to_owned()]))
        );
    }
}
