//! Archive routing (spec §2.8) and the typed operation record.
//!
//! The unparameterized detail read decides the route: the presence of the
//! exact `params.global_file_root` key selects the ARC-B chain, its absence
//! selects `/decompress/v1/*`. A present but malformed root or token is an
//! invalid answer and never falls back to the other route.

use std::collections::VecDeque;

use mypikpak_domain::error::DomainError;
use serde_json::Value;

use crate::ops::archive::chain::ChainMeta;
use crate::ops::client::{Client, request};
use crate::ops::operation_map::OPERATION_TASK_CAP;
use crate::transport::{ApiTransport, SecretText, Sleeper};
use crate::wire::decode_file;
use crate::wire::links::content_id;

const ROOT_KEY: &str = "global_file_root";
const TOKEN_KEY: &str = "global_file_token";

/// Everything the ARC-01..03 family needs from the detail read.
pub(crate) struct DecompressMeta {
    pub(crate) archive_name: String,
    pub(crate) gcid: String,
}

pub(crate) enum ArchiveMeta {
    Chain(ChainMeta),
    Decompress(DecompressMeta),
}

/// `GET /drive/v1/files/{id}` without any query: the only routing input.
pub(crate) async fn read_archive_meta<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    archive_id: &str,
) -> Result<ArchiveMeta, DomainError> {
    let mut request = request("GET", "/drive/v1/files", vec![], None);
    request.push_segment(archive_id);
    let response = client.read(request).await?;
    let file = decode_file(&response.body).map_err(|_| DomainError::DriveInvalidResponse)?;
    let archive_name = file.name.unwrap_or_default();
    let params = file.params.as_ref();
    if params.is_none_or(|params| params.get(ROOT_KEY).is_none()) {
        // The GCID comes from the archive object itself, never from a root id.
        let gcid = content_id(&response.body).ok_or(DomainError::DriveInvalidResponse)?;
        return Ok(ArchiveMeta::Decompress(DecompressMeta {
            archive_name,
            gcid,
        }));
    }
    let param = |key: &str| {
        params
            .and_then(|params| params.get(key))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or(DomainError::DriveInvalidResponse)
    };
    Ok(ArchiveMeta::Chain(ChainMeta {
        archive_name,
        token: SecretText::new(param(TOKEN_KEY)?),
        root_param: param(ROOT_KEY)?.to_owned(),
    }))
}

/// The route a submitted extraction took; status polling follows it and is
/// never re-routed (the root appears once a decompress run completes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExtractRoute {
    /// ARC-B5 `files:batchCopy`, polled through `/drive/v1/tasks/{id}`.
    Chain,
    /// ARC-02, polled through ARC-03.
    Decompress,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GroupStop {
    /// A later `batchCopy` group was definitely rejected (keeps its stable code).
    Failed(&'static str),
    /// A later `batchCopy` group had an ambiguous outcome (never replayed).
    Unknown,
}

#[derive(Clone)]
pub(crate) struct ArchiveTask {
    pub(crate) route: ExtractRoute,
    pub(crate) task_ids: Vec<String>,
    pub(crate) stopped_error: Option<GroupStop>,
}

/// Bounded in-memory `(account, operation) -> task` map; the oldest entry is
/// evicted first and an unmapped operation stays unknown.
#[derive(Default)]
pub(crate) struct ArchiveTaskMap {
    entries: VecDeque<((String, String), ArchiveTask)>,
}

impl ArchiveTaskMap {
    pub(crate) fn insert(&mut self, account: &str, operation: &str, task: ArchiveTask) {
        let key = (account.to_owned(), operation.to_owned());
        if let Some((_, known)) = self.entries.iter_mut().find(|(known, _)| *known == key) {
            *known = task;
            return;
        }
        while self.entries.len() >= OPERATION_TASK_CAP {
            self.entries.pop_front();
        }
        self.entries.push_back((key, task));
    }

    pub(crate) fn get(&self, account: &str, operation: &str) -> Option<ArchiveTask> {
        self.entries
            .iter()
            .find(|((owner, known), _)| owner == account && known == operation)
            .map(|(_, task)| task.clone())
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::{ArchiveTask, ArchiveTaskMap, ExtractRoute, OPERATION_TASK_CAP};

    #[test]
    fn archive_task_map_is_bounded_and_account_scoped() {
        let mut map = ArchiveTaskMap::default();
        for index in 0..=OPERATION_TASK_CAP {
            map.insert(
                "a",
                &format!("op-{index}"),
                ArchiveTask {
                    route: ExtractRoute::Decompress,
                    task_ids: vec![format!("task-{index}")],
                    stopped_error: None,
                },
            );
        }
        assert_eq!(map.len(), OPERATION_TASK_CAP);
        assert!(map.get("a", "op-0").is_none());
        assert!(map.get("b", "op-1").is_none());
        assert_eq!(map.get("a", "op-1").unwrap().task_ids, vec!["task-1"]);
    }
}
